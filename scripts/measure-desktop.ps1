<#
.SYNOPSIS
  Reports the memory and CPU footprint of one running OpenLink desktop process and only the
  WebView2 processes it started (found through the parent-process chain).

.DESCRIPTION
  Working set (WS) includes shared pages and is summed only for comparison with older numbers.
  Private bytes (commit) and private working set are per process and are the figures to compare.
  CPU is measured over -Seconds of idle time. Read-only: nothing is started or stopped.

.EXAMPLE
  .\scripts\measure-desktop.ps1 -Seconds 30
  .\scripts\measure-desktop.ps1 -ProcessId 1234 -Seconds 10
#>
param(
    [int]$ProcessId = 0,
    [int]$Seconds = 10
)

$ErrorActionPreference = 'Stop'

if ($ProcessId -eq 0) {
    $candidates = @(Get-Process openlink -ErrorAction SilentlyContinue)
    if ($candidates.Count -ne 1) {
        Write-Error "Expected one openlink.exe, found $($candidates.Count). Pass -ProcessId."
    }
    $ProcessId = $candidates[0].Id
}

function Get-Tree([int]$root) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
    $ids = New-Object System.Collections.Generic.List[int]
    $ids.Add($root)
    $changed = $true
    while ($changed) {
        $changed = $false
        foreach ($p in $all) {
            if ($ids.Contains([int]$p.ParentProcessId) -and -not $ids.Contains([int]$p.ProcessId)) {
                $ids.Add([int]$p.ProcessId)
                $changed = $true
            }
        }
    }
    return $ids
}

function Snapshot([System.Collections.Generic.List[int]]$ids) {
    $perf = @{}
    Get-CimInstance Win32_PerfRawData_PerfProc_Process |
        Where-Object { $ids.Contains([int]$_.IDProcess) } |
        ForEach-Object { $perf[[int]$_.IDProcess] = [double]$_.WorkingSetPrivate }
    foreach ($id in $ids) {
        $p = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($null -eq $p) { continue }
        [pscustomobject]@{
            Id        = $id
            Name      = $p.ProcessName
            WSMB      = [math]::Round($p.WorkingSet64 / 1MB, 1)
            PrivWSMB  = [math]::Round(($perf[$id]) / 1MB, 1)
            CommitMB  = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
            Threads   = $p.Threads.Count
            Handles   = $p.HandleCount
            CpuMs     = [math]::Round($p.TotalProcessorTime.TotalMilliseconds, 0)
        }
    }
}

$ids = Get-Tree $ProcessId
$before = @(Snapshot $ids)
Start-Sleep -Seconds $Seconds
$after = @(Snapshot $ids)

$rows = foreach ($a in $after) {
    $b = $before | Where-Object Id -eq $a.Id
    $a | Add-Member -NotePropertyName CpuDeltaMs -NotePropertyValue ($(if ($b) { $a.CpuMs - $b.CpuMs } else { $null })) -PassThru
}
$rows | Format-Table Id, Name, WSMB, PrivWSMB, CommitMB, Threads, Handles, CpuDeltaMs -AutoSize | Out-String -Width 200

$main = $rows | Where-Object Id -eq $ProcessId
$web = @($rows | Where-Object Id -ne $ProcessId)
"openlink.exe   WS {0} MB  private WS {1} MB  commit {2} MB  threads {3}  CPU {4} ms/{5}s" -f `
    $main.WSMB, $main.PrivWSMB, $main.CommitMB, $main.Threads, $main.CpuDeltaMs, $Seconds
"WebView2 x{0}    WS {1} MB  private WS {2} MB  commit {3} MB  CPU {4} ms/{5}s" -f $web.Count, `
    [math]::Round(($web | Measure-Object WSMB -Sum).Sum, 1), `
    [math]::Round(($web | Measure-Object PrivWSMB -Sum).Sum, 1), `
    [math]::Round(($web | Measure-Object CommitMB -Sum).Sum, 1), `
    ($web | Measure-Object CpuDeltaMs -Sum).Sum, $Seconds
"Total private WS {0} MB  commit {1} MB  processes {2}" -f `
    [math]::Round(($rows | Measure-Object PrivWSMB -Sum).Sum, 1), `
    [math]::Round(($rows | Measure-Object CommitMB -Sum).Sum, 1), $rows.Count
