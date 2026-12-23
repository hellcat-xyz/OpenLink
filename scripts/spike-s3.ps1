<#
.SYNOPSIS
    M2.1 spike S3: Android background connectivity (and the S2 NSD check on the phone).

.DESCRIPTION
    -Automated   Emulator run. Starts s1-server on loopback (the emulator reaches it as 10.0.2.2),
                 runs S3LocalNetworkTest with ACCESS_LOCAL_NETWORK revoked, then starts the
                 foreground service and drives: foreground, HOME (background), screen off, forced
                 Doze, app standby bucket "restricted", airplane mode on/off. Writes
                 target\spikes\s3-<time>.log with the phone log and the server log.
    -Start       Physical phone: install, grant permissions, start the service against a server you
                 run yourself (see docs/spikes/S3-android-background.md). Needs -HostAddress,
                 -Port, -Fingerprint.
    -Collect     Physical phone: copy the phone's spike log into target\spikes and stop the service.
    -Nsd         Run S3NsdDiscoveryTest (S2 phone check) while a PC advertiser is running.
    Uses ANDROID_SERIAL when several devices are connected. USB/adb is used only to install, drive
    and read the experiment; the connection under test never uses adb.
#>
[CmdletBinding()]
param(
    [switch]$Automated,
    [switch]$Start,
    [switch]$Collect,
    [switch]$Nsd,
    [string]$HostAddress,
    [int]$Port,
    [string]$Fingerprint,
    [int]$StepSeconds = 75,
    [int]$DozeSeconds = 240
)

$ErrorActionPreference = 'Continue'
$repo = Split-Path -Parent $PSScriptRoot
$androidDir = Join-Path $repo 'apps\android'
$adb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
if (-not $env:JAVA_HOME) { $env:JAVA_HOME = 'D:\Android Studio\jbr' }
$pkg = 'io.github.hellcatxyz.openlink'
$runner = "$pkg.test/androidx.test.runner.AndroidJUnitRunner"
$outDir = Join-Path $repo 'target\spikes'
New-Item -ItemType Directory -Force $outDir | Out-Null
$report = Join-Path $outDir ("s3-{0:yyyyMMdd-HHmmss}.log" -f (Get-Date))

function Say($text) { $line = "{0:HH:mm:ss} $text" -f (Get-Date); Write-Host $line; Add-Content -Path $report -Value $line }
function Adb { & $adb @args 2>&1 }
function Install {
    Push-Location $androidDir
    try { & .\gradlew.bat :app:installDebug :app:installDebugAndroidTest --console=plain -q; if ($LASTEXITCODE -ne 0) { throw 'install failed' } } finally { Pop-Location }
}
function Instrument($class, [hashtable]$extra) {
    $a = @('shell', 'am', 'instrument', '-w', '-e', 'class', $class)
    foreach ($k in $extra.Keys) { $a += @('-e', $k, "$($extra[$k])") }
    $a += $runner
    $out = & $adb @a 2>&1
    Add-Content -Path $report -Value $out
    return ($out -join "`n")
}
function Grant { foreach ($p in 'ACCESS_LOCAL_NETWORK', 'POST_NOTIFICATIONS') { Adb shell pm grant $pkg "android.permission.$p" | Out-Null } }
function StartService($h, $p, $fp, [switch]$Clear) {
    $a = @('shell', 'am', 'start', '-n', "$pkg/.spike.SpikeActivity", '--es', 'host', $h, '--ei', 'port', "$p", '--es', 'fp', $fp)
    if ($Clear) { $a += @('--ez', 'clear', 'true') }
    & $adb @a 2>&1 | Out-Null
}
function PhoneLog { Adb shell run-as $pkg cat files/s3-log.txt }
function Wait($seconds, $what) { Say "-- $what for $seconds s"; Start-Sleep -Seconds $seconds }

if ($Automated) {
    & cargo build -p spike-s1-tls --bin s1-server --manifest-path (Join-Path $repo 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $stdout = [IO.Path]::GetTempFileName(); $stderr = [IO.Path]::GetTempFileName()
    $server = Start-Process -FilePath (Join-Path $repo 'target\debug\s1-server.exe') -ArgumentList '--enroll' -PassThru -NoNewWindow -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    try {
        $line = $null; $deadline = (Get-Date).AddSeconds(15)
        while (-not $line -and (Get-Date) -lt $deadline) { $line = Get-Content $stdout -TotalCount 1 -ErrorAction SilentlyContinue; Start-Sleep -Milliseconds 100 }
        if ($line -notmatch '^listening 127\.0\.0\.1:(\d+) fingerprint ([0-9a-f]{64})') { throw "unexpected server output: $line" }
        $port_ = $Matches[1]; $fp = $Matches[2]
        Say "s1-server port $port_; device $((Adb shell getprop ro.product.model) -join '') sdk $((Adb shell getprop ro.build.version.sdk) -join '')"
        Install
        Adb reverse "tcp:$port_" "tcp:$port_" | Out-Null   # only for the loopback check
        Adb shell pm revoke $pkg android.permission.ACCESS_LOCAL_NETWORK | Out-Null
        Say '== local network permission test'
        $r = Instrument "$pkg.spike.S3LocalNetworkTest" @{ s3Host = '10.0.2.2'; s3Port = $port_ }
        Say ("instrumentation: " + (($r -split "`n") | Where-Object { $_ -match '^(OK|FAILURES)' }))
        Adb reverse --remove "tcp:$port_" | Out-Null
        Adb shell am force-stop $pkg | Out-Null

        Say '== foreground service timeline'
        Grant
        Adb shell input keyevent KEYCODE_WAKEUP | Out-Null
        Adb shell wm dismiss-keyguard | Out-Null
        StartService '10.0.2.2' $port_ $fp -Clear
        Wait $StepSeconds 'foreground (launcher activity finished, service running)'
        Adb shell input keyevent KEYCODE_HOME | Out-Null
        Wait $StepSeconds 'background (HOME)'
        Adb shell input keyevent KEYCODE_SLEEP | Out-Null
        Wait $StepSeconds 'screen off'
        Adb shell dumpsys battery unplug | Out-Null
        Say ("deviceidle force-idle: " + ((Adb shell dumpsys deviceidle force-idle) -join ' '))
        Wait $DozeSeconds 'forced deep Doze'
        Say ("deviceidle unforce: " + ((Adb shell dumpsys deviceidle unforce) -join ' '))
        Adb shell dumpsys battery reset | Out-Null
        Adb shell input keyevent KEYCODE_WAKEUP | Out-Null
        Say ("standby bucket before: " + ((Adb shell am get-standby-bucket $pkg) -join ''))
        Adb shell am set-standby-bucket $pkg restricted | Out-Null
        Say ("standby bucket now: " + ((Adb shell am get-standby-bucket $pkg) -join ''))
        Wait $StepSeconds 'standby bucket restricted'
        Adb shell am set-standby-bucket $pkg active | Out-Null
        Say ("airplane mode on: " + ((Adb shell cmd connectivity airplane-mode enable) -join ' '))
        Wait 40 'airplane mode'
        Say ("airplane mode off: " + ((Adb shell cmd connectivity airplane-mode disable) -join ' '))
        Wait 45 'network back'
        Say '== phone log'; Add-Content -Path $report -Value (PhoneLog)
        Adb shell am start -n "$pkg/.spike.SpikeActivity" --ez stop true | Out-Null
        Start-Sleep -Seconds 3
    }
    finally {
        if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue }
        Add-Content -Path $report -Value @('', '== s1-server log') ; Add-Content -Path $report -Value (Get-Content $stderr -ErrorAction SilentlyContinue)
        Remove-Item $stdout, $stderr -ErrorAction SilentlyContinue
        Write-Host "==> report: $report"
    }
}
elseif ($Start) {
    if (-not $HostAddress -or -not $Port -or -not $Fingerprint) { throw '-Start needs -HostAddress, -Port and -Fingerprint (from the s1-server output line)' }
    Install
    Grant
    StartService $HostAddress $Port $Fingerprint -Clear
    Start-Sleep -Seconds 5
    Say "service started against ${HostAddress}:$Port; first log lines:"
    Add-Content -Path $report -Value (PhoneLog)
    PhoneLog | Select-Object -First 10 | ForEach-Object { Write-Host $_ }
}
elseif ($Collect) {
    Add-Content -Path $report -Value (PhoneLog)
    Adb shell am start -n "$pkg/.spike.SpikeActivity" --ez stop true | Out-Null
    Write-Host "==> phone log copied to $report"
}
elseif ($Nsd) {
    Install
    $r = Instrument "$pkg.spike.S3NsdDiscoveryTest" @{ s3NsdSeconds = 20 }
    Add-Content -Path $report -Value (Adb logcat -d -s 'OpenLinkS3:I')
    Write-Host (($r -split "`n") | Where-Object { $_ -match '^(OK|FAILURES)' })
    Adb logcat -d -s 'OpenLinkS3:I' | Select-Object -Last 3 | ForEach-Object { Write-Host $_ }
    Write-Host "==> report: $report"
}
else {
    Get-Help $MyInvocation.MyCommand.Path -Detailed
}
