# Windows camera development

Windows 11 uses OpenLinkCamera.dll in Camera Frame Server and OpenLinkCameraHost.exe in the signed-in user's session. The DLL implements a COM class factory, activation object, media source and one 1280×720 NV12 stream at 30 or 60 fps. The output rate follows the selected capture mode. Output cadence does not measure unique live phone frames. Windows appends its virtual-camera suffix to the supplied friendly name. Windows 10 retains the WebView preview.

### Build and register

Use a 64-bit developer PowerShell with MSVC and Windows SDK 26100. The build uses the Windows SDK C++/WinRT headers and Microsoft's header-only [WIL v1.0.250325.1](https://github.com/microsoft/wil/releases/tag/v1.0.250325.1). From the repository root:

```powershell
git clone --depth 1 --branch v1.0.250325.1 https://github.com/microsoft/wil.git target/wil
./apps/desktop/native/camera/build.ps1
Copy-Item target/camera/OpenLinkCameraHost.exe target/debug/OpenLinkCameraHost.exe
```

The build runs an in-process source reader against the DLL. In an administrator PowerShell, run `./apps/desktop/native/camera/register-dev.ps1 -Action Install`. The script copies the DLL into Program Files before registering its x64 CLSID and rolls back a failed install. Keep the normal desktop application under the signed-in user's token. The development installer does not support in-place DLL replacement.

### Optional packaged component

After the native build, run `./apps/desktop/native/camera/build-installer.ps1` (NSIS required; Tauri's cached compiler is detected). The unsigned component installer is `target/camera/OpenLinkCamera-x64-setup.exe`. Remove the development registration first. The component installs into `C:\Program Files\OpenLink Camera` with elevated registration; run the desktop normally. It refuses existing registrations or directories rather than overwriting them. To update, stop all OpenLink camera sessions, close camera consumers, uninstall the old component in Windows Settings, reboot if requested, and install the new component. Windows 10 is preview-only; the optional installer requires x64 Windows 11.

### Exercise the camera

Run `node apps/desktop/native/camera/check-inactive.mjs` while OpenLink is idle to enumerate the OS device and verify 30 neutral samples. Start **Virtual camera** on the Webcam page, approve on the synthetic emulator, then run `target/camera/CameraCheck.exe --live` or `node apps/desktop/scripts/check-webcam-browser.mjs`. These checks examine samples in memory. The browser requests only the enumerated OpenLink device. Add `--60fps` to the neutral check or use `CameraCheck.exe --live60` for a live 60 fps output session.

Preview sessions end with the window. A virtual-camera session owns its receiver in Rust and survives WebView destruction. Stop on either device, revoking permission, disconnecting the phone or quitting OpenLink ends delivery. For removal, stop the camera, close consumers, then run the registration script with `-Action Remove` in an administrator PowerShell. Use the same procedure before rebuilding and reinstalling the DLL.

### Sources and license

The activation, stream and media source implementations adapt the [Microsoft Windows camera sample at 626f8b1](https://github.com/microsoft/Windows-Camera/tree/626f8b19c5f367602f2e89c6b314573d3776c9df/Samples/VirtualCamera). Its license is included in [LICENSE.microsoft](LICENSE.microsoft). OpenLink provides the decoder, frame delivery, consent integration, registration and tests.
