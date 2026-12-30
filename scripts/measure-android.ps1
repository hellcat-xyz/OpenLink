<#
.SYNOPSIS
  Samples PSS, RSS and memory categories of OpenLink on an explicitly selected ADB target.

.EXAMPLE
  .\scripts\measure-android.ps1 -Adb C:\Android\platform-tools\adb.exe -Serial emulator-5554 -Scenario background -Out target/perf/before-android
#>
param(
    [string]$Adb = 'adb',
    [Parameter(Mandatory)][string]$Serial,
    [ValidatePattern('^[a-zA-Z0-9_.]+$')][string]$Package = 'io.github.hellcatxyz.openlink',
    [ValidateRange(1, 3600)][int]$Samples = 12,
    [ValidateRange(1, 3600)][int]$IntervalSeconds = 5,
    [string]$Scenario = 'foreground',
    [string]$Out = "target/perf/android-$(Get-Date -Format yyyyMMdd-HHmmss)"
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/performance-statistics.ps1"

function Read-Device([string[]]$Arguments) {
    $output = & $Adb -s $Serial shell @Arguments
    if ($LASTEXITCODE -ne 0) { throw "adb shell $($Arguments[0]) failed ($LASTEXITCODE)." }
    $output -join "`n"
}

if (Test-Path -LiteralPath "$Out/processes.csv") { throw 'Choose an output directory without an existing capture.' }
$null = New-Item -ItemType Directory -Force -Path $Out
$packageState = Read-Device @('dumpsys', 'package', $Package)
if ($packageState -notmatch '(?m)^\s*versionName=(.+)$') { throw "Package $Package is not installed." }
$version = $Matches[1].Trim()
$metadata = [ordered]@{
    scenario = $Scenario
    package = $Package
    version = $version
    capturedUtc = [datetime]::UtcNow.ToString('o')
    device = (Read-Device @('getprop', 'ro.product.model')).Trim()
    sdk = (Read-Device @('getprop', 'ro.build.version.sdk')).Trim()
    build = (Read-Device @('getprop', 'ro.build.id')).Trim()
    emulator = (Read-Device @('getprop', 'ro.kernel.qemu')).Trim() -eq '1'
    samples = $Samples
    intervalSeconds = $IntervalSeconds
}
$metadata | ConvertTo-Json | Set-Content -LiteralPath "$Out/run.json" -Encoding UTF8

function Read-KiB([string]$mem, [string]$label) {
    if ($mem -match ("(?m)\b" + [regex]::Escape($label) + ':\s*(-?\d+)')) {
        $size = [long]$Matches[1]
        if ($size -ge 0) { return $size / 1024 }
    }
}

$clock = [Diagnostics.Stopwatch]::StartNew()
$totals = [System.Collections.Generic.List[object]]::new()
for ($sample = 1; $sample -le $Samples; $sample++) {
    $elapsed = $clock.Elapsed.TotalSeconds
    $mem = Read-Device @('dumpsys', 'meminfo', '--package', $Package)
    $headers = [regex]::Matches($mem, '(?m)^\*\* MEMINFO in pid (\d+) \[([^\]]+)\] \*\*\s*$')
    $rows = @(for ($index = 0; $index -lt $headers.Count; $index++) {
        $header = $headers[$index]
        $start = $header.Index + $header.Length
        $end = if ($index + 1 -lt $headers.Count) { $headers[$index + 1].Index } else { $mem.Length }
        $section = $mem.Substring($start, $end - $start)
        $pss = Read-KiB $section 'TOTAL PSS'
        if ($null -eq $pss) { throw "Missing TOTAL PSS for PID $($header.Groups[1].Value), sample $sample." }
        [pscustomobject]@{
            Sample = $sample
            ElapsedSeconds = [math]::Round($elapsed, 3)
            Id = $header.Groups[1].Value
            Process = $header.Groups[2].Value
            PssMiB = $pss
            RssMiB = Read-KiB $section 'TOTAL RSS'
            JavaPssMiB = Read-KiB $section 'Java Heap'
            NativePssMiB = Read-KiB $section 'Native Heap'
            GraphicsPssMiB = Read-KiB $section 'Graphics'
        }
    })
    if (!$rows.Count) { throw "No live $Package processes reported in sample $sample." }
    $rows | Export-Csv -LiteralPath "$Out/processes.csv" -Append -NoTypeInformation
    $total = [ordered]@{
        Sample = $sample; ElapsedSeconds = [math]::Round($elapsed, 3); Processes = $rows.Count
        PssMiB = ($rows | Measure-Object PssMiB -Sum).Sum
    }
    # Sum PSS, which apportions shared RAM. Keep RSS and memory categories per process.
    $totals.Add([pscustomobject]$total)
    if ($sample -lt $Samples) {
        $remainingMs = ($sample * $IntervalSeconds - $clock.Elapsed.TotalSeconds) * 1000
        if ($remainingMs -gt 0) { Start-Sleep -Milliseconds ([int]$remainingMs) }
    }
}
$totals | Export-Csv -LiteralPath "$Out/totals.csv" -NoTypeInformation
$stats = @(Get-Statistics $totals @('Processes', 'PssMiB'))
$stats | Export-Csv -LiteralPath "$Out/statistics.csv" -NoTypeInformation
$stats | Format-Table -AutoSize
