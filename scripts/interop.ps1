<#
.SYNOPSIS
    Runs the Kotlin interoperability tests against the Rust development server.

.DESCRIPTION
    Builds openlink-cli, starts `openlink-cli serve` on a free loopback port, runs
    `gradlew :core:interopTest` against it and always stops the server afterwards.
    With -Android, it also forwards the port to a connected emulator or device with
    `adb reverse` and runs the instrumented test in :app.

    All traffic is plaintext on 127.0.0.1 and synthetic (protocol/specification.md §2.2).

.PARAMETER Android
    Also run the instrumented test on the connected Android device or emulator.
#>
[CmdletBinding()]
param(
    [switch]$Android
)

# Native tools (cargo, gradle, adb) write progress to stderr. Under Windows PowerShell 5.1 with
# redirected output, 'Stop' would turn that into terminating errors, so failures are detected
# through exit codes and explicit -ErrorAction Stop on cmdlets instead.
$ErrorActionPreference = 'Continue'
$repo = Split-Path -Parent $PSScriptRoot
$androidDir = Join-Path $repo 'apps\android'

if (-not $env:JAVA_HOME) {
    $jbr = 'D:\Android Studio\jbr'
    if (Test-Path $jbr) { $env:JAVA_HOME = $jbr } else { throw 'JAVA_HOME is not set and the Android Studio JBR was not found.' }
}

Write-Host '==> Building openlink-cli'
& cargo build -p openlink-cli --manifest-path (Join-Path $repo 'Cargo.toml')
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$exe = Join-Path $repo 'target\debug\openlink-cli.exe'
if (-not (Test-Path $exe)) { $exe = Join-Path $repo 'target/debug/openlink-cli' }
$stdout = [IO.Path]::GetTempFileName()
$stderr = [IO.Path]::GetTempFileName()
$server = $null
$reversed = $null
$exitCode = 1

try {
    Write-Host '==> Starting openlink-cli serve'
    $server = Start-Process -FilePath $exe -ArgumentList 'serve' -PassThru -NoNewWindow -ErrorAction Stop `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr

    $addr = $null
    $deadline = (Get-Date).AddSeconds(10)
    while (-not $addr -and (Get-Date) -lt $deadline) {
        if ($server.HasExited) { break }
        $line = Get-Content $stdout -TotalCount 1 -ErrorAction SilentlyContinue
        if ($line -match '^listening (127\.0\.0\.1:\d+)$') { $addr = $Matches[1] } else { Start-Sleep -Milliseconds 100 }
    }
    if (-not $addr) {
        Get-Content $stderr -ErrorAction SilentlyContinue | Write-Host
        throw 'openlink-cli serve did not report its address within 10 s.'
    }
    Write-Host "==> Server listening on $addr"

    Push-Location $androidDir
    try {
        Write-Host '==> Kotlin interop tests (JVM)'
        & .\gradlew.bat :core:interopTest "-Popenlink.interop.addr=$addr" --console=plain
        $exitCode = $LASTEXITCODE

        if ($exitCode -eq 0 -and $Android) {
            $port = $addr.Split(':')[1]
            $adb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
            Write-Host "==> adb reverse tcp:$port tcp:$port"
            & $adb reverse "tcp:$port" "tcp:$port"
            if ($LASTEXITCODE -ne 0) { throw 'adb reverse failed; is an emulator or device connected?' }
            $reversed = $port
            Write-Host '==> Instrumented test on the Android runtime'
            & .\gradlew.bat :app:connectedDebugAndroidTest "-Pandroid.testInstrumentationRunnerArguments.openlinkPort=$port" --console=plain
            $exitCode = $LASTEXITCODE
        }
    }
    finally {
        Pop-Location
    }
}
finally {
    if ($reversed) {
        & (Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe') reverse --remove "tcp:$reversed" 2>$null | Out-Null
    }
    if ($server -and -not $server.HasExited) {
        Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
        $server.WaitForExit(5000) | Out-Null
    }
    Write-Host '--- server log (stderr) ---'
    Get-Content $stderr -ErrorAction SilentlyContinue | Select-Object -Last 40 | Write-Host
    Remove-Item $stdout, $stderr -ErrorAction SilentlyContinue
}

if ($exitCode -eq 0) { Write-Host '==> Interop: PASSED' } else { Write-Host "==> Interop: FAILED (exit $exitCode)" }
exit $exitCode
