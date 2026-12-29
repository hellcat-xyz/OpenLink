#pragma once
#include <array>
#include <string>

inline constexpr GUID CameraChannelAttribute =
    {0xb5042a9a,0xf181,0x45d0,{0xa8,0x04,0x3b,0xf2,0xd9,0x50,0x94,0xe1}};
inline constexpr GUID CameraRateAttribute =
    {0x7aa6f148,0xa28c,0x456c,{0xb1,0x1f,0x1d,0x76,0x12,0x95,0xd4,0x3b}};
inline constexpr DWORD CameraWidth = 1280, CameraHeight = 720;
inline constexpr DWORD FrameBytes = CameraWidth * CameraHeight * 3 / 2;

inline std::wstring cameraPipe(REFGUID channel) {
    wchar_t id[39]{};
    StringFromGUID2(channel, id, ARRAYSIZE(id));
    return std::wstring(L"\\\\.\\pipe\\OpenLink.Camera.") + id;
}

class CameraFrameReader {
public:
    void configure(IMFAttributes* attributes) {
        GUID id{};
        if (attributes && SUCCEEDED(attributes->GetGUID(CameraChannelAttribute, &id)))
            path = cameraPipe(id);
        UINT32 rate = 30;
        if (attributes && SUCCEEDED(attributes->GetUINT32(CameraRateAttribute, &rate)) && rate == 60) fps_ = 60;
    }

    UINT32 fps() const { return fps_; }
    LONGLONG period() const { return 10000000LL / fps_; }

    HRESULT fill(BYTE* start, BYTE* scan, DWORD length, LONG stride) {
        if (scan != start || stride < static_cast<LONG>(CameraWidth) ||
            UINT64(stride) * (CameraHeight * 3 / 2) > length) return E_INVALIDARG;
        // Always overwrite the allocator's previous sample, including padding.
        ZeroMemory(start, length);
        bool fresh = read();
        for (DWORD y = 0; y < CameraHeight * 3 / 2; ++y) {
            if (fresh) memcpy(scan, bytes.get() + y * CameraWidth, CameraWidth);
            else memset(scan, y < CameraHeight ? 16 : 128, CameraWidth);
            scan += stride;
        }
        if (bytes) SecureZeroMemory(bytes.get(), FrameBytes);
        return S_OK;
    }

private:
    bool read() {
        if (path.empty()) return false;
        wil::unique_hfile pipe(CreateFileW(path.c_str(), GENERIC_READ, 0, nullptr,
            OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS, nullptr));
        if (!pipe) return false;
        if (!bytes) bytes.reset(new (std::nothrow) BYTE[FrameBytes]);
        if (!bytes) return false;
        wil::unique_handle signal(CreateEventW(nullptr, TRUE, FALSE, nullptr));
        if (!signal) return false;
        OVERLAPPED io{};
        io.hEvent = signal.get();
        DWORD count = 0;
        if (!ReadFile(pipe.get(), bytes.get(), FrameBytes, &count, &io)) {
            if (GetLastError() != ERROR_IO_PENDING) return false;
            if (WaitForSingleObject(signal.get(), 40) != WAIT_OBJECT_0) {
                CancelIoEx(pipe.get(), &io);
                GetOverlappedResult(pipe.get(), &io, &count, TRUE);
                return false;
            }
            if (!GetOverlappedResult(pipe.get(), &io, &count, FALSE)) return false;
        }
        return count == FrameBytes;
    }
    UINT32 fps_ = 30;
    std::wstring path;
    std::unique_ptr<BYTE[]> bytes;
};
