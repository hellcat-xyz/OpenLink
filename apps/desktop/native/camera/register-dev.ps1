#Requires -RunAsAdministrator
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Install','Remove')][string]$Action)
$ErrorActionPreference = 'Stop'
if (![Environment]::Is64BitProcess) { throw 'Use 64-bit PowerShell.' }
$clsid = '{8394423E-5384-4E7A-AAD8-1E0DD17A68D9}'
$classes = "HKLM:\SOFTWARE\Classes\CLSID\$clsid"
$dir = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'OpenLink Camera Development'
$dll = Join-Path $dir 'OpenLinkCamera.dll'
$key = Join-Path $classes 'InprocServer32'
$src = Join-Path $PSScriptRoot '../../../../target/camera/OpenLinkCamera.dll'

# A service loads this DLL. Never point the COM registration into a checkout or user profile.
foreach ($path in $dir,$dll) {
    if ((Test-Path -LiteralPath $path) -and ((Get-Item -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing a redirected installation path."
    }
}
if (Test-Path -LiteralPath $classes) {
    if (!(Test-Path -LiteralPath $key) -or (Get-Item -LiteralPath $key).GetValue('') -ne $dll) {
        throw 'The class ID already belongs to another registration.'
    }
}
if ($Action -eq 'Remove') {
    if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key }
    if (Test-Path -LiteralPath $classes) { Remove-Item -LiteralPath $classes }
    if (Test-Path -LiteralPath $dll) { Remove-Item -LiteralPath $dll }
    if ((Test-Path -LiteralPath $dir) -and !(Get-ChildItem -LiteralPath $dir -Force)) {
        Remove-Item -LiteralPath $dir
    }
    return
}
if (Test-Path -LiteralPath $classes) {
    if ((Get-FileHash -LiteralPath $src).Hash -eq (Get-FileHash -LiteralPath $dll).Hash) { return }
    throw 'Stop the development camera and remove the previous registration before updating.'
}
if (Test-Path -LiteralPath $dir) { throw 'The installation directory already exists. Inspect it before installing.' }
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    Copy-Item -LiteralPath $src -Destination $dll
    New-Item -Path $classes | Out-Null
    New-Item -Path $key | Out-Null
    Set-Item -LiteralPath $key -Value $dll
    New-ItemProperty -LiteralPath $key -Name ThreadingModel -Value Both -PropertyType String | Out-Null
} catch {
    if (Test-Path -LiteralPath $key) { Remove-Item -LiteralPath $key }
    if (Test-Path -LiteralPath $classes) { Remove-Item -LiteralPath $classes }
    if (Test-Path -LiteralPath $dll) { Remove-Item -LiteralPath $dll }
    Remove-Item -LiteralPath $dir
    throw
}
