// Exercises the COM source without installing it, or the OS camera through MF enumeration.
#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <wil/com.h>
#include <wil/resource.h>
#include <wil/result.h>
#include <cstdio>
#include <string_view>

using wil::com_ptr;

com_ptr<IMFMediaSource> installed() {
    com_ptr<IMFAttributes> attrs;
    THROW_IF_FAILED(MFCreateAttributes(&attrs,1));
    THROW_IF_FAILED(attrs->SetGUID(MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID));
    IMFActivate** devices=nullptr;
    UINT32 count=0;
    THROW_IF_FAILED(MFEnumDeviceSources(attrs.get(),&devices,&count));
    auto cleanup=wil::scope_exit([&]{
        for (UINT32 i=0;i<count;++i) devices[i]->Release();
        CoTaskMemFree(devices);
    });
    for (UINT32 i=0;i<count;++i) {
        wil::unique_cotaskmem_string name;
        UINT32 len=0;
        if (SUCCEEDED(devices[i]->GetAllocatedString(MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,&name,&len))
            && std::wstring_view(name.get()).starts_with(L"OpenLink Camera")) {
            com_ptr<IMFMediaSource> source;
            THROW_IF_FAILED(devices[i]->ActivateObject(IID_PPV_ARGS(&source)));
            return source;
        }
    }
    THROW_HR(MF_E_NOT_FOUND);
}

int wmain(int argc, wchar_t** argv) try {
    THROW_IF_FAILED(CoInitializeEx(nullptr,COINIT_MULTITHREADED));
    auto uninit=wil::scope_exit([]{CoUninitialize();});
    THROW_IF_FAILED(MFStartup(MF_VERSION));
    auto shutdown=wil::scope_exit([]{MFShutdown();});
    wil::unique_hmodule dll;
    com_ptr<IMFMediaSource> source;
    std::wstring_view arg = argc == 2 ? argv[1] : L"";
    bool sixty = arg == L"--system60" || arg == L"--live60";
    bool live = arg == L"--live" || arg == L"--live60";
    bool system = live || sixty || arg == L"--system";
    if (system) source = installed();
    else {
        THROW_HR_IF(E_INVALIDARG,argc!=2);
        dll.reset(LoadLibraryExW(argv[1],nullptr,LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32));
        THROW_LAST_ERROR_IF(!dll);
        auto factoryFn=reinterpret_cast<decltype(&DllGetClassObject)>(GetProcAddress(dll.get(),"DllGetClassObject"));
        THROW_LAST_ERROR_IF(!factoryFn);
        GUID cls{};
        THROW_IF_FAILED(CLSIDFromString(L"{8394423E-5384-4E7A-AAD8-1E0DD17A68D9}",&cls));
        com_ptr<IClassFactory> factory;
        THROW_IF_FAILED(factoryFn(cls,IID_PPV_ARGS(&factory)));
        com_ptr<IMFActivate> activate;
        THROW_IF_FAILED(factory->CreateInstance(nullptr,IID_PPV_ARGS(&activate)));
        THROW_IF_FAILED(activate->ActivateObject(IID_PPV_ARGS(&source)));
        auto control=source.query<IMFSampleAllocatorControl>();
        com_ptr<IMFVideoSampleAllocator> allocator;
        THROW_IF_FAILED(MFCreateVideoSampleAllocatorEx(IID_PPV_ARGS(&allocator)));
        THROW_IF_FAILED(control->SetDefaultAllocator(0,allocator.get()));
    }
    auto close=wil::scope_exit([&]{source->Shutdown();});
    com_ptr<IMFSourceReader> reader;
    THROW_IF_FAILED(MFCreateSourceReaderFromMediaSource(source.get(),nullptr,&reader));
    com_ptr<IMFMediaType> type;
    THROW_IF_FAILED(MFCreateMediaType(&type));
    THROW_IF_FAILED(type->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video));
    THROW_IF_FAILED(type->SetGUID(MF_MT_SUBTYPE,MFVideoFormat_NV12));
    THROW_IF_FAILED(reader->SetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM,nullptr,type.get()));
    THROW_IF_FAILED(reader->SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM,TRUE));
    com_ptr<IMFMediaType> actual;
    THROW_IF_FAILED(reader->GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM,&actual));
    UINT32 rate=0, denominator=0;
    THROW_IF_FAILED(MFGetAttributeRatio(actual.get(),MF_MT_FRAME_RATE,&rate,&denominator));
    THROW_HR_IF(E_UNEXPECTED,!denominator || rate != (sixty ? 60u : 30u)*denominator);
    LONGLONG first=0;
    unsigned neutral=0, received=0;
    LONGLONG previous=0;
    for(unsigned attempt=0;attempt<120 && received<30;++attempt) {
        com_ptr<IMFSample> sample;
        LONGLONG time=0;
        DWORD flags=0;
        THROW_IF_FAILED(reader->ReadSample(MF_SOURCE_READER_FIRST_VIDEO_STREAM,0,nullptr,&flags,&time,&sample));
        THROW_HR_IF(E_UNEXPECTED,(flags & (MF_SOURCE_READERF_ENDOFSTREAM | MF_SOURCE_READERF_ERROR)) != 0);
        if (!sample && (flags & MF_SOURCE_READERF_STREAMTICK)) continue;
        if (!sample || (received && time<=previous)) {
            fprintf(stderr,"Sample %u, flags %lu, time %lld, previous %lld\n",received,flags,time,previous);
            THROW_HR(E_UNEXPECTED);
        }
        if (!received) first=time;
        ++received;
        previous=time;
        com_ptr<IMFMediaBuffer> buffer;
        THROW_IF_FAILED(sample->ConvertToContiguousBuffer(&buffer));
        BYTE* data=nullptr;
        DWORD len=0;
        THROW_IF_FAILED(buffer->Lock(&data,nullptr,&len));
        auto unlock=wil::scope_exit([&]{buffer->Unlock();});
        THROW_HR_IF(E_UNEXPECTED,len!=1280*720*3/2);
        bool black=true;
        for (DWORD j=0;j<len;++j) if (data[j]!=(j<1280*720?16:128)) {black=false; break;}
        neutral+=black;
    }
    const double measured = previous>first ? (received-1)*1e7/(previous-first) : 0;
    printf("30 timestamped NV12 samples, %u neutral, %u non-neutral, negotiated %u/%u fps, measured %.1f fps\n",neutral,30-neutral,rate,denominator,measured);
    THROW_HR_IF(E_UNEXPECTED,received!=30 || (live ? neutral==30 : neutral!=30));
    return 0;
} catch(const wil::ResultException& e) {
    fprintf(stderr,"Media source check HRESULT 0x%08lx (line %u)\n",static_cast<unsigned long>(e.GetErrorCode()),e.GetFailureInfo().uLineNumber);
    return 1;
}
