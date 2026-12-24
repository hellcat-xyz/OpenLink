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
    [int]$Cycles = 50,
    [string]$Out = "target\window-cycles.csv",
    [int]$TimeoutSeconds = 20
)

$ErrorActionPreference = 'Stop'
Add-Type -Namespace OpenLinkTest -Name Win -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PostMessage(System.IntPtr hWnd, uint msg, System.IntPtr w, System.IntPtr l);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(System.IntPtr hWnd);
public delegate bool EnumProc(System.IntPtr h, System.IntPtr l);
[DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, System.IntPtr l);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(System.IntPtr h, out uint pid);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(System.IntPtr h, System.Text.StringBuilder s, int n);
// The main window: a top-level window of `pid` titled "OpenLink" (Tao's helper windows have no title).
public static System.IntPtr FindMain(uint pid) {
    System.IntPtr found = System.IntPtr.Zero;
    EnumWindows((h, l) => {
        uint owner; GetWindowThreadProcessId(h, out owner);
        if (owner != pid) return true;
        var sb = new System.Text.StringBuilder(64); GetWindowText(h, sb, 64);
        if (sb.ToString() == "OpenLink") { found = h; return false; }
        return true;
    }, System.IntPtr.Zero);
    return found;
}
'@

$proc = @(Get-Process openlink -ErrorAction Stop)
if ($proc.Count -ne 1) { throw "Expected one openlink.exe, found $($proc.Count)." }
$id = $proc[0].Id
$exe = $proc[0].Path

function Children {
    @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $id" | Where-Object Name -eq 'msedgewebview2.exe').Count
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
        WebView2    = Children
        Established = @(Get-NetTCPConnection -OwningProcess $id -State Established -ErrorAction SilentlyContinue).Count
        OpenMs      = $openMs
        CloseMs     = $closeMs
    }
}

$rows = New-Object System.Collections.Generic.List[object]
for ($i = 1; $i -le $Cycles; $i++) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    if ((MainWindow) -eq [IntPtr]::Zero) {
        Start-Process -FilePath $exe | Out-Null
        if (-not (WaitFor { $h = MainWindow; $h -ne [IntPtr]::Zero -and [OpenLinkTest.Win]::IsWindowVisible($h) })) { throw "cycle ${i}: window did not open" }
    }
    $openMs = $sw.ElapsedMilliseconds
    Start-Sleep -Milliseconds 500
    $sw.Restart()
    [void][OpenLinkTest.Win]::PostMessage((MainWindow), 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    if (-not (WaitFor { (Children) -eq 0 -and (MainWindow) -eq [IntPtr]::Zero })) { throw "cycle ${i}: window or WebView2 did not close" }
    $closeMs = $sw.ElapsedMilliseconds
    Start-Sleep -Milliseconds 1000
    $rows.Add((Sample $i $openMs $closeMs))
    Write-Host ("{0,3}: handles {1}, threads {2}, commit {3} MB, webview2 {4}, tcp {5}" -f $i, $rows[-1].Handles, $rows[-1].Threads, $rows[-1].CommitMB, $rows[-1].WebView2, $rows[-1].Established)
}
New-Item -ItemType Directory -Force -Path (Split-Path $Out) | Out-Null
$rows | Export-Csv -NoTypeInformation -Path $Out
