<#
.SYNOPSIS
  Starts an OpenLink build and reports the time until its main window is visible.

.DESCRIPTION
  Polls every 10 ms for the visible window titled "OpenLink". From M5 the window is shown only after the
  web content has rendered, so the figure includes the first paint; older builds showed an empty
  window first. Run twice in a row for a warm start. The started instance keeps running.

.EXAMPLE
  .\scripts\measure-startup.ps1 -Exe .\target\release\openlink.exe
#>
param([Parameter(Mandatory)][string]$Exe)

$ErrorActionPreference = 'Stop'
$watch = [System.Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Exe -PassThru
while ($watch.ElapsedMilliseconds -lt 15000) {
    $p.Refresh()
    if ($p.HasExited) { Write-Error "Process exited with $($p.ExitCode) (another instance running?)" }
    # The single-instance plugin owns a hidden helper window; wait for the titled main window.
    if ($p.MainWindowTitle -eq 'OpenLink') { break }
    Start-Sleep -Milliseconds 10
}
"pid {0}  window visible after {1} ms" -f $p.Id, $watch.ElapsedMilliseconds
