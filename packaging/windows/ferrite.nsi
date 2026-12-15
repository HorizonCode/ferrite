; NSIS installer for Ferrite on Windows.
; The daemon uses loopback TCP on Windows instead of Unix sockets; see
; COMPATIBILITY.md.
; Build with packaging/windows/build-installer.ps1, which calls makensis.

Unicode true
RequestExecutionLevel user
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "StrFunc.nsh"
!include "WinMessages.nsh"
${StrStr}

!ifndef VERSION
  !define VERSION "0.1.0"
!endif
!ifndef ARCH
  !define ARCH "x86_64"
!endif
!ifndef BIN_DIR
  !define BIN_DIR "..\..\target\release"
!endif
!ifndef OUT_DIR
  !define OUT_DIR "..\..\dist"
!endif

!define APP_NAME "Ferrite"
!define APP_PUBLISHER "Ferrite"
!define APP_EXE "fe.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Ferrite"

Name "${APP_NAME} ${VERSION}"
OutFile "${OUT_DIR}\ferrite-${VERSION}-windows-${ARCH}.exe"
InstallDir "$LOCALAPPDATA\Ferrite"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
BrandingText "${APP_NAME}"

!define MUI_ICON "..\..\assets\ferrite-icon-dark.ico"
!define MUI_UNICON "..\..\assets\ferrite-icon-dark.ico"
!define MUI_ABORTWARNING

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Add the install bin directory to the user PATH once.
Function AddToUserPath
    ReadRegStr $0 HKCU "Environment" "Path"
    StrCmp $0 "" write_first
    ; Compare whole entries: `...\Ferrite\bin-old` must not match.
    ${StrStr} $1 ";$0;" ";$INSTDIR\bin;"
    StrCmp $1 "" append
    Goto broadcast

write_first:
    WriteRegExpandStr HKCU "Environment" "Path" "$INSTDIR\bin"
    Goto broadcast

append:
    WriteRegExpandStr HKCU "Environment" "Path" "$0;$INSTDIR\bin"

broadcast:
    SendMessage ${HWND_BROADCAST} ${WM_SETTINGCHANGE} 0 "STR:Environment" /TIMEOUT=5000
FunctionEnd

Section "Ferrite" SEC_MAIN
    SetOutPath "$INSTDIR\bin"
    File "${BIN_DIR}\fe.exe"
    File "${BIN_DIR}\fe-daemon.exe"
    File "${BIN_DIR}\fe-runtime.exe"

    SetOutPath "$INSTDIR\assets"
    File "..\..\assets\*.*"

    SetOutPath "$INSTDIR"
    File "..\..\uninstall.ps1"
    File "..\..\README.md"
    File "..\..\LICENSE"

    Call AddToUserPath

    WriteUninstaller "$INSTDIR\uninstall.exe"

    WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
    WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${VERSION}"
    WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${APP_PUBLISHER}"
    WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\assets\ferrite-icon-dark.ico"
    WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
    WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
    WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
    WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
    WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
SectionEnd

Section "Uninstall"
    ; uninstall.ps1 removes the binaries, the assets and the PATH entry.
    nsExec::ExecToLog 'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\uninstall.ps1" -Prefix "$INSTDIR"'
    Pop $0

    Delete "$INSTDIR\assets\*.*"
    RMDir "$INSTDIR\assets"
    Delete "$INSTDIR\bin\*.exe"
    RMDir "$INSTDIR\bin"
    Delete "$INSTDIR\uninstall.ps1"
    Delete "$INSTDIR\README.md"
    Delete "$INSTDIR\LICENSE"
    Delete "$INSTDIR\uninstall.exe"
    RMDir "$INSTDIR"

    DeleteRegKey HKCU "${UNINST_KEY}"
SectionEnd
