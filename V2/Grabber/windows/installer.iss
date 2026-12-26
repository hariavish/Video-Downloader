; Grabber installer script (Inno Setup 6, free: https://jrsoftware.org/isinfo.php)
#define AppName "Grabber"
#define AppVer  "2.0"
#define AppExe  "Grabber.exe"

[Setup]
AppId={{B7A2F4C1-5D3E-4F7A-9C61-2E8D0A1B3C45}
AppName={#AppName}
AppVersion={#AppVer}
AppPublisher=Grabber
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
DisableDirPage=no
; installs for the current user, no admin prompt (user can still choose "all users")
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
SetupIconFile=icon.ico
UninstallDisplayIcon={app}\{#AppExe}
OutputDir=Output
OutputBaseFilename=Grabber-Setup-{#AppVer}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Shortcuts:"

[Files]
Source: "{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "WebView2Loader.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "icon.ico"; DestDir: "{app}"; Flags: ignoreversion
; optional: put Microsoft's "MicrosoftEdgeWebview2Setup.exe" next to this file so PCs without WebView2 get it automatically
Source: "MicrosoftEdgeWebview2Setup.exe"; DestDir: "{tmp}"; Flags: deleteafterinstall skipifsourcedoesntexist; Check: NeedsWebView2

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; IconFilename: "{app}\icon.ico"
Name: "{autodesktop}\{#AppName}";  Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; IconFilename: "{app}\icon.ico"; Tasks: desktopicon

[InstallDelete]
; remove leftovers of Version 1 ("Video Downloader") when upgrading over it
Type: files; Name: "{app}\VideoDownloader.exe"
Type: files; Name: "{autoprograms}\Video Downloader.lnk"
Type: files; Name: "{autodesktop}\Video Downloader.lnk"

[Run]
Filename: "{tmp}\MicrosoftEdgeWebview2Setup.exe"; Parameters: "/silent /install"; StatusMsg: "Installing Microsoft WebView2..."; Flags: waituntilterminated skipifdoesntexist; Check: NeedsWebView2
Filename: "{app}\{#AppExe}"; Description: "Launch {#AppName}"; Flags: nowait postinstall skipifsilent

[Code]
var DirPage: TInputDirWizardPage;

function NeedsWebView2: Boolean;
var v: String;
begin
  Result := not (RegQueryStringValue(HKLM32, 'SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', v)
              or RegQueryStringValue(HKCU, 'Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', v));
end;

procedure InitializeWizard;
begin
  DirPage := CreateInputDirPage(wpSelectTasks, 'Download folder', 'Where should Grabber save downloaded videos?',
    'Choose the default folder for your downloads. Existing settings and downloads are preserved.', False, '');
  DirPage.Add('');
  DirPage.Values[0] := ExpandConstant('{%USERPROFILE}\Videos\Grabber');
end;

procedure CurStepChanged(CurStep: TSetupStep);
var d, f, p: String;
begin
  if CurStep = ssPostInstall then
  begin
    ForceDirectories(DirPage.Values[0]);
    d := ExpandConstant('{userappdata}\GrabberDownloader');
    ForceDirectories(d);
    f := d + '\settings.json';
    if not FileExists(f) then   { never overwrite an existing user's settings }
    begin
      p := DirPage.Values[0];
      StringChangeEx(p, '\', '\\', True);
      SaveStringToFile(f, '{"dir":"' + p + '"}', False);
    end;
  end;
end;
