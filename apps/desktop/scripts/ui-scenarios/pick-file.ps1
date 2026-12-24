# Test utility: fills the open "Send files" picker of OpenLink with one path and presses Open,
# through UI Automation (keystrokes from a background process are blocked by Windows).
param([Parameter(Mandatory)][string]$Path, [string]$Title = 'Send files', [int]$TimeoutSeconds = 20)
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$byName = New-Object System.Windows.Automation.AndCondition((New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $Title)), (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, '#32770')))
$dialog = $null
for ($i = 0; $i -lt $TimeoutSeconds * 5 -and -not $dialog; $i++) {
    $dialog = $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $byName)
    if (-not $dialog) { Start-Sleep -Milliseconds 200 }
}
if (-not $dialog) { throw "picker '$Title' not found" }
function Find($scope, $automationId, $class) {
    $cond = New-Object System.Windows.Automation.AndCondition(
        (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::AutomationIdProperty, $automationId)),
        (New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ClassNameProperty, $class)))
    $dialog.FindFirst($scope, $cond)
}
# The file-name box (id 1148, class Edit) and the Open button (id 1, class Button) of the
# common item dialog.
$edit = Find ([System.Windows.Automation.TreeScope]::Descendants) '1148' 'Edit'
if (-not $edit) { throw 'file name field not found' }
$open = Find ([System.Windows.Automation.TreeScope]::Descendants) '1' 'Button'
if (-not $open) { throw 'Open button not found' }
# The managed UIA client sees these as plain panes; Win32 messages on their handles work.
Add-Type -Namespace OpenLinkTest -Name Win -MemberDefinition @"
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, string lParam);
[DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
"@
[void][OpenLinkTest.Win]::SendMessage([IntPtr]$edit.Current.NativeWindowHandle, 0x000C, [IntPtr]::Zero, $Path)   # WM_SETTEXT
[void][OpenLinkTest.Win]::SendMessage([IntPtr]$open.Current.NativeWindowHandle, 0x00F5, [IntPtr]::Zero, [IntPtr]::Zero)  # BM_CLICK
'picked'