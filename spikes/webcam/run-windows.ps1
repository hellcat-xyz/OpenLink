# Run from any directory. Uses the installed VS C++ tools and Windows SDK.
[CmdletBinding()]
param(
    [string]$SyntheticVideo
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$vswhere = Join-Path ([Environment]::GetEnvironmentVariable('ProgramFiles(x86)')) 'Microsoft Visual Studio/Installer/vswhere.exe'
if (!(Test-Path $vswhere)) { throw 'Visual Studio Installer (vswhere) not found' }
$vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vs) { throw 'Visual Studio C++ x64 tools not found' }
$vcvars = Join-Path $vs 'VC/Auxiliary/Build/vcvars64.bat'
$fixture = if ($SyntheticVideo) { (Resolve-Path $SyntheticVideo).Path } else { $null }
if ($fixture -and $fixture -match '["&|<>^%!]') { throw 'Unsupported fixture path characters' }
Push-Location $root
try {
    New-Item -ItemType Directory -Force target/webcam-spike | Out-Null
    $command = 'call "' + $vcvars + '" >nul && cl /nologo /EHsc /W4 /WX /std:c++17 /Fo:target\webcam-spike\windows-probe.obj /Fe:target\webcam-spike\windows-probe.exe spikes\webcam\windows-probe.cpp /link mfplat.lib mfreadwrite.lib mfuuid.lib ole32.lib'
    & cmd.exe /d /c $command
    if ($LASTEXITCODE -ne 0) { throw 'Windows probe compilation failed' }
    if ($fixture) { & .\target\webcam-spike\windows-probe.exe $fixture }
    else { & .\target\webcam-spike\windows-probe.exe }
    if ($LASTEXITCODE -ne 0) { throw 'Windows probe failed' }
} finally {
    Pop-Location
}
