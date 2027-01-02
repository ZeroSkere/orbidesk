; Orbidesk Windows Installer (Inno Setup 6)
; Compiles dist\Orbidesk-Portable\* into dist\Orbidesk-windows-x64-setup.exe
; Registers orbidesk:// deep-link URI handler, Start Menu / Desktop icons,
; and an optional OrbideskService background service task for unattended IT access.

#ifndef AppVersion
  #define AppVersion "1.1.0"
#endif

[Setup]
AppId={{8D4F62C1-4A1E-4D62-9E15-9A7C582B4F01}
AppName=Orbidesk
AppVersion={#AppVersion}
AppVerName=Orbidesk {#AppVersion}
AppPublisher=Orbidesk
AppPublisherURL=https://github.com/ZeroSkere/orbidesk
AppSupportURL=https://github.com/ZeroSkere/orbidesk/issues
DefaultDirName={autopf}\Orbidesk
DefaultGroupName=Orbidesk
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=..\dist
OutputBaseFilename=Orbidesk-windows-x64-setup
SetupIconFile=..\crates\orbidesk-app\assets\orbidesk.ico
UninstallDisplayIcon={app}\orbidesk.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "installservice"; Description: "Install OrbideskService for unattended IT access (requires Administrator)"; GroupDescription: "Background Service (Optional)"; Flags: unchecked

[Files]
Source: "..\dist\Orbidesk-Portable\orbidesk.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Orbidesk-Portable\WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\Orbidesk-Portable\orbidesk-relay.exe"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\Orbidesk"; Filename: "{app}\orbidesk.exe"
Name: "{group}\{cm:UninstallProgram,Orbidesk}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Orbidesk"; Filename: "{app}\orbidesk.exe"; Tasks: desktopicon

[Registry]
; Register orbidesk:// protocol handler for zero-trace deep-link sessions
Root: HKA; Subkey: "Software\Classes\orbidesk"; ValueType: string; ValueName: ""; ValueData: "URL:Orbidesk Remote Session Protocol"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\orbidesk"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\orbidesk\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\orbidesk.exe"",0"
Root: HKA; Subkey: "Software\Classes\orbidesk\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\orbidesk.exe"" open ""%1"""

[Run]
Filename: "{app}\orbidesk.exe"; Parameters: "service install"; StatusMsg: "Installing OrbideskService..."; Flags: runhidden runascurrentuser; Tasks: installservice
Filename: "{app}\orbidesk.exe"; Description: "{cm:LaunchProgram,Orbidesk}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\orbidesk.exe"; Parameters: "service uninstall"; Flags: runhidden; RunOnceId: "UninstallOrbideskService"
