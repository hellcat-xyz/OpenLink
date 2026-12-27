# Physical-device screen mirroring acceptance

Use the Windows installer and a debug APK from the same commit. Pair an Android phone over a private LAN. Use the standard OpenLink and Android settings for all functional checks. Record phone model, Android version, PC CPU and GPU, WebView2 version, display refresh rate and Wi-Fi band. The API 37 emulator is a separate test environment.

## Capture and permissions

- [ ] Confirm mirroring starts disabled for a newly paired phone. Enable it on one side and verify Start stays unavailable until both sides allow it.
- [ ] Start, decline Android's consent dialog and confirm the PC returns to idle without starting the capture service. Start again, cancel from the PC while consent is open, then approve that stale dialog. Confirm it cannot start a new stream.
- [ ] Approve entire-screen capture. Verify real motion is visible. On Android 14 or newer, repeat with single-app capture and confirm that only the chosen app appears. Verify a protected screen stays blank or redacted as Android provides it.
- [ ] Leave a static screen visible for at least one minute. Confirm the stream stays connected, rendered FPS falls to the idle rate and motion resumes without restarting.
- [ ] Verify local Stop, desktop Stop, Android's system stop action, both OpenLink permission switches, screen lock, disconnect and unpairing. Record time to the last rendered picture and time for the phone's capture notification to disappear. Reconnecting must require fresh consent.

## Viewer and resource use

- [ ] Rotate portrait → landscape → portrait. Check that content fills the correct aspect ratio with letterboxing as needed. Check Actual size, Fit to window, window resize, fullscreen and Escape.
- [ ] Switch among Performance, Balanced and Battery saver during capture. On hardware that supports it, run repeatable 60 Hz motion for 30 seconds in Balanced at the phone's 1080p-class size. Record received and rendered FPS, dropped pictures, decoder time and network queueing (median and 95th percentile).
- [ ] Check the Android encoder's hardware status in OpenLink. On Windows, check Video Decode activity for the OpenLink WebView2 process while mirroring and compare with idle. Record the decoder name if exposed by platform diagnostics. The viewer's acceleration preference alone does not establish the decoder implementation.
- [ ] Measure idle, streaming and post-stop CPU, GPU and memory for OpenLink, its WebView2 descendants and the phone process. Repeat start/stop five times. Close to tray while streaming with the memory saver enabled and confirm the phone stops and the WebView2 descendants exit. Reopen and confirm the control connection stayed up.
- [ ] Measure glass-to-glass latency by filming the Windows viewer and Android phone in the same high-frame-rate camera shot while showing a counter or abrupt visual change. Count frames between the phone and PC changes and report the camera frame rate and sample count.

## Congestion and regressions

- [ ] While displaying motion, constrain the test LAN below the encoder's current bitrate for at least 15 seconds, then remove the constraint. Record actual link throughput, target and received bitrate, resolution, queue age and recovery time. Verify that old video does not accumulate and that recovery starts at a clean IDR.
- [ ] While sharing, send clipboard text in both directions and transfer a small file each way. Verify completion and content. Exercise notification reply, media play/pause, album artwork and Find my phone using synthetic or test content.
- [ ] Connect an older peer without screen support. Verify the existing features still work and that the PC reports mirroring as unavailable for that phone.
