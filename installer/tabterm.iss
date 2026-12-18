; Inno Setup script for tabterm. Built in CI:
;   ISCC.exe /DAppVersion=0.6.20 installer\tabterm.iss
; Installs for the current user only (no administrator rights needed).

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{6B0F7C5E-3A53-4B0E-9C3B-7A1B0C0F7A11}
AppName=tabterm
AppVersion={#AppVersion}
AppPublisher=tabterm
AppPublisherURL=https://github.com/Abdukosim/tabterm
AppSupportURL=https://github.com/Abdukosim/tabterm/issues
VersionInfoVersion={#AppVersion}
DefaultDirName={autopf}\tabterm
DefaultGroupName=tabterm
SetupIconFile=..\assets\icon.ico
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=tabterm-{#AppVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
UninstallDisplayName=tabterm
UninstallDisplayIcon={app}\tabterm.exe
DisableProgramGroupPage=yes
LicenseFile=..\LICENSE-MIT
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"; Flags: unchecked

[Files]
Source: "..\target\release\tabterm.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
; VcXsrv, when CI could fetch it (see build.yml).
Source: "..\xserver\*"; DestDir: "{app}\xserver"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\tabterm"; Filename: "{app}\tabterm.exe"
Name: "{autodesktop}\tabterm"; Filename: "{app}\tabterm.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\tabterm.exe"; Description: "Start tabterm"; Flags: nowait postinstall skipifsilent

; Sessions, passwords and settings live in the user's own folder and are kept
; when tabterm is uninstalled.
