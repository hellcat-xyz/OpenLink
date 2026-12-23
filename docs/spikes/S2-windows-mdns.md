# Spike S2 — mDNS on Windows next to the Windows mDNS responder

Status: PC-side verified 2026-12-23. **Phone-side discovery pending** (needs the physical phone on the same Wi-Fi; the emulator's NAT network carries no multicast from the host).

## Question

Can `mdns-sd` 0.23 advertise and browse `_openlink._tcp` on Windows while the Windows mDNS responder (`dnscache`) and other apps hold UDP 5353? On which interfaces? Is a service removed cleanly, and what happens after a crash? What happens when multicast is unavailable, and what does Windows Firewall require? How does Windows' own DNS-SD API (`DnsServiceRegister`, served by `dnscache`) compare?

## Experiment

`spikes/s2-mdns` (one binary): `status`, `advertise`, `browse` with mdns-sd; `win-advertise`, `win-browse` with the Windows DNS-SD API (`windows-sys` FFI; this spike crate allows `unsafe`, production crates do not). `scripts/spike-s2.ps1` runs every scenario on this PC and writes `target/spikes/s2-*.log`. It never changes firewall settings.

Environment: Windows 11 26H2 build 26300. Wi-Fi joined to the phone's hotspot ("Galaxy A26 5G …"), network profile **Public**. Up adapters: Wi-Fi, two VMware virtual adapters; NordLynx VPN and several APIPA adapters present. UDP 5353 was already held by `svchost` (`Dnscache`), Opera and adb.

## Results (PC only)

| Check | Result |
|---|---|
| Binding next to `dnscache` | mdns-sd bound UDP 5353 on IPv4 and IPv6 (`SO_REUSEADDR`) and joined the multicast groups on every interface with no error |
| Interfaces used by default | Loopback, Wi-Fi, VMware VMnet1, VMware VMnet8. IPv6 link-local addresses included. VPN and APIPA adapters were not used |
| mdns-sd → mdns-sd (two processes) | found and resolved in 36 ms; answers are per interface (each interface's own addresses) |
| mdns-sd → Windows DNS-SD browse | found in 4 ms; SRV and TXT (`v=1`, `id`) resolved; addresses resolved per interface |
| mdns-sd → Windows resolver | `Resolve-DnsName openlink-<id>.local` returned the VMnet1 address first, after 1.6 s |
| Windows DNS-SD advertise → mdns-sd browse | found and resolved in 44 ms; host = the PC's **computer name** (`desktop-….local`) |
| Windows DNS-SD with another host name | service found, host **never resolved**, also when an IPv4 address is passed explicitly. `dnscache` answers address queries only for the computer name |
| Graceful unregister | a running mdns-sd browser reported `removed` (goodbye packets) |
| Crash (exit without unregister) | a running browser kept the service for the whole 15 s observation; records live until their TTL (mdns-sd default PTR/TXT TTL 4500 s, as reported by Windows) |
| All interfaces disabled (multicast unavailable) | browse returns no events and **no error**; the daemon shuts down cleanly |
| Firewall | After the run, Windows Defender Firewall had two **inbound Allow rules for `spike-s2-mdns.exe`, profile Public**. The spike did not create them; Windows creates such rules when its "allow access" prompt is answered. `dnscache` has built-in `mDNS (UDP-In)` allow rules for every profile |

Not verified: answers reaching another device over Wi-Fi; Android `NsdManager` discovering either advertiser; behavior on a network with client isolation; whether Windows answers `<computer name>.local` queries from other devices (the local lookup may come from its own cache).

## Conclusions

1. **Coexistence works on the PC.** mdns-sd and `dnscache` share UDP 5353 and see each other's services in both directions.
2. **Interface selection is required.** By default mdns-sd also answers on loopback and on virtual adapters (VMware here; Hyper-V/WSL elsewhere), and Windows' resolver even preferred a virtual address. Production must enable only up, non-loopback, non-virtual interfaces with a private IPv4 address (the same rule as the QR address list, specification §8.1), and re-evaluate on `IpAdd`/`IpDel` events.
3. **Firewall:** a program that receives mDNS itself (mdns-sd) needs inbound UDP allowed for its executable on the active profile. The TCP listener needs the same permission anyway. On a Public network neither works without the user's consent, which matches risk R3 and the "never change firewall settings" rule: the app detects the profile and explains it (M2.2/M3).
4. **Windows DNS-SD API** avoids a second responder and is covered by the built-in `dnscache` rules. However, it can only advertise the computer name as host name, which is a human-chosen name on many PCs (THREAT_MODEL T15, specification §10 "no human-readable name"). It also needs FFI (`unsafe`) in a Windows-only crate.
5. **Selected approach: keep mdns-sd (D-9)**, with interface filtering, host name `openlink-<first 8 characters of the device ID>.local`, and a short TTL for PTR/SRV/TXT (for example 120 s) so a crashed PC's record ages out quickly. Discovery stays a hint: the phone verifies the PC by its pinned fingerprint (§10). Fall back to last-known addresses when nothing is found within a few seconds, because mdns-sd gives no error when multicast is unavailable. Revisit the Windows API only if the phone test shows that unicast replies to mdns-sd are unreliable next to `dnscache`.

## Manual test with the phone (pending)

Prerequisites: PC and phone on the same Wi-Fi network (a home router is better than the phone's own hotspot), network profile **Private** on the PC (Settings → Network & internet → Wi-Fi → the network → Private). The app must hold `ACCESS_LOCAL_NETWORK` (the S3 test grants it).

```powershell
# On the PC: advertise for 120 s with mdns-sd, then with the Windows API
.\target\debug\spike-s2-mdns.exe advertise --seconds 120
.\target\debug\spike-s2-mdns.exe win-advertise --seconds 120
# If Windows asks whether to allow spike-s2-mdns on networks, answer for Private networks only.
```

On the phone, while one advertiser runs: `.\scripts\spike-s3.ps1 -Nsd` (runs `S3NsdDiscoveryTest`, see the S3 report) and compare with `adb logcat -s OpenLinkS3`.

Cleanup afterwards (your choice; OpenLink tooling never edits firewall rules): Windows Security → Firewall & network protection → Allow an app through firewall → remove `spike-s2-mdns` (and `s1-server` if you allowed it).
