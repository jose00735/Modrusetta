; The graphical installer (Inno Setup 6). build-installer.ps1 runs this.
; Installs for the current user only, so it asks for no administrator rights.
#ifndef AppVersion
  #error Run build-installer.ps1, which passes AppVersion, Stage and Dist
#endif

[Setup]
AppId={{B0B6B0C2-6E0C-4B53-9A54-5D1C6E7A2F41}
AppName=Modrusetta
AppVersion={#AppVersion}
AppPublisher=jose00735
AppPublisherURL=https://github.com/jose00735/Modrusetta
AppSupportURL=https://github.com/jose00735/Modrusetta/issues
VersionInfoVersion={#AppVersion}
VersionInfoDescription=Modrusetta Setup
DefaultDirName={localappdata}\Programs\Modrusetta
DefaultGroupName=Modrusetta
PrivilegesRequired=lowest
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#Dist}
OutputBaseFilename=Modrusetta-Setup-{#AppVersion}
SetupIconFile=..\assets\modrusetta.ico
WizardSmallImageFile=wizard-small.bmp
WizardImageFile=wizard.bmp
UninstallDisplayIcon={app}\Modrusetta.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
DisableWelcomePage=no
CloseApplications=yes

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#Stage}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Icons]
Name: "{group}\Modrusetta"; Filename: "{app}\Modrusetta.exe"
Name: "{userdesktop}\Modrusetta"; Filename: "{app}\Modrusetta.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Modrusetta.exe"; Description: "{cm:LaunchProgram,Modrusetta}"; Flags: nowait postinstall skipifsilent
