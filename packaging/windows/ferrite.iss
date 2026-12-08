; Inno Setup installer for Ferrite on Windows.
; Windows is CLI-only because the daemon requires Unix domain sockets.
; Build with packaging/windows/build-installer.ps1 on a Windows host.

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\target\release"
#endif

#define MyAppName "Ferrite"
#define MyAppPublisher "Ferrite"
#define MyAppExeName "fe.exe"

[Setup]
AppId={{B6D5B9F4-2F7E-4D09-9E6E-9B9D6A1C9F10}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Ferrite
DefaultGroupName=Ferrite
DisableProgramGroupPage=yes
OutputDir=..\..\dist
OutputBaseFilename=Ferrite-Setup-{#MyAppVersion}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\..\assets\ferrite-icon-dark.ico
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
UninstallDisplayIcon={app}\assets\ferrite-icon-dark.ico

[Files]
Source: "{#SourceDir}\fe.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "{#SourceDir}\fe-daemon.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "{#SourceDir}\fe-runtime.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "..\..\assets\*"; DestDir: "{app}\assets"; Flags: ignoreversion
Source: "..\..\uninstall.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}\bin"; Check: NeedsAddPath('{app}\bin')

[UninstallRun]
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -File ""{app}\uninstall.ps1"" -Prefix ""{app}"""; Flags: runhidden; RunOnceId: "RemoveFerritePath"

[Code]
function NeedsAddPath(Param: string): Boolean;
var
  OrigPath: string;
begin
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', OrigPath) then
  begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Param) + ';', ';' + Uppercase(OrigPath) + ';') = 0;
end;
