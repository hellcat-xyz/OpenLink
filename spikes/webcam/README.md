# Webcam feasibility

Development-only probes for a future webcam capability. Production code and the published v0.3.0-alpha.1 protocol are unchanged.

## Reproduce

From the repository root, run `spikes/webcam/run-windows.ps1` in PowerShell. Optionally pass `-SyntheticVideo target/ui/gallery-fixtures/Motion-study.mp4` if that local synthetic fixture exists. Visual Studio C++ x64 tools and Windows SDK 10.0.26100.0 were used.

On the Android API 37 emulator, use the existing debug APK and build `:app:assembleDebugAndroidTest`. Install the debug and instrumentation APKs with ADB targeting only `emulator-5554`. Verify the emulator has synthetic camera sources, grant CAMERA on that emulator, then run:

```powershell
$adb = "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe"
& $adb -s emulator-5554 shell am instrument -w -r -e class io.github.hellcatxyz.openlink.spike.WebcamCaptureSpikeTest -e webcamSpike synthetic io.github.hellcatxyz.openlink.test/androidx.test.runner.AndroidJUnitRunner
& $adb -s emulator-5554 logcat -d -s OpenLinkWebcamSpike:I
```

The test requires explicit opt-in and an emulator. It checks camera-to-AVC configuration, keyframes, increasing timestamps, access-unit bounds and reopening. No frame payload is saved, transmitted or logged.

## Results (2026-12-28)

Windows 11 build 26300, SDK 26100, MSVC x64: the probe compiled with /W4 /WX. The MFCreateVirtualCamera export was available. One H.264-to-NV12 decoder was enumerated (Microsoft H264 Video Decoder MFT). The native source reader decoded 30 frames from an existing synthetic 800x450 MP4 to NV12 with increasing timestamps. This does not establish hardware acceleration, registration or consumer playback.

Android API 37 emulator (front emulated, rear virtualscene): instrumentation passed (1 test, four capture runs), Kotlin core test task up to date. Both cameras produced 1280x720 H.264 using software c2.android.avc.encoder. Each run yielded 45 pictures and 2 keyframes.

| Facing | Run | Drain elapsed (ms) | Encoded bytes |
| --- | ---: | ---: | ---: |
| Front | 1 | 2042 | 258291 |
| Front | 2 | 2085 | 260256 |
| Rear | 1 | 1754 | 364253 |
| Rear | 2 | 1605 | 362030 |

These short encoder-drain observations do not establish sustained FPS, hardware acceleration, end-to-end latency, network throughput or thermals.

## Remaining implementation gates

- Extract reusable bounded AVC framing/queue logic. Introduce a separate negotiated webcam capability and TLS ALPN; bind single-use stream tokens to the authenticated peer, approved session and active permission. No plaintext fallback.
- Implement foreground Android camera capture from visible per-session consent, with revocation, disconnect, timeout and camera-error cleanup. Do not let Windows camera consumers silently initiate capture.
- Implement a native Media Foundation custom media source and test current-user/session-lifetime virtual-camera registration, real sample delivery, stop, removal and consumer compatibility. This probe intentionally does not register a COM source or call Start. Review IPC ACLs, frame pacing and multiple consumers before exposing live frames.
- Windows 10 needs a separate user-mode DirectShow feasibility test. Preserve current application support; no virtual-camera compatibility claim yet.
- Complete encrypted live streaming, consumer playback, failure regressions, physical A26 performance, Windows 10 verification, UI and release preparation before shipping.

Platform references: [Camera2 capture sessions](https://developer.android.com/reference/android/hardware/camera2/CameraCaptureSession), [MediaCodec](https://developer.android.com/reference/android/media/MediaCodec), [MFCreateVirtualCamera](https://learn.microsoft.com/windows/win32/api/mfvirtualcamera/nf-mfvirtualcamera-mfcreatevirtualcamera).
