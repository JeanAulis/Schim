; Inno Setup 6 installer script for Schim (Windows x64 / arm64).
; Invoked by scripts/package-windows.ps1 via ISCC.exe with /D defines:
;   AppVersion, NumericVersion, Arch, ArchAllowed, Arch64BitMode,
;   SourceExe, RepoRoot, OutputDir, OutputBaseFilename

#ifndef AppVersion
  #error "AppVersion must be defined via /DAppVersion=..."
#endif
#ifndef NumericVersion
  #error "NumericVersion must be defined via /DNumericVersion=..."
#endif
#ifndef Arch
  #error "Arch must be defined via /DArch=x64|arm64"
#endif
#ifndef ArchAllowed
  #error "ArchAllowed must be defined via /DArchAllowed=..."
#endif
#ifndef Arch64BitMode
  #error "Arch64BitMode must be defined via /DArch64BitMode=..."
#endif
#ifndef SourceExe
  #error "SourceExe must be defined via /DSourceExe=..."
#endif
#ifndef RepoRoot
  #error "RepoRoot must be defined via /DRepoRoot=..."
#endif
#ifndef OutputDir
  #error "OutputDir must be defined via /DOutputDir=..."
#endif
#ifndef OutputBaseFilename
  #error "OutputBaseFilename must be defined via /DOutputBaseFilename=..."
#endif

[Setup]
; Double opening brace escapes the literal '{' in Inno Setup's AppId syntax.
AppId={{8E9E4A6F-5D2B-4E91-9A7C-2B6E1F4D8C3A}
AppName=Schim
AppVersion={#AppVersion}
AppVerName=Schim {#AppVersion}
AppPublisher=Schim
AppPublisherURL=https://github.com/JeanAulis/Schim
AppSupportURL=https://github.com/JeanAulis/Schim/issues
AppUpdatesURL=https://github.com/JeanAulis/Schim/releases
DefaultDirName={autopf}\Schim
DefaultGroupName=Schim
AllowNoIcons=yes
LicenseFile={#RepoRoot}\LICENSE
SetupIconFile={#RepoRoot}\assets\icons\Schim.ico
UninstallDisplayIcon={app}\Schim.exe
UninstallDisplayName=Schim
VersionInfoVersion={#NumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductName=Schim
VersionInfoProductVersion={#NumericVersion}
VersionInfoProductTextVersion={#AppVersion}
VersionInfoDescription=Schim Setup ({#Arch})
; Install per-user by default (%LOCALAPPDATA%\Programs\Schim) so no UAC prompt
; is needed and the install directory stays writable; allow admin override via dialog or CLI.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
ArchitecturesAllowed={#ArchAllowed}
ArchitecturesInstallIn64BitMode={#Arch64BitMode}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
CloseApplicationsFilter=*.exe
RestartApplications=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "autostart"; Description: "Launch Schim automatically when signing in to Windows"; GroupDescription: "Startup:"; Flags: unchecked

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "Schim.exe"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\README.en.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Schim"; Filename: "{app}\Schim.exe"
Name: "{autodesktop}\Schim"; Filename: "{app}\Schim.exe"; Tasks: desktopicon

[Registry]
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Schim"; ValueData: """{app}\Schim.exe"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\Schim.exe"; Description: "{cm:LaunchProgram,Schim}"; Flags: nowait postinstall skipifsilent
