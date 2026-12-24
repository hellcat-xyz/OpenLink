<#
.SYNOPSIS
  Captures the Android Notifications, Clipboard and share screens of the installed debug app in
  dark and light mode, and sends synthetic text through the real share target (Share › OpenLink).
  Uses adb taps found with uiautomator; no test hooks in the app.
.PARAMETER Serial
  adb device serial (default: emulator-5554).
#>
param([string]$Serial = 'emulator-5554')

$ErrorActionPreference = 'Continue'
$adb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
$out = Join-Path (Split-Path $PSScriptRoot -Parent) 'target\ui\android'
New-Item -ItemType Directory -Force -Path $out | Out-Null
$pkg = 'io.github.hellcatxyz.openlink'

function Adb { & $adb -s $Serial @args }

function Shot([string]$name) {
    Start-Sleep -Milliseconds 900
    Adb shell screencap -p /sdcard/openlink-shot.png | Out-Null
    Adb pull /sdcard/openlink-shot.png (Join-Path $out "$name.png") | Out-Null
    Adb shell rm /sdcard/openlink-shot.png | Out-Null
    Write-Output "shot $name"
}

# Taps the centre of the first element whose text or content description matches.
function Tap([string]$label) {
    Adb shell uiautomator dump /sdcard/openlink-ui.xml | Out-Null
    $xml = [xml](Adb shell cat /sdcard/openlink-ui.xml)
    $node = $xml.SelectNodes('//node') | Where-Object { $_.text -eq $label -or $_.'content-desc' -eq $label } | Select-Object -First 1
    if (-not $node) { Write-Output "not found: $label"; return $false }
    $b = [regex]::Matches($node.bounds, '\d+') | ForEach-Object { [int]$_.Value }
    Adb shell input tap ([int](($b[0] + $b[2]) / 2)) ([int](($b[1] + $b[3]) / 2)) | Out-Null
    Start-Sleep -Milliseconds 700
    return $true
}

function OpenHome {
    Adb shell cmd statusbar collapse | Out-Null
    Adb shell input keyevent KEYCODE_HOME | Out-Null
    Adb shell am start -W -n "$pkg/.MainActivity" -f 0x10008000 | Out-Null
    Start-Sleep -Seconds 3
}

# Chooses the in-app theme (System, Light or Dark) in OpenLink › Settings.
function SetAppTheme([string]$label) {
    OpenHome
    if (Tap 'Settings') {
        Tap $label | Out-Null
        Adb shell input keyevent KEYCODE_BACK | Out-Null
    }
}

function Screens([string]$mode) {
    Adb shell cmd uimode night $(if ($mode -eq 'dark') { 'yes' } else { 'no' }) | Out-Null
    Start-Sleep -Seconds 2
    OpenHome
    $top = Adb shell dumpsys activity activities | Select-String 'topResumedActivity' | Select-Object -First 1
    if ("$top" -notmatch [regex]::Escape($pkg)) { Write-Output "OpenLink is not in front: $top"; return }
    Shot "android-home-$mode"
    if (Tap 'Notifications') {
        Shot "android-notifications-$mode"
        Adb shell input swipe 540 1800 540 600 300 | Out-Null
        Shot "android-notifications-apps-$mode"
        Adb shell input keyevent KEYCODE_BACK | Out-Null
    }
    if (Tap 'Clipboard') {
        Shot "android-clipboard-$mode"
        Adb shell input keyevent KEYCODE_BACK | Out-Null
    }
}

# The screens follow the system setting only when the in-app theme is System. Remember the
# owner's choices (debug build only: run-as) and put them back at the end.
$nightBefore = "$(Adb shell cmd uimode night)" -replace '^Night mode:\s*', ''
$themeBefore = "$(Adb shell "run-as $pkg sh -c 'cat shared_prefs/preferences.xml'")"
$themeLabel = if ($themeBefore -match 'name="theme">DARK<') { 'Dark' } elseif ($themeBefore -match 'name="theme">LIGHT<') { 'Light' } else { 'System' }
if ($themeLabel -ne 'System') { SetAppTheme 'System' }

Screens 'dark'
Screens 'light'

# The share sheet target, opened as another app would open it.
Adb shell cmd uimode night yes | Out-Null
# Let the configuration change settle so it does not recreate the share screen mid-test.
Adb shell input keyevent KEYCODE_HOME | Out-Null
Start-Sleep -Seconds 3
# ASCII only: Windows PowerShell 5.1 passes native arguments in the OEM code page.
$text = "Shared from another app via the share sheet"
Adb shell am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT "'$text'" -n "$pkg/.clipboard.ShareActivity" | Out-Null
Start-Sleep -Seconds 3
Shot 'android-share-dark'
$sent = $false
Adb shell uiautomator dump /sdcard/openlink-ui.xml | Out-Null
$xml = [xml](Adb shell cat /sdcard/openlink-ui.xml)
$button = $xml.SelectNodes('//node') | Where-Object { $_.text -like 'Send to *' -and $_.text -ne 'Send to PC' } | Select-Object -First 1
if ($button) {
    $b = [regex]::Matches($button.bounds, '\d+') | ForEach-Object { [int]$_.Value }
    Adb shell input tap ([int](($b[0] + $b[2]) / 2)) ([int](($b[1] + $b[3]) / 2)) | Out-Null
    $sent = $true
    Start-Sleep -Seconds 3
    Shot 'android-share-sent-dark'
}
Write-Output "share tapped: $sent"
Adb shell input keyevent KEYCODE_BACK | Out-Null
if ($themeLabel -ne 'System') { SetAppTheme $themeLabel }
Adb shell cmd uimode night $(if ($nightBefore -eq 'yes') { 'yes' } else { 'no' }) | Out-Null
Write-Output "restored: app theme $themeLabel, night mode $nightBefore"
