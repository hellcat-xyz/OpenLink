Unicode true
!include "LogicLib.nsh"
!include "x64.nsh"
!define CLSID "{8394423E-5384-4E7A-AAD8-1E0DD17A68D9}"
!define CLASS "SOFTWARE\Classes\CLSID\${CLSID}"
!define UNINSTALL "SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\OpenLinkCamera"
Name "OpenLink Camera"
OutFile "${OUTPUT}"
InstallDir "$PROGRAMFILES64\OpenLink Camera"
RequestExecutionLevel admin
ShowInstDetails show
ShowUninstDetails show
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Function .onInit
    SetRegView 64
    SetShellVarContext all
    StrCpy $INSTDIR "$PROGRAMFILES64\OpenLink Camera"
    ${IfNot} ${RunningX64}
        MessageBox MB_ICONSTOP "OpenLink Camera requires x64 Windows 11." /SD IDOK
        SetErrorLevel 1
        Abort
    ${EndIf}
    ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion" "CurrentBuildNumber"
    IntCmp $0 22000 supported unsupported supported
    unsupported:
        MessageBox MB_ICONSTOP "This camera component requires Windows 11. Use the OpenLink in-app preview on Windows 10." /SD IDOK
        SetErrorLevel 1
        Abort
    supported:
    ; Never follow or overwrite an existing install directory (including junctions).
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR") i .r0'
    ${If} $0 != -1
        MessageBox MB_ICONSTOP "The camera component directory already exists. Uninstall the old component before installing." /SD IDOK
        SetErrorLevel 1
        Abort
    ${EndIf}
    ; Refuse ANY pre-existing class registration, including a development build.
    System::Call 'advapi32::RegOpenKeyExW(p 0x80000002, w "${CLASS}", i 0, i 0x20119, *p .r1) i .r0'
    ${If} $0 == 0
        System::Call 'advapi32::RegCloseKey(p r1)'
        MessageBox MB_ICONSTOP "An OpenLink camera class is already registered. Remove the previous component (or development registration) first." /SD IDOK
        SetErrorLevel 1
        Abort
    ${ElseIf} $0 != 2
        MessageBox MB_ICONSTOP "Cannot verify the previous camera registration." /SD IDOK
        SetErrorLevel 1
        Abort
    ${EndIf}
    ClearErrors
    ReadRegStr $0 HKLM "${UNINSTALL}" "UninstallString"
    ${IfNot} ${Errors}
        MessageBox MB_ICONSTOP "A previous camera installer entry exists. Uninstall it first." /SD IDOK
        SetErrorLevel 1
        Abort
    ${EndIf}
FunctionEnd

Section "Camera component"
    ClearErrors
    SetOutPath "$INSTDIR"
    File "${CAMERA_DIR}\OpenLinkCamera.dll"
    File "${CAMERA_DIR}\OpenLinkCameraHost.exe"
    File /oname=LICENSE.microsoft "${MICROSOFT_LICENSE}"
    File /oname=LICENSE.wil "${WIL_LICENSE}"
    File /oname=LICENSE.openlink "${OPENLINK_LICENSE}"
    IfErrors rollback
    WriteUninstaller "$INSTDIR\Uninstall.exe"
    IfErrors rollback
    WriteRegStr HKLM "${CLASS}\InprocServer32" "" "$INSTDIR\OpenLinkCamera.dll"
    IfErrors rollback
    WriteRegStr HKLM "${CLASS}\InprocServer32" "ThreadingModel" "Both"
    IfErrors rollback
    WriteRegStr HKLM "${UNINSTALL}" "DisplayName" "OpenLink Camera"
    WriteRegStr HKLM "${UNINSTALL}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKLM "${UNINSTALL}" "Publisher" "OpenLink"
    WriteRegStr HKLM "${UNINSTALL}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKLM "${UNINSTALL}" "UninstallString" '$\"$INSTDIR\Uninstall.exe$\"'
    WriteRegDWORD HKLM "${UNINSTALL}" "NoModify" 1
    WriteRegDWORD HKLM "${UNINSTALL}" "NoRepair" 1
    IfErrors rollback
    SetErrorLevel 0
    Goto done
    rollback:
        DeleteRegKey HKLM "${CLASS}"
        DeleteRegKey HKLM "${UNINSTALL}"
        Delete "$INSTDIR\OpenLinkCamera.dll"
        Delete "$INSTDIR\OpenLinkCameraHost.exe"
        Delete "$INSTDIR\LICENSE.microsoft"
        Delete "$INSTDIR\LICENSE.wil"
        Delete "$INSTDIR\LICENSE.openlink"
        Delete "$INSTDIR\Uninstall.exe"
        RMDir "$INSTDIR"
        SetErrorLevel 1
        Abort "Camera installation failed; partial registration was removed."
    done:
SectionEnd

Function un.onInit
    SetRegView 64
    SetShellVarContext all
    StrCpy $INSTDIR "$PROGRAMFILES64\OpenLink Camera"
    ReadRegStr $0 HKLM "${CLASS}\InprocServer32" ""
    ${If} $0 != "$INSTDIR\OpenLinkCamera.dll"
        MessageBox MB_ICONSTOP "The registered class does not belong to this installer. No files have been removed." /SD IDOK
        SetErrorLevel 1
        Abort
    ${EndIf}
    ; Refuse redirected component directories.
    System::Call 'kernel32::GetFileAttributesW(w "$INSTDIR") i .r0'
    IntOp $1 $0 & 0x400
    ${If} $0 == -1
    ${OrIf} $1 != 0
        SetErrorLevel 1
        Abort
    ${EndIf}
FunctionEnd

Section "Uninstall"
    ; Camera sessions must be stopped first. Never kill unrelated apps or services.
    IfSilent +2
        MessageBox MB_OK "Stop OpenLink Camera and close video apps before removing the component."
    DeleteRegKey HKLM "${CLASS}"
    DeleteRegKey HKLM "${UNINSTALL}"
    Delete /REBOOTOK "$INSTDIR\OpenLinkCamera.dll"
    Delete /REBOOTOK "$INSTDIR\OpenLinkCameraHost.exe"
    Delete "$INSTDIR\LICENSE.microsoft"
    Delete "$INSTDIR\LICENSE.wil"
    Delete "$INSTDIR\LICENSE.openlink"
    Delete /REBOOTOK "$INSTDIR\Uninstall.exe"
    RMDir /REBOOTOK "$INSTDIR"
    SetErrorLevel 0
SectionEnd
