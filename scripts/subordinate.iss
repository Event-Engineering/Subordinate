; Windows installer for Subordinate (Inno Setup 6).
;   iscc /DAppVersion=0.1.0 /DExe=target\release\subordinate.exe scripts\subordinate.iss
; Per-user install (no admin prompt for the app itself) into %LOCALAPPDATA%\Programs\Subordinate.
; Settings, logs and models live in %LOCALAPPDATA%\Subordinate and are kept on uninstall;
; the app downloads the models itself on first run.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef Exe
  #define Exe "..\target\release\subordinate.exe"
#endif
#ifndef VcRedist
  #define VcRedist ""
#endif

[Setup]
AppId={{6F3C2B8E-5D7A-4C1E-9B2F-8A0D4E6C1B37}
AppName=Subordinate
AppVersion={#AppVersion}
AppPublisher=Event Engineering
AppPublisherURL=https://event.engineering
DefaultDirName={localappdata}\Programs\Subordinate
DefaultGroupName=Subordinate
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\dist
OutputBaseFilename=Subordinate-{#AppVersion}-Setup-x64
SetupIconFile=..\assets\logo\subordinate.ico
UninstallDisplayIcon={app}\subordinate.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
#if VcRedist != ""
Source: "{#VcRedist}"; DestDir: "{tmp}"; Flags: deleteafterinstall; Check: NeedsVcRedist
#endif

[Icons]
Name: "{autoprograms}\Subordinate"; Filename: "{app}\subordinate.exe"
Name: "{autodesktop}\Subordinate"; Filename: "{app}\subordinate.exe"; Tasks: desktopicon

[Run]
#if VcRedist != ""
Filename: "{tmp}\vc_redist.x64.exe"; Parameters: "/install /quiet /norestart"; StatusMsg: "Installing the Microsoft Visual C++ runtime..."; Check: NeedsVcRedist; Flags: waituntilterminated
#endif
Filename: "{app}\subordinate.exe"; Description: "Start Subordinate"; Flags: nowait postinstall skipifsilent
; in-app updates run this installer with /SILENT: start the new version afterwards
Filename: "{app}\subordinate.exe"; Flags: nowait; Check: WizardSilent

[Code]
function NeedsVcRedist: Boolean;
begin
  Result := not FileExists(ExpandConstant('{sys}\vcruntime140.dll')) or not FileExists(ExpandConstant('{sys}\vcruntime140_1.dll'));
end;
