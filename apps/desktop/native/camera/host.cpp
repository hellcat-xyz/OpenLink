// Per-session, non-elevated helper. stdin is the Rust viewer's length-prefixed
// binary stream. EOF from the parent tears down the camera and all frame data.
#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mferror.h>
#include <mfvirtualcamera.h>
#include <wmcodecdsp.h>
#include <sddl.h>
#include <wil/resource.h>
#include <wil/result.h>
#include <wil/com.h>
#include <vector>
#include <thread>
#include <mutex>
#include <algorithm>
#include <cstdio>
#include <string_view>
#include <fcntl.h>
#include <io.h>
#include "frame-channel.h"

constexpr wchar_t SourceId[] = L"{8394423E-5384-4E7A-AAD8-1E0DD17A68D9}";

class Publisher {
    std::mutex lock;
    std::vector<BYTE> latest = std::vector<BYTE>(FrameBytes);
    ULONGLONG updated = 0;
    wil::unique_handle stop{CreateEventW(nullptr, TRUE, FALSE, nullptr)};
    wil::unique_hfile pipe;
    std::thread worker;

    bool complete(OVERLAPPED& io, DWORD timeout) {
        HANDLE events[]{stop.get(), io.hEvent};
        DWORD bytes = 0;
        if (WaitForMultipleObjects(2, events, FALSE, timeout) == WAIT_OBJECT_0 + 1)
            return GetOverlappedResult(pipe.get(), &io, &bytes, FALSE);
        CancelIoEx(pipe.get(), &io);
        GetOverlappedResult(pipe.get(), &io, &bytes, TRUE);
        return false;
    }

    void serve() {
        std::vector<BYTE> sample(FrameBytes);
        wil::unique_handle signal(CreateEventW(nullptr, TRUE, FALSE, nullptr));
        if (!signal) return;
        while (WaitForSingleObject(stop.get(), 0) == WAIT_TIMEOUT) {
            OVERLAPPED io{};
            io.hEvent = signal.get();
            ResetEvent(signal.get());
            if (!ConnectNamedPipe(pipe.get(), &io)) {
                DWORD error = GetLastError();
                if (error != ERROR_PIPE_CONNECTED &&
                    (error != ERROR_IO_PENDING || !complete(io, INFINITE))) break;
            }
            {
                std::lock_guard guard(lock);
                if (updated && GetTickCount64() - updated < 250) sample = latest;
                else {
                    std::fill_n(sample.begin(), CameraWidth * CameraHeight, BYTE{16});
                    std::fill(sample.begin()+CameraWidth*CameraHeight, sample.end(), BYTE{128});
                }
            }
            ResetEvent(signal.get());
            // A zero-sized pipe output buffer keeps this write pending until the reader consumes it.
            DWORD count = 0;
            if (!WriteFile(pipe.get(), sample.data(), FrameBytes, &count, &io) &&
                GetLastError() == ERROR_IO_PENDING) complete(io, 75);
            SecureZeroMemory(sample.data(), sample.size());
            DisconnectNamedPipe(pipe.get());
        }
    }
public:
    void start(REFGUID channel) {
        THROW_LAST_ERROR_IF(!stop);
        wil::unique_hlocal_security_descriptor sd;
        // Frame Server runs as Local Service. Deny ordinary local and remote clients.
        THROW_IF_WIN32_BOOL_FALSE(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            L"D:P(A;;GR;;;LS)(A;;GA;;;SY)", SDDL_REVISION_1, &sd, nullptr));
        SECURITY_ATTRIBUTES sa{sizeof(sa), sd.get(), FALSE};
        pipe.reset(CreateNamedPipeW(cameraPipe(channel).c_str(), PIPE_ACCESS_OUTBOUND |
            FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_MESSAGE |
            PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 0, 0, 0, &sa));
        THROW_LAST_ERROR_IF(!pipe);
        worker = std::thread([this]{ serve(); });
    }
    void frame(const BYTE* nv12, UINT32 w, UINT32 h, DWORD pitch) {
        std::lock_guard guard(lock);
        // Preserve the phone's aspect ratio (including 4:3 camera modes) and
        // chroma alignment when delivering the fixed 720p NV12 camera format.
        UINT32 dw = CameraWidth, dh = (h * CameraWidth / w) & ~1u;
        if (dh > CameraHeight) { dh = CameraHeight; dw = (w * CameraHeight / h) & ~1u; }
        if (dw < 2 || dh < 2) return;
        const UINT32 left = ((CameraWidth - dw) / 2) & ~1u;
        const UINT32 top = ((CameraHeight - dh) / 2) & ~1u;
        std::fill_n(latest.begin(), CameraWidth * CameraHeight, BYTE{16});
        std::fill(latest.begin() + CameraWidth * CameraHeight, latest.end(), BYTE{128});
        for (UINT32 y=0; y<dh; ++y) {
            const BYTE* in = nv12 + (y * h / dh) * pitch;
            BYTE* out = latest.data() + (top + y) * CameraWidth + left;
            if (w == dw) memcpy(out, in, dw);
            else for (UINT32 x=0; x<dw; ++x) out[x] = in[x * w / dw];
        }
        for (UINT32 y=0; y<dh/2; ++y) {
            const BYTE* in = nv12 + (h + y * (h/2) / (dh/2)) * pitch;
            BYTE* out = latest.data() + (CameraHeight + top/2 + y) * CameraWidth + left;
            if (w == dw) memcpy(out, in, dw);
            else for (UINT32 x=0; x<dw; x+=2) {
                const UINT32 sx = (x * w / dw) & ~1u;
                out[x] = in[sx]; out[x+1] = in[sx+1];
            }
        }
        updated = GetTickCount64();
    }
    void clear() {
        std::lock_guard guard(lock);
        updated = 0;
        SecureZeroMemory(latest.data(), latest.size());
    }
    ~Publisher() {
        SetEvent(stop.get());
        if (worker.joinable()) worker.join();
        SecureZeroMemory(latest.data(), latest.size());
    }
};

using wil::com_ptr;
class Decoder {
    com_ptr<IMFTransform> transform;
    UINT32 width = 0, height = 0;
    LONG stride = 0;
    void outputType() {
        for (DWORD i=0;;++i) {
            com_ptr<IMFMediaType> type;
            THROW_IF_FAILED(transform->GetOutputAvailableType(0,i,&type));
            GUID sub{};
            THROW_IF_FAILED(type->GetGUID(MF_MT_SUBTYPE,&sub));
            if (sub != MFVideoFormat_NV12) continue;
            THROW_IF_FAILED(MFGetAttributeSize(type.get(),MF_MT_FRAME_SIZE,&width,&height));
            THROW_HR_IF(MF_E_INVALIDMEDIATYPE, !width || !height || width>1920 || height>1088 || ((width|height)&1));
            stride = static_cast<LONG>(MFGetAttributeUINT32(type.get(), MF_MT_DEFAULT_STRIDE, width));
            THROW_HR_IF(MF_E_INVALIDMEDIATYPE, stride < static_cast<LONG>(width) || stride>4096);
            THROW_IF_FAILED(transform->SetOutputType(0,type.get(),0));
            return;
        }
    }
public:
    Decoder(UINT32 w, UINT32 h) {
        THROW_IF_FAILED(CoCreateInstance(CLSID_CMSH264DecoderMFT,nullptr,CLSCTX_INPROC_SERVER,IID_PPV_ARGS(&transform)));
        com_ptr<IMFAttributes> attrs;
        if (SUCCEEDED(transform->GetAttributes(&attrs))) attrs->SetUINT32(MF_LOW_LATENCY, TRUE);
        com_ptr<IMFMediaType> input;
        THROW_IF_FAILED(MFCreateMediaType(&input));
        THROW_IF_FAILED(input->SetGUID(MF_MT_MAJOR_TYPE,MFMediaType_Video));
        THROW_IF_FAILED(input->SetGUID(MF_MT_SUBTYPE,MFVideoFormat_H264));
        THROW_IF_FAILED(MFSetAttributeSize(input.get(),MF_MT_FRAME_SIZE,w,h));
        THROW_IF_FAILED(MFSetAttributeRatio(input.get(),MF_MT_FRAME_RATE,30,1));
        THROW_IF_FAILED(input->SetUINT32(MF_MT_INTERLACE_MODE,MFVideoInterlace_Progressive));
        THROW_IF_FAILED(transform->SetInputType(0,input.get(),0));
        outputType();
        THROW_IF_FAILED(transform->ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,0));
        THROW_IF_FAILED(transform->ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM,0));
    }
    void feed(const BYTE* data, DWORD size, LONGLONG pts, Publisher& publisher) {
        com_ptr<IMFSample> sample;
        com_ptr<IMFMediaBuffer> input;
        THROW_IF_FAILED(MFCreateSample(&sample));
        THROW_IF_FAILED(MFCreateMemoryBuffer(size,&input));
        BYTE* bytes = nullptr;
        THROW_IF_FAILED(input->Lock(&bytes,nullptr,nullptr));
        memcpy(bytes,data,size);
        THROW_IF_FAILED(input->Unlock());
        THROW_IF_FAILED(input->SetCurrentLength(size));
        THROW_IF_FAILED(sample->AddBuffer(input.get()));
        THROW_IF_FAILED(sample->SetSampleTime(pts));
        THROW_IF_FAILED(sample->SetSampleDuration(333333));
        THROW_IF_FAILED(transform->ProcessInput(0,sample.get(),0));
        for (;;) {
            MFT_OUTPUT_STREAM_INFO info{};
            THROW_IF_FAILED(transform->GetOutputStreamInfo(0,&info));
            com_ptr<IMFSample> out;
            if (!(info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES)) {
                THROW_HR_IF(E_INVALIDARG, info.cbSize > 16*1024*1024);
                com_ptr<IMFMediaBuffer> buffer;
                THROW_IF_FAILED(MFCreateAlignedMemoryBuffer(info.cbSize,info.cbAlignment,&buffer));
                THROW_IF_FAILED(MFCreateSample(&out));
                THROW_IF_FAILED(out->AddBuffer(buffer.get()));
            }
            MFT_OUTPUT_DATA_BUFFER result{0,out.get(),0,nullptr};
            DWORD status=0;
            HRESULT hr=transform->ProcessOutput(0,1,&result,&status);
            if (result.pEvents) result.pEvents->Release();
            if (!out) out.attach(result.pSample);
            if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT) return;
            if (hr == MF_E_TRANSFORM_STREAM_CHANGE) { outputType(); continue; }
            THROW_IF_FAILED(hr);
            THROW_HR_IF_NULL(E_UNEXPECTED,out);
            com_ptr<IMFMediaBuffer> buffer;
            THROW_IF_FAILED(out->ConvertToContiguousBuffer(&buffer));
            DWORD length=0;
            THROW_IF_FAILED(buffer->Lock(&bytes,nullptr,&length));
            auto unlock=wil::scope_exit([&]{buffer->Unlock();});
            THROW_HR_IF(E_INVALIDARG, length < UINT64(stride)*height*3/2);
            publisher.frame(bytes,width,height,stride);
        }
    }
};

int main(int argc, char** argv) try {
    const UINT32 fps = argc == 2 && std::string_view(argv[1]) == "--60fps" ? 60 : 30;
    THROW_HR_IF(E_INVALIDARG, argc > 2 || (argc == 2 && fps != 60));
    _setmode(_fileno(stdin),_O_BINARY);
    THROW_IF_FAILED(CoInitializeEx(nullptr,COINIT_MULTITHREADED));
    auto uninit=wil::scope_exit([]{CoUninitialize();});
    THROW_IF_FAILED(MFStartup(MF_VERSION));
    auto shutdown=wil::scope_exit([]{MFShutdown();});
    GUID channel{};
    THROW_IF_FAILED(CoCreateGuid(&channel));
    Publisher publisher;
    publisher.start(channel);
    com_ptr<IMFVirtualCamera> camera;
    THROW_IF_FAILED(MFCreateVirtualCamera(MFVirtualCameraType_SoftwareCameraSource,
        MFVirtualCameraLifetime_Session,MFVirtualCameraAccess_CurrentUser,L"OpenLink Camera",
        SourceId,nullptr,0,&camera));
    THROW_IF_FAILED(camera->SetGUID(CameraChannelAttribute,channel));
    THROW_IF_FAILED(camera->SetUINT32(CameraRateAttribute,fps));
    THROW_IF_FAILED(camera->Start(nullptr));
    auto remove=wil::scope_exit([&]{camera->Stop(); camera->Remove(); camera->Shutdown();});
    puts("ready"); fflush(stdout);
    std::unique_ptr<Decoder> decoder;
    DWORD size=0;
    LONGLONG previous=-1;
    while (fread(&size,1,sizeof(size),stdin)==sizeof(size)) {
        THROW_HR_IF(E_INVALIDARG,size<20 || size>2*1024*1024+4096+20);
        std::vector<BYTE> p(size);
        if (fread(p.data(),1,size,stdin)!=size) break;
        UINT32 w=p[4]*256u+p[5], h=p[6]*256u+p[7];
        THROW_HR_IF(E_INVALIDARG,!w || !h || w>1920 || h>1088 || ((w|h)&1));
        if (p[0]==1) { publisher.clear(); decoder.reset(); continue; }
        if (!decoder && !p[1]) continue;
        if (!decoder) decoder=std::make_unique<Decoder>(w,h);
        UINT64 wire=0;
        memcpy(&wire,&p[12],8);
        wire=_byteswap_uint64(wire);
        double us;
        memcpy(&us,&wire,8);
        THROW_HR_IF(E_INVALIDARG,!(us>=0 && us<9e17));
        previous=std::max(previous+1,static_cast<LONGLONG>(us*10));
        decoder->feed(&p[20],size-20,previous,publisher);
    }
    return 0;
} catch (const wil::ResultException& e) {
    fprintf(stderr,"Camera host HRESULT 0x%08lx\n",static_cast<unsigned long>(e.GetErrorCode()));
    return 1;
} catch (...) { return 1; }
