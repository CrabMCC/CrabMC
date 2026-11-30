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
english.RemoveLauncherData=Also permanently delete Crab Launcher data for this Windows profile? This includes instances, worlds, settings, account files, and caches in:%n%n%1%n%2%n%nChoose No to keep your data. Custom folders outside these locations and credentials in Windows Credential Manager will be kept.
brazilianportuguese.RemoveLauncherData=Também excluir permanentemente os dados do Crab Launcher deste perfil do Windows? Isso inclui instâncias, mundos, configurações, arquivos de contas e caches em:%n%n%1%n%2%n%nEscolha Não para manter seus dados. Pastas personalizadas fora desses locais e credenciais no Gerenciador de Credenciais do Windows serão mantidas.
english.RemoveLauncherDataIncomplete=Some Crab Launcher data could not be removed. Check the following locations for locked files or links:%n%n%1%n%2
brazilianportuguese.RemoveLauncherDataIncomplete=Não foi possível excluir todos os dados do Crab Launcher. Verifique se há arquivos em uso ou links nestes locais:%n%n%1%n%2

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

[Code]
const
  DirectoryAttribute = $10;
  ReparsePointAttribute = $400;
  InvalidAttributes = $FFFFFFFF;

var
  RemoveLauncherData: Boolean;
  RoamingCrab, LocalCrab: String;

function CrabFileAttributes(Path: String): Cardinal;
  external 'GetFileAttributesW@kernel32.dll stdcall';

function IsOrdinaryDirectory(Path: String): Boolean;
var
  Attributes: Cardinal;
begin
  Attributes := CrabFileAttributes(Path);
  Result := (Attributes <> InvalidAttributes) and
    ((Attributes and DirectoryAttribute) <> 0) and
    ((Attributes and ReparsePointAttribute) = 0);
end;

function IsSafeDirectoryPath(Path: String): Boolean;
var
  Parent: String;
begin
  Result := False;
  while Path <> '' do
  begin
    if not IsOrdinaryDirectory(Path) then
      Exit;
    Parent := ExtractFileDir(Path);
    if Parent = Path then
      Break;
    Path := Parent;
  end;
  Result := True;
end;

function RemoveCrabDirectory(Path: String): Boolean;
var
  Entry: TFindRec;
  Child: String;
  Attributes: Cardinal;
begin
  Result := False;
  if not IsSafeDirectoryPath(Path) then
    Exit;

  if FindFirst(AddBackslash(Path) + '*', Entry) then
  try
    repeat
      if (Entry.Name <> '.') and (Entry.Name <> '..') then
      begin
        Child := AddBackslash(Path) + Entry.Name;
        Attributes := CrabFileAttributes(Child);
        if (Attributes = InvalidAttributes) or
           ((Attributes and ReparsePointAttribute) <> 0) then
          Log('Skipping inaccessible entry or reparse point: ' + Child)
        else if (Attributes and DirectoryAttribute) <> 0 then
        begin
          if not RemoveCrabDirectory(Child) then
            Log('Could not completely remove directory: ' + Child);
        end
        else if not DeleteFile(Child) then
          Log('Could not remove file: ' + Child);
      end;
    until not FindNext(Entry);
  finally
    FindClose(Entry);
  end;
  Result := RemoveDir(Path);
end;

function RemoveCrabRoot(Path: String): Boolean;
var
  Attributes: Cardinal;
begin
  Attributes := CrabFileAttributes(Path);
  if Attributes = InvalidAttributes then
  begin
    Result := (DLLGetLastError = 2) or (DLLGetLastError = 3);
    Exit;
  end;
  Result := RemoveCrabDirectory(Path);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  RoamingOK, LocalOK: Boolean;
begin
  if CurUninstallStep = usUninstall then
  begin
    if UninstallSilent then
      Exit;
    RoamingCrab := ExpandConstant('{userappdata}\crab\crab');
    LocalCrab := ExpandConstant('{localappdata}\crab\crab');
    if DirExists(RoamingCrab) or DirExists(LocalCrab) then
      RemoveLauncherData := MsgBox(
        FmtMessage(CustomMessage('RemoveLauncherData'), [RoamingCrab, LocalCrab]),
        mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
  end
  else if (CurUninstallStep = usPostUninstall) and RemoveLauncherData then
  begin
    RoamingOK := RemoveCrabRoot(RoamingCrab);
    LocalOK := RemoveCrabRoot(LocalCrab);
    if not (RoamingOK and LocalOK) then
      MsgBox(FmtMessage(CustomMessage('RemoveLauncherDataIncomplete'), [RoamingCrab, LocalCrab]),
        mbError, MB_OK);
  end;
end;
