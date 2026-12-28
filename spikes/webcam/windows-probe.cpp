// Development-only Windows Media Foundation feasibility probe.
// Does not open a physical camera, register a virtual camera, or persist any state.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mfvirtualcamera.h>
#include <wrl/client.h>
#include <cstdio>

using Microsoft::WRL::ComPtr;

static void report(const char* step, HRESULT hr) {
    std::printf("%s: 0x%08lX\n", step, static_cast<unsigned long>(hr));
}

static bool enumerateDecoders() {
    MFT_REGISTER_TYPE_INFO input{MFMediaType_Video, MFVideoFormat_H264};
    MFT_REGISTER_TYPE_INFO output{MFMediaType_Video, MFVideoFormat_NV12};
    IMFActivate** activations = nullptr;
    UINT32 count = 0;
    const HRESULT hr = MFTEnumEx(MFT_CATEGORY_VIDEO_DECODER,
        MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT | MFT_ENUM_FLAG_HARDWARE |
            MFT_ENUM_FLAG_SORTANDFILTER, &input, &output, &activations, &count);
    report("H264 -> NV12 decoder enumeration", hr);
    std::printf("Decoder count: %u\n", count);
    if (FAILED(hr)) return false;
    for (UINT32 i = 0; i < count; ++i) {
        WCHAR* name = nullptr;
        UINT32 length = 0;
        if (SUCCEEDED(activations[i]->GetAllocatedString(MFT_FRIENDLY_NAME_Attribute, &name, &length))) {
            std::printf("  %ls\n", name);
            CoTaskMemFree(name);
        }
        activations[i]->Release();
    }
    CoTaskMemFree(activations);
    return count > 0;
}

// Decode only a caller-supplied, local synthetic fixture. Never export pixel data.
static HRESULT decodeFixture(const wchar_t* path) {
    ComPtr<IMFSourceReader> reader;
    ComPtr<IMFAttributes> attributes;
    HRESULT hr = MFCreateAttributes(&attributes, 1);
    if (FAILED(hr)) return hr;
    hr = attributes->SetUINT32(MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, TRUE);
    if (FAILED(hr)) return hr;
    hr = MFCreateSourceReaderFromURL(path, attributes.Get(), &reader);
    if (FAILED(hr)) return hr;
    hr = reader->SetStreamSelection(static_cast<DWORD>(MF_SOURCE_READER_ALL_STREAMS), FALSE);
    if (FAILED(hr)) return hr;
    hr = reader->SetStreamSelection(static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM), TRUE);
    if (FAILED(hr)) return hr;
    ComPtr<IMFMediaType> type;
    hr = MFCreateMediaType(&type);
    if (FAILED(hr)) return hr;
    hr = type->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    if (FAILED(hr)) return hr;
    hr = type->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12);
    if (FAILED(hr)) return hr;
    hr = reader->SetCurrentMediaType(static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM), nullptr, type.Get());
    if (FAILED(hr)) return hr;
    ComPtr<IMFMediaType> current;
    hr = reader->GetCurrentMediaType(static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM), &current);
    if (FAILED(hr)) return hr;
    UINT32 width = 0, height = 0;
    hr = MFGetAttributeSize(current.Get(), MF_MT_FRAME_SIZE, &width, &height);
    if (FAILED(hr)) return hr;
    if (width == 0 || height == 0 || width > 4096 || height > 4096) return E_FAIL;
    LONGLONG previous = -1;
    UINT32 frames = 0;
    for (UINT32 calls = 0; calls < 180 && frames < 30; ++calls) {
        DWORD flags = 0;
        LONGLONG timestamp = 0;
        ComPtr<IMFSample> sample;
        hr = reader->ReadSample(static_cast<DWORD>(MF_SOURCE_READER_FIRST_VIDEO_STREAM), 0, nullptr,
            &flags, &timestamp, &sample);
        if (FAILED(hr)) return hr;
        if (flags & MF_SOURCE_READERF_ERROR) return E_FAIL;
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM) break;
        if (!sample) continue;
        DWORD length = 0;
        hr = sample->GetTotalLength(&length);
        if (FAILED(hr)) return hr;
        if (!length || timestamp <= previous) return E_FAIL;
        previous = timestamp;
        ++frames;
    }
    std::printf("Decoded NV12 fixture: %ux%u, frames=%u\n", width, height, frames);
    return frames >= 20 ? S_OK : E_FAIL;
}

int wmain(int argc, wchar_t** argv) {
    const HRESULT com = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    if (FAILED(com)) {
        report("COM initialization", com);
        return 1;
    }
    const HRESULT mf = MFStartup(MF_VERSION);
    if (FAILED(mf)) {
        report("MFStartup", mf);
        CoUninitialize();
        return 1;
    }
    // Resolve dynamically: Windows 10 must not fail to load the app.
    HMODULE module = LoadLibraryExW(L"mfsensorgroup.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    auto create = module ? GetProcAddress(module, "MFCreateVirtualCamera") : nullptr;
    std::printf("MFCreateVirtualCamera export: %s\n", create ? "available" : "unavailable");
    const bool decoder = enumerateDecoders();
    HRESULT decoded = S_OK;
    if (argc == 2) {
        decoded = decodeFixture(argv[1]);
        report("Synthetic fixture decoding", decoded);
    }
    if (module) FreeLibrary(module);
    MFShutdown();
    CoUninitialize();
    return !decoder || FAILED(decoded) ? 1 : 0;
}
