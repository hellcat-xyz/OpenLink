# Spikes S1–S3 on the physical phone — procedure for the owner

Device: Samsung Galaxy A26 (SM-A266B), Android 17. Everything below uses USB debugging only to install, start and read the experiment. The connection under test runs over Wi-Fi, except S1, which uses `adb reverse` by design.

## 0. Prerequisites

- PC and phone on the **same Wi-Fi router**. The phone's own hotspot is not suitable for S3, because turning the phone's Wi-Fi off does not change the hotspot link.
- On the PC, set that Wi-Fi network to **Private**: Settings → Network & internet → Wi-Fi → (network) → Network profile type → Private.
- Phone: Developer options → USB debugging on. Connect USB and accept the RSA prompt.
- Check: `& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" devices` lists the phone. If an emulator also runs, set `$env:ANDROID_SERIAL = '<phone serial>'`.

## 1. S1 on the phone (10 minutes, USB)

```powershell
.\scripts\spike-s1.ps1
```

Send me the report path it prints (`target\spikes\s1-*.log`). The lines to check are `key security=…` (expect `tee` or `strongbox`), `strongbox …`, and `digests SHA256 -> …`.

## 2. S2: does the phone discover the PC? (5 minutes, Wi-Fi)

Terminal A (leave running, 2 minutes):
```powershell
cargo build -p spike-s2-mdns
.\target\debug\spike-s2-mdns.exe advertise --seconds 120
```
If Windows asks whether to allow `spike-s2-mdns`, allow **Private networks** only.

Terminal B, while A runs:
```powershell
.\scripts\spike-s3.ps1 -Nsd
```
Repeat with `.\target\debug\spike-s2-mdns.exe win-advertise --seconds 120` in terminal A.

## 3. S3: background connectivity (about 90 minutes, mostly waiting)

Terminal A, the server (leave running for the whole test). Replace the address with the PC's Wi-Fi IPv4 address (`ipconfig`):
```powershell
cargo run -p spike-s1-tls --bin s1-server -- --bind 192.168.1.20:47100 --enroll 2> s3-server.log
```
It prints `listening 192.168.1.20:47100 fingerprint <64 hex> …`. If Windows asks about `s1-server`, allow **Private networks** only.

Terminal B, start the phone side:
```powershell
.\scripts\spike-s3.ps1 -Start -HostAddress 192.168.1.20 -Port 47100 -Fingerprint <64 hex>
```
The first log lines should show `session established`. Then:

| Step | What you do | Duration |
|---|---|---|
| a | Leave the phone unlocked on the desk | 3 min |
| b | Press Home | 3 min |
| c | Lock the screen (power button) | 5 min |
| d | **Unplug USB** (charging prevents Doze), leave the phone locked and still | 60 min |
| e | Turn Wi-Fi off on the phone, wait 1 min, turn it on, wait 2 min (unlock only for this) | 5 min |
| f | Move away from the router until Wi-Fi drops, come back (optional) | 5 min |
| g | Plug USB back in, write down the clock time of each step | — |

Collect:
```powershell
.\scripts\spike-s3.ps1 -Collect
```
Send me the report path and `s3-server.log`. Do not change Samsung battery settings for the first run; for a second run, set OpenLink to **Unrestricted** (Settings → Apps → OpenLink → Battery) and repeat steps c–d, so the two runs can be compared.

Optional, recorded alongside: Settings → Battery → Background usage limits (whether "Put unused apps to sleep" is on).

## 4. Cleanup

- Stop terminal A with Ctrl+C.
- Windows Security → Firewall & network protection → Allow an app through firewall → remove `s1-server` and `spike-s2-mdns` entries (the two existing `spike-s2-mdns` Public rules came from the earlier prompt).
- The debug app can stay installed or be removed with `adb uninstall io.github.hellcatxyz.openlink`.
