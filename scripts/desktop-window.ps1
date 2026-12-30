if (-not ('OpenLinkTest.Win' -as [type])) {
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
}
