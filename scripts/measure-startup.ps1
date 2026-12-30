<#
.SYNOPSIS
  Starts a production OpenLink build and times the appearance of its visible main window.

.DESCRIPTION
  Run with OpenLink stopped. Record cold and warm runs separately. This tests window
  visibility, which includes the normal frontend ready handshake or its native fallback.
  Leaves the started instance running for further profiling. A timeout is an error.
#>
param(
    [Parameter(Mandatory)][string]$Exe,
    [ValidateRange(1, 120)][int]$TimeoutSeconds = 15,
    [string]$Scenario = 'warm',
    [string]$Out
)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/desktop-window.ps1"
if (Get-Process openlink -ErrorAction SilentlyContinue) { throw 'Quit the running OpenLink instance first.' }
$path = (Resolve-Path -LiteralPath $Exe).Path
$watch = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $path -PassThru
while ($watch.Elapsed.TotalSeconds -lt $TimeoutSeconds) {
    if ($p.HasExited) { throw "OpenLink exited with code $($p.ExitCode) before displaying its window." }
    if ([OpenLinkTest.Win]::IsWindowVisible([OpenLinkTest.Win]::FindMain([uint32]$p.Id))) {
        $row = [pscustomobject]@{ Scenario = $Scenario; CapturedUtc = [datetime]::UtcNow.ToString('o')
            ProcessId = $p.Id; VisibleMs = $watch.ElapsedMilliseconds }
        if ($Out) { $row | Export-Csv -LiteralPath $Out -Append -NoTypeInformation }
        return $row
    }
    Start-Sleep -Milliseconds 10
}
throw "OpenLink PID $($p.Id) did not display its main window within $TimeoutSeconds seconds."
