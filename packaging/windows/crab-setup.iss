#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif

#ifndef StageDir
  #define StageDir "..\..\dist\windows-installer-stage"
#endif

#ifndef RepoRoot
  #define RepoRoot "..\.."
#endif

#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

#ifndef OutputBaseFilename
  #define OutputBaseFilename "Crab-0.1.0-windows-x64-setup"
#endif

[Setup]
AppId={{B48C9D2F-6A3E-4F1D-9E72-5C8B3A7D2E10}}
AppName=Crab Launcher
AppVersion={#AppVersion}
AppVerName=Crab Launcher {#AppVersion}
AppPublisher=Crab Launcher
AppPublisherURL=https://github.com/vegecederi/crablauncher
AppSupportURL=https://github.com/vegecederi/crablauncher/issues
AppUpdatesURL=https://github.com/vegecederi/crablauncher/releases
DefaultDirName={autopf}\Crab Launcher
DefaultGroupName=Crab Launcher
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=no
DisableFinishedPage=no
UsePreviousAppDir=yes
UsePreviousGroup=yes
UsePreviousTasks=yes
LicenseFile={#RepoRoot}\LICENSE
SetupIconFile={#RepoRoot}\packaging\windows\crab.ico
UninstallDisplayIcon={app}\crab-launcher.exe
UninstallDisplayName=Crab Launcher
WizardStyle=modern
WizardImageFile={#RepoRoot}\packaging\windows\wizard-sidebar.bmp
WizardSmallImageFile={#RepoRoot}\packaging\windows\wizard-small.bmp
WizardImageStretch=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
Compression=lzma2/max
SolidCompression=yes
CloseApplications=force
RestartApplications=no
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
VersionInfoVersion={#AppVersion}.0
VersionInfoProductName=Crab Launcher
VersionInfoDescription=Crab Launcher Setup
VersionInfoCompany=Crab Launcher

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[CustomMessages]
english.CreateStartMenuShortcut=Create a &Start Menu shortcut
brazilianportuguese.CreateStartMenuShortcut=Criar atalho no &Menu Iniciar
english.UpgradeNotice=Existing user data (instances, worlds, accounts, and settings) will be preserved.
brazilianportuguese.UpgradeNotice=Os dados existentes do usuário (instâncias, mundos, contas e configurações) serão preservados.

[Tasks]
Name: "startmenu"; Description: "{cm:CreateStartMenuShortcut}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Crab Launcher\Crab Launcher"; Filename: "{app}\crab-launcher.exe"; IconFilename: "{app}\crab-launcher.exe"; Tasks: startmenu
Name: "{autoprograms}\Crab Launcher\Uninstall Crab Launcher"; Filename: "{uninstallexe}"; Tasks: startmenu
Name: "{autodesktop}\Crab Launcher"; Filename: "{app}\crab-launcher.exe"; IconFilename: "{app}\crab-launcher.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\crab-launcher.exe"; Description: "{cm:LaunchProgram,Crab Launcher}"; Flags: nowait postinstall skipifsilent
