# Saves a screenshot of the connected Android device or emulator to target/ui/android/<name>.png.
# PowerShell 5 corrupts binary pipe output, so the image is written on the device and pulled.
param([Parameter(Mandatory)] [string] $Name, [string] $Serial)

$ErrorActionPreference = 'Stop'
$adb = Join-Path $env:LOCALAPPDATA 'Android\Sdk\platform-tools\adb.exe'
$deviceArgs = if ($Serial) { @('-s', $Serial) } else { @() }
$outDir = Join-Path $PSScriptRoot '..\target\ui\android'
New-Item -ItemType Directory -Force $outDir | Out-Null
& $adb @deviceArgs shell screencap -p /sdcard/openlink-shot.png
& $adb @deviceArgs pull /sdcard/openlink-shot.png (Join-Path $outDir "$Name.png") | Out-Null
& $adb @deviceArgs shell rm /sdcard/openlink-shot.png
Join-Path $outDir "$Name.png"
