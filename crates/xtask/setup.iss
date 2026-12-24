; The setup program for Windows, built by `cargo run -p xtask` with Inno Setup 7.
;
; Defines from xtask: NAME, VERSION, VERSION_NUMBERS, ROOT, APP, PICTURES, OUTPUT_DIR, OUTPUT_NAME.

#define EXE "lumlith-app.exe"

[Setup]
; Updates find the older installation by this, and a test name stays apart.
AppId={#NAME}
AppName={#NAME}
AppVersion={#VERSION}
AppPublisher=Lumlith
UninstallDisplayName={#NAME}
UninstallDisplayIcon={app}\{#EXE}
VersionInfoVersion={#VERSION_NUMBERS}
VersionInfoProductName={#NAME}
VersionInfoProductTextVersion={#VERSION}
VersionInfoDescription={#NAME} setup
VersionInfoCopyright=AGPL-3.0

PrivilegesRequired=lowest
SetupArchitecture=x64
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DefaultDirName={localappdata}\Programs\{#NAME}
DisableWelcomePage=yes
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
CloseApplications=yes
RestartApplications=no

OutputDir={#OUTPUT_DIR}
OutputBaseFilename={#OUTPUT_NAME}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern dynamic
SetupIconFile={#PICTURES}\setup.ico
; The program's icon in place of the pictures that come with the tool.
WizardImageFile={#PICTURES}\large-*.bmp
WizardImageFileDynamicDark={#PICTURES}\large-*.bmp
WizardSmallImageFile={#PICTURES}\small-*.bmp
WizardSmallImageFileDynamicDark={#PICTURES}\small-*.bmp
WizardImageAlphaFormat=defined
WizardImageBackColor=none
WizardImageBackColorDynamicDark=none
WizardSmallImageBackColor=none
WizardSmallImageBackColorDynamicDark=none

[Messages]
FinishedHeadingLabel=[name] is installed
FinishedLabel=You can find it in the Start menu.
FinishedLabelNoIcons=You can find it in the Start menu.
ClickFinish=
; The only page between the folder and the progress: the shortcut.
WizardSelectTasks=Shortcuts
SelectTasksDesc=Should [name] be on the desktop too?
SelectTasksLabel2=It is always in the Start menu.
ConfirmUninstall=Remove %1? Your pictures and scenes stay.

[Tasks]
Name: "desktop"; Description: "Desktop shortcut"

[Files]
; The program comes first: if it cannot be replaced, the installation is given up before anything
; else is changed.
Source: "{#APP}"; DestDir: "{app}"; DestName: "{#EXE}"; Flags: ignoreversion
Source: "{#ROOT}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#ROOT}\THIRD-PARTY-LICENCES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#NAME}"; Filename: "{app}\{#EXE}"
Name: "{autodesktop}\{#NAME}"; Filename: "{app}\{#EXE}"; Tasks: desktop

[Run]
Filename: "{app}\{#EXE}"; Description: "Open {#NAME}"; Flags: postinstall nowait skipifsilent

[Code]
// A running program cannot be opened for writing.
function IsOpenAt(const Path: String): Boolean;
begin
  Result := False;
  if FileExists(Path) then
    try
      TFileStream.Create(Path, fmOpenReadWrite or fmShareDenyNone).Free;
    except
      Result := True;
    end;
end;

// The tool's page for an open program also offers not to close it, and would then ask to skip the
// file, which leaves half an update. The setup stays on the page instead.
function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = wpPreparing) and WizardForm.PreparingNoRadio.Checked
    and IsOpenAt(ExpandConstant('{app}\{#EXE}')) then
  begin
    SuppressibleMsgBox('{#NAME} is open, so nothing was changed. Close it, or let the setup close it.',
      mbError, MB_OK, IDOK);
    Result := False;
  end;
end;

// The tasks page is the last one before the installation, so its button says "Install". Two other
// pages carry small pictures of the tool's own: they go, and the text takes their place. On the
// last page the blank `ClickFinish` leaves empty lines behind, so the tick moves up under the text.
procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpSelectTasks then
    WizardForm.NextButton.Caption := SetupMessage(msgButtonInstall);
  if CurPageID = wpSelectDir then
  begin
    WizardForm.SelectDirBitmapImage.Visible := False;
    WizardForm.SelectDirLabel.Left := 0;
  end;
  if CurPageID = wpFinished then
  begin
    WizardForm.FinishedLabel.Caption := Trim(WizardForm.FinishedLabel.Caption);
    WizardForm.FinishedLabel.AdjustHeight;
    WizardForm.RunList.Top :=
      WizardForm.FinishedLabel.Top + WizardForm.FinishedLabel.Height + ScaleY(12);
  end;
  if CurPageID = wpPreparing then
  begin
    WizardForm.PreparingErrorBitmapImage.Visible := False;
    WizardForm.PreparingLabel.Left := 0;
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and IsOpenAt(ExpandConstant('{app}\{#EXE}')) do
    Result := SuppressibleMsgBox('{#NAME} is open. Close it, then try again.',
      mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

function IsLink(const Path: String): Boolean;
var
  Found: TFindRec;
begin
  Result := False;
  if FindFirst(Path, Found) then
  begin
    // The attribute of links and junctions.
    Result := Found.Attributes and $400 <> 0;
    FindClose(Found);
  end;
end;

// The program's own data. `[UninstallDelete]` would do but for one case: it cannot leave the
// folders alone when the folder above them is a link. `DelTree` removes a link it meets and
// never goes into it.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Data: String;
begin
  if CurUninstallStep <> usPostUninstall then
    exit;
  Data := ExpandConstant('{localappdata}\{#NAME}');
  if IsLink(Data) then
    exit;
  if not IsLink(Data + '\maps') then
    DelTree(Data + '\maps', True, True, True);
  if not IsLink(Data + '\snapshots') then
    DelTree(Data + '\snapshots', True, True, True);
  DeleteFile(Data + '\settings.json');
  RemoveDir(Data);
end;
