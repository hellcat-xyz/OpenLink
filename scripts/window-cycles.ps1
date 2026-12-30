<#
.SYNOPSIS
  Closes the OpenLink window to the tray and reopens it N times, recording handles, threads,
  private memory, WebView2 child processes and established TCP connections of openlink.exe.

.DESCRIPTION
  Close: WM_CLOSE to the visible main window (same path as the title-bar close button).
  Reopen: a second launch of the same executable, which hands over to the running instance.
  Requires one running openlink.exe with "Release the window in the tray" on. Changes nothing
  else. Output: one CSV row per cycle in -Out.

.EXAMPLE
  .\scripts\window-cycles.ps1 -Cycles 50 -Out target\window-cycles.csv
#>
param(
    [ValidateRange(1, 10000)][int]$Cycles = 30,
    [string]$Out = "target\window-cycles.csv",
    [int]$TimeoutSeconds = 20
)

$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/desktop-window.ps1"
. "$PSScriptRoot/process-tree.ps1"

$proc = @(Get-Process openlink -ErrorAction Stop)
if ($proc.Count -ne 1) { throw "Expected one openlink.exe, found $($proc.Count)." }
$id = $proc[0].Id
$exe = $proc[0].Path

function Children {
    $parents = [OpenLinkTest.ProcessTree]::Parents()
    foreach ($process in (Get-Process msedgewebview2 -ErrorAction SilentlyContinue)) {
        $parent = $process.Id
        $visited = [System.Collections.Generic.HashSet[int]]::new()
        while ($visited.Add($parent) -and $parents.ContainsKey($parent) -and $parents[$parent] -gt 0) {
            $parent = $parents[$parent]
            if ($parent -eq $id) { $process; break }
        }
    }
}
function MainWindow {
    [OpenLinkTest.Win]::FindMain([uint32]$id)
}
function WaitFor([scriptblock]$cond) {
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        if (& $cond) { return $true }
        Start-Sleep -Milliseconds 100
    }
    return $false
}
function Sample([int]$cycle, [double]$openMs, [double]$closeMs) {
    $p = Get-Process -Id $id
    [pscustomobject]@{
        Cycle       = $cycle
        Handles     = $p.HandleCount
        Threads     = $p.Threads.Count
        CommitMB    = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
        WebView2    = @(Children).Count
        Established = @(Get-NetTCPConnection -OwningProcess $id -State Established -ErrorAction SilentlyContinue).Count
        OpenMs      = $openMs
        CloseMs     = $closeMs
    }
}

function Close-MainWindow {
    $handle = MainWindow
    # Include renderers and utility processes even if their parent exits first.
    $webviews = @(Children)
    if ($handle -ne [IntPtr]::Zero -and
        -not [OpenLinkTest.Win]::PostMessage($handle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)) {
        throw 'Could not close the window.'
    }
    if (-not (WaitFor {
        (MainWindow) -eq [IntPtr]::Zero -and
            @($webviews | Where-Object { -not $_.HasExited }).Count -eq 0 -and
            @(Children).Count -eq 0
    })) {
        throw 'The window or WebView2 did not close. Check that release in the tray is enabled.'
    }
}

Close-MainWindow
$rows = New-Object System.Collections.Generic.List[object]
for ($i = 1; $i -le $Cycles; $i++) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Start-Process -FilePath $exe | Out-Null
    if (-not (WaitFor { [OpenLinkTest.Win]::IsWindowVisible((MainWindow)) })) {
        throw "Cycle ${i}: window did not open."
    }
    $openMs = $sw.ElapsedMilliseconds
    Start-Sleep -Milliseconds 500
    $sw.Restart()
    Close-MainWindow
    $closeMs = $sw.ElapsedMilliseconds
    Start-Sleep -Milliseconds 1000
    $rows.Add((Sample $i $openMs $closeMs))
    Write-Host ("{0,3}: handles {1}, threads {2}, commit {3} MB, webview2 {4}, tcp {5}" -f $i, $rows[-1].Handles, $rows[-1].Threads, $rows[-1].CommitMB, $rows[-1].WebView2, $rows[-1].Established)
}
New-Item -ItemType Directory -Force -Path (Split-Path ([IO.Path]::GetFullPath($Out))) | Out-Null
$rows | Export-Csv -NoTypeInformation -Path $Out
