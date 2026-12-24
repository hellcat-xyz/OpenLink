<#
.SYNOPSIS
    M2.1 spike S1: Android Keystore identity + Conscrypt TLS 1.3 against the rustls spike server.

.DESCRIPTION
    Builds and starts `s1-server --enroll` on a free loopback port, forwards its three ports to
    the connected device with `adb reverse` (testing only), runs S1KeystoreTlsTest, and writes the
    device log (tag OpenLinkS1) and the server log to target\spikes\s1-<time>.log.
    Set ANDROID_SERIAL to choose a device when several are connected.
#>
[CmdletBinding()]
param()

$ErrorActionPreference = 'Continue'
$repo = Split-Path -Parent $PSScriptRoot
$androidDir = Join-Path $repo 'apps\android'
$adb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
if (-not $env:JAVA_HOME) { $env:JAVA_HOME = 'D:\Android Studio\jbr' }
$outDir = Join-Path $repo 'target\spikes'
New-Item -ItemType Directory -Force $outDir | Out-Null
$report = Join-Path $outDir ("s1-{0:yyyyMMdd-HHmmss}.log" -f (Get-Date))

& cargo build -p spike-s1-tls --bin s1-server --manifest-path (Join-Path $repo 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$exe = Join-Path $repo 'target\debug\s1-server.exe'
$stdout = [IO.Path]::GetTempFileName(); $stderr = [IO.Path]::GetTempFileName()
$server = $null; $ports = @(); $exitCode = 1
try {
    $server = Start-Process -FilePath $exe -ArgumentList '--enroll' -PassThru -NoNewWindow -RedirectStandardOutput $stdout -RedirectStandardError $stderr
    $line = $null; $deadline = (Get-Date).AddSeconds(15)
    while (-not $line -and (Get-Date) -lt $deadline -and -not $server.HasExited) {
        $line = Get-Content $stdout -TotalCount 1 -ErrorAction SilentlyContinue
        if (-not $line) { Start-Sleep -Milliseconds 100 }
    }
    if ($line -notmatch '^listening 127\.0\.0\.1:(\d+) fingerprint ([0-9a-f]{64}) open 127\.0\.0\.1:(\d+) impostor 127\.0\.0\.1:(\d+) intent 127\.0\.0\.1:(\d+)$') { throw "unexpected server output: $line" }
    $main = $Matches[1]; $fp = $Matches[2]; $open = $Matches[3]; $impostor = $Matches[4]; $intent = $Matches[5]
    Write-Host "==> s1-server main=$main open=$open impostor=$impostor fingerprint=$($fp.Substring(0,12))..."
    foreach ($p in $main, $open, $impostor, $intent) {
        & $adb reverse "tcp:$p" "tcp:$p"
        if ($LASTEXITCODE -ne 0) { throw 'adb reverse failed; is a device connected?' }
        $ports += $p
    }
    & $adb logcat -c
    Push-Location $androidDir
    try {
        & .\gradlew.bat :app:connectedDebugAndroidTest --console=plain `
            "-Pandroid.testInstrumentationRunnerArguments.class=io.github.hellcatxyz.openlink.spike.S1KeystoreTlsTest" `
            "-Pandroid.testInstrumentationRunnerArguments.s1Port=$main" `
            "-Pandroid.testInstrumentationRunnerArguments.s1OpenPort=$open" `
            "-Pandroid.testInstrumentationRunnerArguments.s1ImpostorPort=$impostor" `
            "-Pandroid.testInstrumentationRunnerArguments.s1IntentPort=$intent" `
            "-Pandroid.testInstrumentationRunnerArguments.s1ServerFp=$fp"
        $exitCode = $LASTEXITCODE
    } finally { Pop-Location }
}
finally {
    foreach ($p in $ports) { & $adb reverse --remove "tcp:$p" 2>$null | Out-Null }
    if ($server -and -not $server.HasExited) { Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue; $server.WaitForExit(5000) | Out-Null }
    $device = & $adb logcat -d -s 'OpenLinkS1:I' 2>$null
    @('=== device log (OpenLinkS1) ===') + $device + @('', '=== s1-server log ===') + (Get-Content $stderr -ErrorAction SilentlyContinue) | Set-Content -Encoding UTF8 $report
    Remove-Item $stdout, $stderr -ErrorAction SilentlyContinue
    Write-Host "==> report: $report"
}
if ($exitCode -eq 0) { Write-Host '==> S1: PASSED' } else { Write-Host "==> S1: FAILED (exit $exitCode)" }
exit $exitCode