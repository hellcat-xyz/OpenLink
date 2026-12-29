[CmdletBinding()]
param([string]$WilInclude)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
if (!$WilInclude) { $WilInclude = Join-Path $root 'target/wil/include' }
if (!(Test-Path (Join-Path $WilInclude 'wil/cppwinrt.h'))) { throw 'Set -WilInclude to the WIL include directory (see README.md).' }
$vswhere = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles(x86)')) 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$dev = Join-Path $vs 'Common7/Tools/Launch-VsDevShell.ps1'
& $dev -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
$out = Join-Path $root 'target/camera'
New-Item -ItemType Directory -Force $out | Out-Null
Push-Location $out
try {
    $sources = 'dllmain.cpp','winrtCommon.cpp','SimpleMediaSource.cpp','SimpleMediaStream.cpp','VirtualCameraMediaSourceActivate.cpp' | ForEach-Object { Join-Path $PSScriptRoot $_ }
    & cl.exe /nologo /O2 /MT /EHsc /MP2 /std:c++20 /DUNICODE /D_UNICODE /LD "/I$WilInclude" $sources /link "/DEF:$PSScriptRoot/VirtualCameraMediaSource.def" /OUT:OpenLinkCamera.dll ole32.lib
    if ($LASTEXITCODE) { throw 'Media source build failed' }
    & cl.exe /nologo /O2 /MT /EHsc /std:c++20 /DUNICODE /D_UNICODE /DNOMINMAX "/I$WilInclude" "$PSScriptRoot/host.cpp" /link /OUT:OpenLinkCameraHost.exe mfplat.lib mf.lib mfuuid.lib wmcodecdspuuid.lib mfsensorgroup.lib advapi32.lib ole32.lib
    if ($LASTEXITCODE) { throw 'Camera host build failed' }
    & cl.exe /nologo /O2 /MT /EHsc /std:c++20 /DUNICODE /D_UNICODE "/I$WilInclude" "$PSScriptRoot/check.cpp" /link /OUT:CameraCheck.exe mfplat.lib mf.lib mfuuid.lib mfreadwrite.lib ole32.lib
    if ($LASTEXITCODE) { throw 'Camera check build failed' }
    & .\CameraCheck.exe (Resolve-Path OpenLinkCamera.dll).Path
    if ($LASTEXITCODE) { throw 'Media source check failed' }
} finally { Pop-Location }
