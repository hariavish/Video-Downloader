; Grabber V3 Windows Installer (Inno Setup 6)
#define AppName "Grabber"
#define AppVer  "3.0.0"
#define AppExe  "grabber-v3.exe"

[Setup]
AppId={{8F54A3E1-9C2D-4B6A-A811-7E4D3B9F3000}
AppName={#AppName}
AppVersion={#AppVer}
AppPublisher=Grabber
AppPublisherURL=https://github.com/
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=no
; Installs for the current user without forcing elevation; user may opt into system-wide install.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
SetupIconFile=..\src-tauri\icons\icon.ico
UninstallDisplayIcon={app}\{#AppExe}
OutputDir=Output
OutputBaseFilename=Grabber-Setup-{#AppVer}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "..\src-tauri\target\release\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\src-tauri\icons\icon.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; IconFilename: "{app}\icon.ico"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; IconFilename: "{app}\icon.ico"; Tasks: desktopicon

[Registry]
; Clean up application-owned Windows Startup entry upon uninstall (added only if user enables Launch at Windows startup)
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "GrabberV3"; Flags: uninsdeletevalue

[Code]
var
  DirPage: TInputDirWizardPage;
  V2FoundPage: TWizardPage;
  WebView2Page: TWizardPage;
  WebView2StatusLabel: TNewStaticText;
  AllowOfflineMissingCheck: TNewCheckBox;
  V2Detected: Boolean;

function HasCmdFlag(const FlagName: String): Boolean;
begin
  Result := Pos(Uppercase(FlagName), Uppercase(GetCmdTail)) > 0;
end;

function IsWebView2VersionValid(const Val: String): Boolean;
begin
  Result := (Trim(Val) <> '') and (Trim(Val) <> '0.0.0.0');
end;

function NeedsWebView2: Boolean;
var
  v: String;
begin
  if HasCmdFlag('/FORCE_WEBVIEW2_MISSING') then
  begin
    Result := True;
    Exit;
  end;

  Result := True;
  if RegQueryStringValue(HKLM32, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', v) and IsWebView2VersionValid(v) then
    Result := False
  else if RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', v) and IsWebView2VersionValid(v) then
    Result := False
  else if RegQueryStringValue(HKLM64, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', v) and IsWebView2VersionValid(v) then
    Result := False;
end;

function InitializeSetup: Boolean;
var
  LocalBootstrapper: String;
begin
  Result := True;
  if WizardSilent and NeedsWebView2 and (not HasCmdFlag('/ALLOW_MISSING_WEBVIEW2')) then
  begin
    LocalBootstrapper := ExpandConstant('{src}\MicrosoftEdgeWebView2Setup.exe');
    if not FileExists(LocalBootstrapper) then
    begin
      Log('ERROR: Microsoft Edge WebView2 Runtime is not installed and no local MicrosoftEdgeWebView2Setup.exe bootstrapper was provided.');
      SuppressibleMsgBox(
        'Microsoft Edge WebView2 Runtime is required to run Grabber V3, but it was not detected on this PC.' + #13#10 + #13#10 +
        'Download and install the Evergreen WebView2 Runtime from https://developer.microsoft.com/en-us/microsoft-edge/webview2/ ' +
        'or pass /ALLOW_MISSING_WEBVIEW2 for offline staging.',
        mbCriticalError,
        MB_OK,
        IDOK
      );
      Result := False;
    end;
  end;
end;

procedure UpdateWebView2StatusText;
begin
  if WebView2StatusLabel = nil then Exit;
  if NeedsWebView2 then
    WebView2StatusLabel.Caption :=
      'Status: Microsoft Edge WebView2 Runtime was NOT detected.' + #13#10 + #13#10 +
      'Grabber V3 needs the WebView2 Runtime to display its interface. You can:' + #13#10 +
      '  1. Open the official Microsoft WebView2 download page and run the Evergreen installer (no admin required for per-user setup), then click "Re-check WebView2".' + #13#10 +
      '  2. If installing offline or staging this PC, check the acknowledgment below to finish copying Grabber files and install WebView2 before first launch.'
  else
    WebView2StatusLabel.Caption :=
      'Status: Microsoft Edge WebView2 Runtime IS installed and ready.' + #13#10 +
      'Click Next to continue installing Grabber V3.';
end;

procedure OnOpenWebView2DownloadClick(Sender: TObject);
var
  ErrCode: Integer;
begin
  ShellExec(
    'open',
    'https://developer.microsoft.com/en-us/microsoft-edge/webview2/',
    '',
    '',
    SW_SHOWNORMAL,
    ewNoWait,
    ErrCode
  );
end;

procedure OnRecheckWebView2Click(Sender: TObject);
begin
  UpdateWebView2StatusText;
end;

procedure InitializeWizard;
var
  InfoLabel: TNewStaticText;
  OpenBtn: TNewButton;
  RecheckBtn: TNewButton;
begin
  V2Detected := DirExists(ExpandConstant('{userappdata}\GrabberDownloader'));

  DirPage := CreateInputDirPage(
    wpSelectTasks,
    'Default download folder',
    'Where should Grabber save downloaded videos?',
    'Existing settings, database history, and downloaded media are always preserved during upgrades.',
    False,
    ''
  );
  DirPage.Add('');
  DirPage.Values[0] := ExpandConstant('{%USERPROFILE}\Videos\Grabber');

  V2FoundPage := CreateCustomPage(
    DirPage.ID,
    'Data & upgrade safety',
    'Existing downloads and application data protection'
  );
  InfoLabel := TNewStaticText.Create(V2FoundPage);
  InfoLabel.Parent := V2FoundPage.Surface;
  InfoLabel.AutoSize := False;
  InfoLabel.WordWrap := True;
  InfoLabel.Width := V2FoundPage.SurfaceWidth;
  InfoLabel.Height := 160;
  if V2Detected then
    InfoLabel.Caption :=
      'Grabber V2 data was detected in your AppData folder.' + #13#10 + #13#10 +
      'Grabber V3 leaves V2 completely untouched. After opening Grabber V3, you can optionally review and import V2 settings or history from Settings -> Import V2 data.' + #13#10 + #13#10 +
      'Uninstalling Grabber removes only the application files, shortcuts, and Grabber startup entry. Your downloaded media and database are never deleted silently.'
  else
    InfoLabel.Caption :=
      'Upgrading preserves your existing Grabber V3 database, settings, queue, history, and 30-day recovery data.' + #13#10 + #13#10 +
      'Uninstalling Grabber removes only application binaries, shortcuts, and application startup entries. Downloaded media folders are never deleted.';

  WebView2Page := CreateCustomPage(
    V2FoundPage.ID,
    'Microsoft Edge WebView2 Runtime',
    'Required desktop UI runtime check'
  );
  WebView2StatusLabel := TNewStaticText.Create(WebView2Page);
  WebView2StatusLabel.Parent := WebView2Page.Surface;
  WebView2StatusLabel.AutoSize := False;
  WebView2StatusLabel.WordWrap := True;
  WebView2StatusLabel.Width := WebView2Page.SurfaceWidth;
  WebView2StatusLabel.Height := 120;

  OpenBtn := TNewButton.Create(WebView2Page);
  OpenBtn.Parent := WebView2Page.Surface;
  OpenBtn.Top := 130;
  OpenBtn.Left := 0;
  OpenBtn.Width := 230;
  OpenBtn.Height := 26;
  OpenBtn.Caption := 'Open Official Microsoft Download Page';
  OpenBtn.OnClick := @OnOpenWebView2DownloadClick;

  RecheckBtn := TNewButton.Create(WebView2Page);
  RecheckBtn.Parent := WebView2Page.Surface;
  RecheckBtn.Top := 130;
  RecheckBtn.Left := 240;
  RecheckBtn.Width := 160;
  RecheckBtn.Height := 26;
  RecheckBtn.Caption := 'Re-check WebView2';
  RecheckBtn.OnClick := @OnRecheckWebView2Click;

  AllowOfflineMissingCheck := TNewCheckBox.Create(WebView2Page);
  AllowOfflineMissingCheck.Parent := WebView2Page.Surface;
  AllowOfflineMissingCheck.Top := 170;
  AllowOfflineMissingCheck.Left := 0;
  AllowOfflineMissingCheck.Width := WebView2Page.SurfaceWidth;
  AllowOfflineMissingCheck.Caption := 'Continue offline installation (I will install WebView2 Runtime before launching Grabber)';
  AllowOfflineMissingCheck.Checked := HasCmdFlag('/ALLOW_MISSING_WEBVIEW2');

  UpdateWebView2StatusText;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := False;
  if PageID = WebView2Page.ID then
    Result := (not NeedsWebView2) or WizardSilent;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
begin
  Result := True;
  if (CurPageID = WebView2Page.ID) and NeedsWebView2 then
  begin
    if not AllowOfflineMissingCheck.Checked then
    begin
      SuppressibleMsgBox(
        'Microsoft Edge WebView2 Runtime was not detected yet.' + #13#10 + #13#10 +
        'Install WebView2 Runtime using the official Microsoft download page and click "Re-check WebView2", ' +
        'or check "Continue offline installation" to finish copying Grabber files.',
        mbInformation,
        MB_OK,
        IDOK
      );
      Result := False;
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  LocalBootstrapper: String;
  ResultCode: Integer;
begin
  if CurStep = ssPostInstall then
  begin
    ForceDirectories(DirPage.Values[0]);
    ForceDirectories(ExpandConstant('{userappdata}\com.grabber.v3'));
    if NeedsWebView2 and (not HasCmdFlag('/ALLOW_MISSING_WEBVIEW2')) then
    begin
      LocalBootstrapper := ExpandConstant('{src}\MicrosoftEdgeWebView2Setup.exe');
      if FileExists(LocalBootstrapper) then
      begin
        Log('Running local MicrosoftEdgeWebView2Setup.exe bootstrapper...');
        if not Exec(LocalBootstrapper, '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
          Log('WARNING: Local WebView2 bootstrapper failed to start.')
        else
          Log('Local WebView2 bootstrapper finished with code ' + IntToStr(ResultCode));
      end;
    end;
  end;
end;

function InitializeUninstall: Boolean;
begin
  Result := True;
  if not UninstallSilent then
  begin
    MsgBox(
      'Grabber V3 will now uninstall application files, shortcuts, and any Grabber startup entry.' + #13#10 + #13#10 +
      'Your downloaded videos, music, and user folders are never deleted.',
      mbInformation,
      MB_OK
    );
  end;
end;
