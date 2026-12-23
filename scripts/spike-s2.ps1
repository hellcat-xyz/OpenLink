<#
.SYNOPSIS
    M2.1 spike S2: mdns-sd next to the Windows mDNS responder, on this PC only.

.DESCRIPTION
    Runs the local scenarios and writes target\spikes\s2-<time>.log:
      1. environment: network profile, adapters, UDP 5353 owners, mDNS firewall rules
      2. mdns-sd socket and interface status
      3. mdns-sd advertise + mdns-sd browse (separate processes) + Windows DNS-SD browse +
         Windows resolver (Resolve-DnsName) for the advertised host name; graceful unregister
      4. Windows DNS-SD advertise + mdns-sd browse
      5. advertise without unregister (crash): what a running browser sees
      6. browse with every interface disabled (multicast unavailable)
      7. firewall rules Windows may have added for the spike binary
    The script never changes firewall settings. Discovery from the phone is a separate,
    manual step (see docs/spikes/S2-windows-mdns.md).
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Continue'
$repo = Split-Path -Parent $PSScriptRoot
$outDir = Join-Path $repo 'target\spikes'
New-Item -ItemType Directory -Force $outDir | Out-Null
$report = Join-Path $outDir ("s2-{0:yyyyMMdd-HHmmss}.log" -f (Get-Date))
& cargo build -p spike-s2-mdns --manifest-path (Join-Path $repo 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$exe = Join-Path $repo 'target\debug\spike-s2-mdns.exe'

function Section($title) { "`n=== $title ===" | Tee-Object -FilePath $report -Append }
function Out($lines) { $lines | Tee-Object -FilePath $report -Append }
function Owners5353 {
    Get-NetUDPEndpoint -LocalPort 5353 -ErrorAction SilentlyContinue | ForEach-Object {
        $p = Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue
        $svc = (Get-CimInstance Win32_Service -Filter "ProcessId=$($_.OwningProcess)" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Name) -join ','
        "{0,-28} pid={1,-6} {2} {3}" -f $_.LocalAddress, $_.OwningProcess, $p.ProcessName, $svc
    }
}
function Start-Bg($arguments, $name) {
    $o = Join-Path $outDir "$name.out"; $e = Join-Path $outDir "$name.err"
    $proc = Start-Process -FilePath $exe -ArgumentList $arguments -PassThru -NoNewWindow -RedirectStandardOutput $o -RedirectStandardError $e
    [pscustomobject]@{ Proc = $proc; Out = $o; Err = $e; Name = $name }
}
function Finish($bg) {
    $bg.Proc.WaitForExit(60000) | Out-Null
    if (-not $bg.Proc.HasExited) { Stop-Process -Id $bg.Proc.Id -Force }
    Out "--- $($bg.Name) (exit $($bg.Proc.ExitCode))"
    Out (Get-Content $bg.Out); Out (Get-Content $bg.Err)
    Remove-Item $bg.Out, $bg.Err -ErrorAction SilentlyContinue
}

Section 'environment'
Out ("Windows {0} build {1}" -f (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').DisplayVersion, [Environment]::OSVersion.Version.Build)
Out (Get-NetConnectionProfile | ForEach-Object { "profile: {0} | {1}" -f $_.InterfaceAlias, $_.NetworkCategory })
Out (Get-NetAdapter | Where-Object Status -eq 'Up' | ForEach-Object { "adapter up: {0} ({1}) virtual={2}" -f $_.Name, $_.InterfaceDescription, $_.Virtual })
Out 'UDP 5353 before:'; Out (Owners5353)
Out (Get-NetFirewallRule -DisplayGroup 'mDNS' -ErrorAction SilentlyContinue | Where-Object Direction -eq 'Inbound' | ForEach-Object {
    "rule: {0} {1} {2} profile={3} service={4}" -f $_.DisplayName, $_.Action, $_.Enabled, $_.Profile, ($_ | Get-NetFirewallServiceFilter).Service })

Section 'mdns-sd status'
Out (& $exe status 2>&1)

Section 'mdns-sd advertise, mdns-sd browse, Windows DNS-SD browse, Windows resolver'
$adv = Start-Bg @('advertise', '--seconds', '14') 'adv'
Start-Sleep -Seconds 2
Out 'UDP 5353 while advertising:'; Out (Owners5353)
$host_ = (Get-Content $adv.Out | Select-String 'registered (openlink-[0-9a-f]{8})' | ForEach-Object { $_.Matches[0].Groups[1].Value }) | Select-Object -First 1
$br = Start-Bg @('browse', '--seconds', '6') 'browse-mdns-sd'
$wb = Start-Bg @('win-browse', '--seconds', '6') 'browse-windows'
if ($host_) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $r = Resolve-DnsName -Name "$host_.local" -Type A -ErrorAction SilentlyContinue
    Out ("Resolve-DnsName $host_.local -> {0} in {1} ms" -f (($r | Where-Object Type -eq 'A' | ForEach-Object IPAddress) -join ', '), $sw.ElapsedMilliseconds)
}
Finish $br; Finish $wb
# A browser that is running when the advertiser unregisters.
$br2 = Start-Bg @('browse', '--seconds', '12') 'browse-during-unregister'
Finish $adv; Finish $br2

Section 'Windows DNS-SD advertise, mdns-sd browse'
$wadv = Start-Bg @('win-advertise', '--seconds', '10') 'win-adv'
Start-Sleep -Seconds 2
Out 'UDP 5353 while Windows advertises:'; Out (Owners5353)
$br3 = Start-Bg @('browse', '--seconds', '6') 'browse-mdns-sd-win'
Finish $br3; Finish $wadv

Section 'advertise without unregister (simulated crash)'
$br4 = Start-Bg @('browse', '--seconds', '15') 'browse-after-crash'
Start-Sleep -Seconds 1
$crash = Start-Bg @('advertise', '--seconds', '3', '--no-cleanup') 'adv-crash'
Finish $crash; Finish $br4

Section 'multicast unavailable: every interface disabled'
Out (& $exe browse --seconds 5 --no-interfaces 2>&1)

Section 'firewall rules for the spike binary (created by Windows if its prompt was answered)'
$rules = Get-NetFirewallApplicationFilter -ErrorAction SilentlyContinue | Where-Object { $_.Program -like '*spike-s2-mdns*' }
if ($rules) { Out ($rules | ForEach-Object { $rule = $_ | Get-NetFirewallRule; "rule: {0} {1} {2} profile={3} program={4}" -f $rule.DisplayName, $rule.Direction, $rule.Action, $rule.Profile, $_.Program }) } else { Out 'none' }
Out 'UDP 5353 after:'; Out (Owners5353)
Write-Host "==> report: $report"
