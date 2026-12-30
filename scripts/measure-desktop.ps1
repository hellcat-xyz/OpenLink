<#
.SYNOPSIS
  Samples a running OpenLink process and its live descendants with Windows counters.

.DESCRIPTION
  Sessions run locally and write timestamped per-process rows, totals, and statistics. Pass
  dedicated helper PIDs explicitly if launched outside the process tree. Shared OS hosts
  require separate tracing. A missing interval CPU value denotes a change in the PID set.

.EXAMPLE
  .\scripts\measure-desktop.ps1 -Seconds 120 -Scenario tray-connected -Out target/perf/before-tray
#>
param(
    [int]$ProcessId = 0,
    [int[]]$HelperId = @(),
    [ValidateRange(1, 86400)][int]$Seconds = 30,
    [ValidateRange(1, 3600)][int]$IntervalSeconds = 1,
    [string]$Scenario = 'idle',
    [string]$Out = "target/perf/desktop-$(Get-Date -Format yyyyMMdd-HHmmss)"
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/performance-statistics.ps1"
. "$PSScriptRoot/process-tree.ps1"

if (!$ProcessId) {
    $candidates = @(Get-Process openlink -ErrorAction SilentlyContinue)
    if ($candidates.Count -ne 1) { throw "Expected one openlink.exe. Pass -ProcessId." }
    $ProcessId = $candidates[0].Id
}
$roots = @($ProcessId) + $HelperId
$root = Get-Process -Id $ProcessId
$exe = Get-Item -LiteralPath $root.Path
$hasProcessV2 = [bool](Get-Counter -ListSet 'Process V2' -ErrorAction SilentlyContinue)
if (Test-Path -LiteralPath "$Out/processes.csv") { throw 'Choose an output directory without an existing capture.' }
$null = New-Item -ItemType Directory -Force -Path $Out
$metadata = [ordered]@{
    scenario = $Scenario
    capturedUtc = [datetime]::UtcNow.ToString('o')
    windows = [Environment]::OSVersion.Version.ToString()
    processor = (Get-ItemProperty 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0').ProcessorNameString
    logicalProcessors = [Environment]::ProcessorCount
    exeVersion = $exe.VersionInfo.ProductVersion
    exeBytes = $exe.Length
    exeSha256 = (Get-FileHash -LiteralPath $exe.FullName).Hash
    processId = $ProcessId
    helperIds = $HelperId
    counterGroup = if ($hasProcessV2) { 'Process V2' } else { 'Win32_PerfRawData_PerfProc_Process' }
    intervalSeconds = $IntervalSeconds
    durationSeconds = $Seconds
}
$metadata | ConvertTo-Json | Set-Content -LiteralPath "$Out/run.json" -Encoding UTF8

$previous = @{}
$rootStarts = @{}
$clock = [Diagnostics.Stopwatch]::StartNew()
$lastTime = 0.0
$totals = [System.Collections.Generic.List[object]]::new()
$sampleCount = 1 + [math]::Ceiling($Seconds / $IntervalSeconds)
for ($sampleIndex = 1; $sampleIndex -le $sampleCount; $sampleIndex++) {
    $at = $clock.Elapsed.TotalSeconds
    $parents = [OpenLinkTest.ProcessTree]::Parents()
    $tree = @{}
    foreach ($id in ($roots + @($previous.Keys) | Sort-Object -Unique)) {
        if (!$parents.ContainsKey($id)) { continue }
        $process = Get-Process -Id $id -ErrorAction SilentlyContinue
        if (!$process -or $process.HasExited) { continue }
        if ($sampleIndex -eq 1) { $rootStarts[$id] = $process.StartTime }
        if ($rootStarts[$id] -eq $process.StartTime -or
            ($previous.ContainsKey($id) -and $previous[$id].StartTime -eq $process.StartTime)) {
            $tree[$id] = $process
        }
    }
    if (!$tree.ContainsKey($ProcessId)) { throw "OpenLink PID $ProcessId disappeared or was reused." }
    do {
        $oldCount = $tree.Count
        foreach ($id in $parents.Keys) {
            $parent = $parents[$id]
            if ($tree.ContainsKey($id) -or !$tree.ContainsKey($parent)) { continue }
            $process = Get-Process -Id $id -ErrorAction SilentlyContinue
            if ($process -and !$process.HasExited -and $process.StartTime -ge $tree[$parent].StartTime) {
                $tree[$id] = $process
            }
        }
    } while ($tree.Count -gt $oldCount)

    $private = @{}
    if ($hasProcessV2) {
        $counters = @($tree.Values | ForEach-Object { "\Process V2($($_.ProcessName):$($_.Id))\Working Set - Private" })
        $privateSamples = (Get-Counter -Counter $counters -ErrorAction SilentlyContinue).CounterSamples
        foreach ($counter in $privateSamples) {
            if ($counter.Status -le 1 -and $counter.Path -match ':(\d+)\)\\working set - private$') {
                $private[[int]$Matches[1]] = $counter.RawValue
            }
        }
    } else {
        Get-CimInstance Win32_PerfRawData_PerfProc_Process -ErrorAction SilentlyContinue | ForEach-Object {
            if ($tree.ContainsKey([int]$_.IDProcess)) { $private[[int]$_.IDProcess] = $_.WorkingSetPrivate }
        }
    }

    $current = @{}
    $rows = @(foreach ($id in ($tree.Keys | Sort-Object)) {
        $process = $tree[$id]
        if ($process.HasExited) { continue }
        $cpuTime = $process.TotalProcessorTime.TotalSeconds
        $start = $process.StartTime
        $current[$id] = @{ StartTime = $start; CpuTime = $cpuTime }
        $cpu = $null
        if ($previous.ContainsKey($id) -and $previous[$id].StartTime -eq $start) {
            $cpu = ($cpuTime - $previous[$id].CpuTime) / ($at - $lastTime) * 100
        }
        $privateMiB = if ($private.ContainsKey($id)) { $private[$id] / 1MB }
        $sharedMiB = if ($null -ne $privateMiB) {
            [math]::Max(0, $process.WorkingSet64 / 1MB - $privateMiB)
        }
        [pscustomobject]@{
            Sample = $sampleIndex
            ElapsedSeconds = [math]::Round($at, 3)
            Id = $id
            ParentId = $parents[$id]
            Process = $process.ProcessName
            PrivateWorkingSetMiB = $privateMiB
            PrivateCommitMiB = $process.PrivateMemorySize64 / 1MB
            WorkingSetMiB = $process.WorkingSet64 / 1MB
            ShareableWorkingSetMiB = $sharedMiB
            Threads = $process.Threads.Count
            Handles = $process.HandleCount
            CpuOneCorePercent = $cpu
        }
    })
    $rows | Export-Csv -LiteralPath "$Out/processes.csv" -Append -NoTypeInformation
    $total = [ordered]@{ Sample = $sampleIndex; ElapsedSeconds = [math]::Round($at, 3); Processes = $rows.Count }
    foreach ($name in @('PrivateCommitMiB', 'Threads', 'Handles')) {
        $total[$name] = ($rows | Measure-Object -Property $name -Sum).Sum
    }
    $total.PrivateWorkingSetMiB = if (@($rows | Where-Object { $null -eq $_.PrivateWorkingSetMiB }).Count -eq 0) {
        ($rows | Measure-Object PrivateWorkingSetMiB -Sum).Sum
    }
    $total.CpuOneCorePercent = if ($previous.Count -eq $tree.Count -and $tree.Count -eq $current.Count -and
        @($rows | Where-Object { $null -eq $_.CpuOneCorePercent }).Count -eq 0) {
        ($rows | Measure-Object CpuOneCorePercent -Sum).Sum
    }
    $totals.Add([pscustomobject]$total)
    $lastTime = $at
    $previous = $current
    $remainingMs = ($sampleIndex * $IntervalSeconds - $clock.Elapsed.TotalSeconds) * 1000
    if ($sampleIndex -lt $sampleCount -and $remainingMs -gt 0) {
        Start-Sleep -Milliseconds ([int]$remainingMs)
    }
}
$totals | Export-Csv -LiteralPath "$Out/totals.csv" -NoTypeInformation
$stats = @(Get-Statistics $totals @('Processes', 'PrivateWorkingSetMiB', 'PrivateCommitMiB',
    'Threads', 'Handles', 'CpuOneCorePercent'))
$stats | Export-Csv -LiteralPath "$Out/statistics.csv" -NoTypeInformation
$stats | Format-Table -AutoSize
