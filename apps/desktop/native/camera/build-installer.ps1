# Build the optional machine-wide camera installer; does not install anything.
[CmdletBinding()]
param([string]$MakeNsis)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
$out = Join-Path $root 'target/camera'
if (!$MakeNsis) {
    $cmd = Get-Command makensis.exe -ErrorAction SilentlyContinue
    if ($cmd) { $MakeNsis = $cmd.Source }
    else {
        $candidate = Get-ChildItem (Join-Path $env:LOCALAPPDATA 'tauri') -Recurse -Filter makensis.exe -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($candidate) { $MakeNsis = $candidate.FullName }
    }
}
if (!$MakeNsis) { throw 'Set -MakeNsis to the NSIS compiler path.' }
$version = (Get-Content (Join-Path $root 'apps/desktop/src-tauri/tauri.conf.json') -Raw | ConvertFrom-Json).version
foreach ($name in 'OpenLinkCamera.dll','OpenLinkCameraHost.exe') {
    if (!(Test-Path (Join-Path $out $name))) { throw 'Build the native camera component first.' }
}
& $MakeNsis "/DVERSION=$version" "/DCAMERA_DIR=$out" "/DOUTPUT=$out\OpenLinkCamera-x64-setup.exe" "/DMICROSOFT_LICENSE=$PSScriptRoot\LICENSE.microsoft" "/DWIL_LICENSE=$root\target\wil\LICENSE" "/DOPENLINK_LICENSE=$root\LICENSE" "$PSScriptRoot\installer.nsi"
if ($LASTEXITCODE -ne 0) { throw 'Camera installer compilation failed.' }
Get-Item (Join-Path $out 'OpenLinkCamera-x64-setup.exe')
