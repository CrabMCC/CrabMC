#ifndef AppVersion
  #define AppVersion "26.12"
#endif

#ifndef AppNumericVersion
  #define AppNumericVersion "26.12.0.0"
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
  #define OutputBaseFilename "Crab-26.12-windows-x64-setup"
#endif

[Setup]
AppId={{B48C9D2F-6A3E-4F1D-9E72-5C8B3A7D2E10}}
AppName=CrabMC
AppVersion={#AppVersion}
AppVerName=CrabMC {#AppVersion}
AppPublisher=CrabMC
AppPublisherURL=https://github.com/CrabMCC/CrabMC
AppSupportURL=https://github.com/CrabMCC/CrabMC/issues
AppUpdatesURL=https://github.com/CrabMCC/CrabMC/releases
DefaultDirName={autopf}\CrabMC
DefaultGroupName=CrabMC
DisableWelcomePage=no
DisableDirPage=no
DisableProgramGroupPage=yes
DisableReadyPage=no
DisableFinishedPage=no
UsePreviousAppDir=yes
UsePreviousGroup=yes
UsePreviousTasks=yes
LicenseFile={#RepoRoot}\LICENSE
SetupIconFile={#RepoRoot}\package\windows\crab.ico
UninstallDisplayIcon={app}\CrabMC.exe
UninstallDisplayName=CrabMC
WizardStyle=modern
WizardImageFile={#RepoRoot}\package\windows\wizard-sidebar.bmp
WizardSmallImageFile={#RepoRoot}\package\windows\wizard-small.bmp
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
VersionInfoVersion={#AppNumericVersion}
VersionInfoTextVersion={#AppVersion}
VersionInfoProductName=CrabMC
VersionInfoDescription=CrabMC Setup
VersionInfoCompany=CrabMC

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[CustomMessages]
english.CreateStartMenuShortcut=Create a &Start Menu shortcut
brazilianportuguese.CreateStartMenuShortcut=Criar atalho no &Menu Iniciar
english.UpgradeNotice=Existing user data (instances, worlds, accounts, and settings) will be preserved.
brazilianportuguese.UpgradeNotice=Os dados existentes do usuário (instâncias, mundos, contas e configurações) serão preservados.
english.UninstallOptionsTitle=Uninstall Options
brazilianportuguese.UninstallOptionsTitle=Opções de Desinstalação
english.UninstallOptionsDescription=Choose whether to remove CrabMC user data along with the application.
brazilianportuguese.UninstallOptionsDescription=Escolha se deseja remover os dados de usuário do CrabMC junto com o aplicativo.
english.RemoveLauncherDataCheckbox=Remove all CrabMC files and user data
brazilianportuguese.RemoveLauncherDataCheckbox=Remover todos os arquivos e dados de usuário do CrabMC
english.RemoveLauncherDataHint=Removes CrabMC application data, instances, worlds, configurations, and caches in:%n%1%n%2%n%nLeave unchecked to preserve your data. Custom external folders and Windows Credential Manager entries are never removed.
brazilianportuguese.RemoveLauncherDataHint=Remove os dados do aplicativo CrabMC, instâncias, mundos, configurações e caches em:%n%1%n%2%n%nDeixe desmarcado para preservar seus dados. Pastas externas personalizadas e credenciais no Gerenciador de Credenciais do Windows nunca são removidas.
english.UninstallConfirmButton=&Uninstall
brazilianportuguese.UninstallConfirmButton=&Desinstalar
english.RemoveLauncherDataIncomplete=Some CrabMC data could not be removed. Check the following locations for locked files or links:%n%n%1%n%2
brazilianportuguese.RemoveLauncherDataIncomplete=Não foi possível excluir todos os dados do CrabMC. Verifique se há arquivos em uso ou links nestes locais:%n%n%1%n%2

[Tasks]
Name: "startmenu"; Description: "{cm:CreateStartMenuShortcut}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[InstallDelete]
Type: files; Name: "{app}\crabmc.exe"

[Files]
Source: "{#StageDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\CrabMC\CrabMC"; Filename: "{app}\CrabMC.exe"; IconFilename: "{app}\CrabMC.exe"; Tasks: startmenu
Name: "{autoprograms}\CrabMC\Uninstall CrabMC"; Filename: "{uninstallexe}"; Tasks: startmenu
Name: "{autodesktop}\CrabMC"; Filename: "{app}\CrabMC.exe"; IconFilename: "{app}\CrabMC.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\CrabMC.exe"; Description: "{cm:LaunchProgram,CrabMC}"; Flags: nowait postinstall skipifsilent

[Code]
const
  DirectoryAttribute = $10;
  ReparsePointAttribute = $400;
  InvalidAttributes = $FFFFFFFF;

var
  RemoveLauncherData: Boolean;
  RoamingCrab, LocalCrab: String;
  RemoveDataCheckBox: TNewCheckBox;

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

procedure InitializeUninstallProgressForm();
var
  OptionsPage, ProgressPage: TNewNotebookPage;
  HintLabel: TNewStaticText;
  UninstallButton: TNewButton;
  SavedPageName, SavedPageDesc: String;
begin
  RemoveLauncherData := False;
  RoamingCrab := ExpandConstant('{userappdata}\crab\crab');
  LocalCrab := ExpandConstant('{localappdata}\crab\crab');

  if UninstallSilent then
    Exit;

  ProgressPage := UninstallProgressForm.InnerNotebook.ActivePage;
  SavedPageName := UninstallProgressForm.PageNameLabel.Caption;
  SavedPageDesc := UninstallProgressForm.PageDescriptionLabel.Caption;

  OptionsPage := TNewNotebookPage.Create(UninstallProgressForm);
  OptionsPage.Notebook := UninstallProgressForm.InnerNotebook;
  OptionsPage.Parent := UninstallProgressForm.InnerNotebook;
  OptionsPage.Align := alClient;

  RemoveDataCheckBox := TNewCheckBox.Create(UninstallProgressForm);
  RemoveDataCheckBox.Parent := OptionsPage;
  RemoveDataCheckBox.Left := ScaleX(0);
  RemoveDataCheckBox.Top := ScaleY(12);
  RemoveDataCheckBox.Width := OptionsPage.ClientWidth;
  RemoveDataCheckBox.Height := ScaleY(22);
  RemoveDataCheckBox.Caption := CustomMessage('RemoveLauncherDataCheckbox');
  RemoveDataCheckBox.Checked := False;

  HintLabel := TNewStaticText.Create(UninstallProgressForm);
  HintLabel.Parent := OptionsPage;
  HintLabel.Left := ScaleX(20);
  HintLabel.Top := RemoveDataCheckBox.Top + RemoveDataCheckBox.Height + ScaleY(8);
  HintLabel.Width := OptionsPage.ClientWidth - ScaleX(20);
  HintLabel.AutoSize := True;
  HintLabel.WordWrap := True;
  HintLabel.Caption := FmtMessage(CustomMessage('RemoveLauncherDataHint'), [RoamingCrab, LocalCrab]);

  UninstallButton := TNewButton.Create(UninstallProgressForm);
  UninstallButton.Parent := UninstallProgressForm;
  UninstallButton.Width := UninstallProgressForm.CancelButton.Width;
  UninstallButton.Height := UninstallProgressForm.CancelButton.Height;
  UninstallButton.Top := UninstallProgressForm.CancelButton.Top;
  UninstallButton.Left := UninstallProgressForm.CancelButton.Left - UninstallButton.Width - ScaleX(8);
  UninstallButton.Caption := CustomMessage('UninstallConfirmButton');
  UninstallButton.Default := True;
  UninstallButton.ModalResult := mrOk;

  UninstallProgressForm.PageNameLabel.Caption := CustomMessage('UninstallOptionsTitle');
  UninstallProgressForm.PageDescriptionLabel.Caption := CustomMessage('UninstallOptionsDescription');
  UninstallProgressForm.InnerNotebook.ActivePage := OptionsPage;
  UninstallProgressForm.CancelButton.Enabled := True;
  UninstallProgressForm.CancelButton.ModalResult := mrCancel;

  if UninstallProgressForm.ShowModal <> mrOk then
    Abort;

  RemoveLauncherData := RemoveDataCheckBox.Checked;
  UninstallButton.Visible := False;
  UninstallProgressForm.CancelButton.ModalResult := mrNone;
  UninstallProgressForm.InnerNotebook.ActivePage := ProgressPage;
  UninstallProgressForm.PageNameLabel.Caption := SavedPageName;
  UninstallProgressForm.PageDescriptionLabel.Caption := SavedPageDesc;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  RoamingOK, LocalOK: Boolean;
begin
  if (CurUninstallStep = usPostUninstall) and RemoveLauncherData then
  begin
    RoamingOK := RemoveCrabRoot(RoamingCrab);
    LocalOK := RemoveCrabRoot(LocalCrab);
    RemoveDir(ExpandConstant('{userappdata}\crab'));
    RemoveDir(ExpandConstant('{localappdata}\crab'));
    if (not (RoamingOK and LocalOK)) and (not UninstallSilent) then
      MsgBox(FmtMessage(CustomMessage('RemoveLauncherDataIncomplete'), [RoamingCrab, LocalCrab]),
        mbError, MB_OK);
  end;
end;
