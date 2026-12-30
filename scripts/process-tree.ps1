# One Toolhelp snapshot provides parent IDs without WMI and lets us limit PDH queries to
# the application. The Windows process sample uses only documented read-only APIs.
if (-not ('OpenLinkTest.ProcessTree' -as [type])) {
    Add-Type -Namespace OpenLinkTest -Name ProcessTree -MemberDefinition @"
[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
struct Entry {
    public uint size, usage, pid;
    public System.UIntPtr heap;
    public uint module, threads, parent;
    public int priority;
    public uint flags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string exe;
}
[DllImport("kernel32.dll", SetLastError = true)]
static extern System.IntPtr CreateToolhelp32Snapshot(uint flags, uint pid);
[DllImport("kernel32.dll", EntryPoint = "Process32FirstW", SetLastError = true)]
static extern bool Process32First(System.IntPtr handle, ref Entry entry);
[DllImport("kernel32.dll", EntryPoint = "Process32NextW", SetLastError = true)]
static extern bool Process32Next(System.IntPtr handle, ref Entry entry);
[DllImport("kernel32.dll")]
static extern bool CloseHandle(System.IntPtr handle);
public static System.Collections.Generic.Dictionary<int, int> Parents() {
    var snapshot = CreateToolhelp32Snapshot(2, 0);
    if (snapshot == new System.IntPtr(-1)) throw new System.ComponentModel.Win32Exception();
    try {
        var parents = new System.Collections.Generic.Dictionary<int, int>();
        var entry = new Entry { size = (uint)Marshal.SizeOf(typeof(Entry)) };
        if (!Process32First(snapshot, ref entry)) throw new System.ComponentModel.Win32Exception();
        do {
            parents[(int)entry.pid] = (int)entry.parent;
        } while (Process32Next(snapshot, ref entry));
        if (Marshal.GetLastWin32Error() != 18) throw new System.ComponentModel.Win32Exception();
        return parents;
    } finally { CloseHandle(snapshot); }
}
"@
}
