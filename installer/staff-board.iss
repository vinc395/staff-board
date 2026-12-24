; Inno Setup 6.6 (or newer) script for the Staff Board installer.
;
; Easiest: run installer\build-installer.ps1, which builds the programs and the guide first.
; By hand, from the project's folder:  ISCC.exe installer\staff-board.iss
; Optional: /DAppVersion=0.2.0 /DSourceExe=path\to\staff-board.exe /DSourceCli=path\to\staff-board-cli.exe
;           /DGuidePdf=path\to\Staff-Board-User-Guide.pdf /DNotices=path\to\THIRD-PARTY.txt
; Output: dist\Staff-Board-Setup-<version>.exe
;
; One installer for every computer. It asks what the computer is:
; - the main copy (the server): Staff Board runs there as a Windows service and keeps the boards;
; - another computer: its window, and its AI assistant's connection (MCP), work with the main copy;
; - ask at the first start: also for only trying the demonstration.
;
; Without questions, for example to install many computers at once:
;   Staff-Board-Setup-0.2.0.exe /VERYSILENT /ALLUSERS /ROLE=other /MAINCOPY=192.168.1.20 /CODE=ABCD-EFGH-JK23
;   Staff-Board-Setup-0.2.0.exe /VERYSILENT /ALLUSERS /ROLE=server
; An update without /ROLE leaves the computer what it is.

#ifndef AppVersion
  #define AppVersion "0.2.0"
#endif
#ifndef SourceExe
  #define SourceExe "..\target\release\staff-board.exe"
#endif
#ifndef SourceCli
  #define SourceCli "..\target\release\staff-board-cli.exe"
#endif
#ifndef GuidePdf
  #define GuidePdf "..\docs\Staff-Board-User-Guide.pdf"
#endif
#ifndef Apk
  #define Apk "..\dist\Staff Board.apk"
#endif
#ifndef Notices
  #define Notices "..\docs\THIRD-PARTY.txt"
#endif

#define AppName "Staff Board"

[Setup]
; Keep this AppId for every future version, so new installers update in place.
AppId={{BFD206F9-2AB8-4540-BF2D-F5C21BB6E68D}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppName}
AppComments=Boards, lists and cards for a team, on your own computer
VersionInfoVersion={#AppVersion}.0
VersionInfoProductName={#AppName}
VersionInfoDescription={#AppName} setup
; "Install for me only" needs no administrator. A server needs "for all users".
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
DefaultDirName={autopf}\Staff Board
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
WizardStyle=modern
; (Drawn by brand\make-icons.js.)
WizardImageFile=large.bmp
WizardSmallImageFile=small.bmp
SetupIconFile=..\app\assets\staff-board.ico
UninstallDisplayIcon={app}\staff-board.exe
UninstallDisplayName={#AppName}
; Close a running copy (from this folder) before replacing its files.
CloseApplications=yes
RestartApplications=no
OutputDir=..\dist
OutputBaseFilename=Staff-Board-Setup-{#AppVersion}
Compression=lzma2/ultra64
LZMADictionarySize=131072
LZMANumFastBytes=273
LZMAUseSeparateProcess=yes
SolidCompression=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#SourceExe}"; DestDir: "{app}"; DestName: "staff-board.exe"; Flags: ignoreversion
Source: "{#SourceCli}"; DestDir: "{app}"; DestName: "staff-board-cli.exe"; Flags: ignoreversion
; The program looks for the guide under this name (Help, in the window).
Source: "{#GuidePdf}"; DestDir: "{app}"; DestName: "Staff Board user guide.pdf"; Flags: ignoreversion
; The app for Android phones and tablets: they get it from the main copy (Settings, Other computers).
Source: "{#Apk}"; DestDir: "{app}"; DestName: "Staff Board.apk"; Flags: ignoreversion
Source: "README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\LICENSE.txt"; DestDir: "{app}\licences"; Flags: ignoreversion
Source: "{#Notices}"; DestDir: "{app}\licences"; DestName: "THIRD-PARTY.txt"; Flags: ignoreversion

[Icons]
Name: "{group}\Staff Board"; Filename: "{app}\staff-board.exe"; WorkingDir: "{app}"; Comment: "Open the team's boards"
Name: "{group}\Staff Board demonstration"; Filename: "{app}\staff-board.exe"; Parameters: "demo"; WorkingDir: "{app}"; Comment: "Try Staff Board with a made-up team, apart from the real boards"
Name: "{group}\Staff Board user guide"; Filename: "{app}\Staff Board user guide.pdf"; Comment: "How to use Staff Board, step by step"
Name: "{group}\Read me"; Filename: "{app}\README.txt"
Name: "{group}\Uninstall Staff Board"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Staff Board"; Filename: "{app}\staff-board.exe"; WorkingDir: "{app}"; Comment: "Open the team's boards"; Tasks: desktopicon

[Run]
; runasoriginaluser: opened by whoever is signed in, not by the administrator who installed it.
Filename: "{app}\staff-board.exe"; Description: "Open Staff Board now"; Flags: postinstall nowait skipifsilent runasoriginaluser
Filename: "{app}\Staff Board user guide.pdf"; Description: "Open the user guide"; Flags: postinstall shellexec nowait skipifsilent unchecked runasoriginaluser

[UninstallRun]
; The service first (stopped and removed; the boards stay), so Windows doesn't start it again when
; its program is closed below.
Filename: "{app}\staff-board-cli.exe"; Parameters: "service remove"; Flags: runhidden waituntilterminated; RunOnceId: "RemoveService"; Check: IsAdminInstallMode
; Then the window: asked to close, and only then by force.
Filename: "{app}\staff-board.exe"; Parameters: "quit"; Flags: runhidden waituntilterminated; RunOnceId: "Quit"
Filename: "{sys}\WindowsPowerShell\v1.0\powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -Command ""$p = @(Get-Process staff-board, staff-board-cli -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -and $_.Path.StartsWith('{code:PsQuotedDir}\', 'OrdinalIgnoreCase') }); $p | ForEach-Object {{ [void]$_.CloseMainWindow() }; if ($p) {{ Start-Sleep -Seconds 3 }; $p | Where-Object {{ -not $_.HasExited } | Stop-Process -Force"""; Flags: runhidden waituntilterminated; RunOnceId: "Stop"

[UninstallDelete]
; Which main copy this computer used (its address and certificate; nothing of the office's).
Type: files; Name: "{app}\main-copy.json"

[Code]
const
  SERVER = 0;
  OTHER = 1;
  ASK = 2;

var
  RolePage: TInputOptionWizardPage;
  MainCopyPage: TInputQueryWizardPage;
  DownloadPage: TDownloadWizardPage;
  // What this computer was before (or ASK), and whether the choice was offered for that yet.
  RoleBefore: Integer;
  RoleSet: Boolean;
  // The service was stopped for this update, and whether it has been set up or started since.
  ServiceStopped, ServiceHandled: Boolean;

// Whether the Windows service is installed (sc answers 0 for a service it knows).
function ServiceInstalled: Boolean;
var
  ResultCode: Integer;
begin
  Result := Exec(ExpandConstant('{sys}\sc.exe'), 'query StaffBoard', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) and (ResultCode = 0);
end;

function IsServer: Boolean;
var
  Version: TWindowsVersion;
begin
  GetWindowsVersionEx(Version);
  Result := Version.ProductType <> VER_NT_WORKSTATION;
end;

// What the command line asks for: /ROLE=server, other or ask.
function AskedRole: Integer;
var
  Role: String;
begin
  Role := Lowercase(ExpandConstant('{param:ROLE|}'));
  if Role = 'server' then Result := SERVER
  else if Role = 'other' then Result := OTHER
  else if Role = 'ask' then Result := ASK
  else Result := -1;
end;

// The install folder inside a single-quoted PowerShell string (quotes doubled).
function PsQuotedDir(Param: String): String;
begin
  Result := ExpandConstant('{app}');
  StringChangeEx(Result, '''', '''''', True);
end;

// Microsoft Edge WebView2 Runtime (shows the pages in a window). Part of Windows 11, and installed
// with Edge on Windows 10; these are the registry keys Microsoft documents.
function WebView2At(Root: Integer; SubKey: String): Boolean;
var
  Version: String;
begin
  Result := RegQueryStringValue(Root, SubKey + '\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}', 'pv', Version)
    and (Version <> '') and (Version <> '0.0.0.0');
end;

function WebView2Installed: Boolean;
begin
  Result := WebView2At(HKLM, 'SOFTWARE\WOW6432Node') or WebView2At(HKLM, 'SOFTWARE') or WebView2At(HKCU, 'Software');
end;

procedure InitializeWizard;
begin
  RolePage := CreateInputOptionPage(wpSelectDir, 'What is this computer?',
    'The boards are kept in one place, the main copy. Every other computer and phone works with it live.',
    'Choose one, then click Next.', True, False);
  RolePage.Add('The main copy (the server). It keeps the boards and runs by itself, also when nobody is signed in.');
  RolePage.Add('Another computer. It works with the office''s main copy.');
  RolePage.Add('Ask me when Staff Board starts, for example to try the demonstration first.');

  MainCopyPage := CreateInputQueryPage(RolePage.ID, 'The office''s main copy', 'Where is it?',
    'Both are on the main copy, under Settings, Other computers. Leave both empty to type them when Staff Board starts.');
  MainCopyPage.Add('Address of the main copy, for example 192.168.1.20:', False);
  MainCopyPage.Add('Connection code, for example ABCD-EFGH-JK23:', False);
  MainCopyPage.Values[0] := ExpandConstant('{param:MAINCOPY|}');
  MainCopyPage.Values[1] := ExpandConstant('{param:CODE|}');

  DownloadPage := CreateDownloadPage('Getting Microsoft Edge WebView2',
    'Staff Board shows its window with WebView2, which is missing on this computer. Setup is downloading it from Microsoft.', nil);
  DownloadPage.ShowBaseNameInsteadOfUrl := True;
end;

// Tick what fits this computer, once its folder is known (an update finds what it was before).
procedure SetRole;
var
  Role: Integer;
begin
  if RoleSet then
    Exit;
  RoleSet := True;
  if ServiceInstalled then
    RoleBefore := SERVER
  else if FileExists(AddBackslash(WizardDirValue) + 'main-copy.json') or
    (not IsAdminInstallMode and FileExists(ExpandConstant('{localappdata}\Staff Board\office.json'))) then
    RoleBefore := OTHER
  else
    RoleBefore := ASK;
  Role := AskedRole;
  if Role < 0 then
  begin
    Role := RoleBefore;
    if (Role = ASK) and not WizardSilent then
      if IsServer and IsAdminInstallMode then Role := SERVER else Role := OTHER;
  end;
  if not IsAdminInstallMode then
  begin
    RolePage.CheckListBox.ItemCaption[SERVER] := 'The main copy (the server). For this, start the installer again and choose "Install for all users".';
    RolePage.CheckListBox.ItemEnabled[SERVER] := False;
    if Role = SERVER then
      Role := ASK;
  end;
  RolePage.SelectedValueIndex := Role;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = RolePage.ID then
    SetRole;
end;

function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (PageID = MainCopyPage.ID) and (RolePage.SelectedValueIndex <> OTHER);
end;

procedure GetWebView2;
var
  ResultCode: Integer;
begin
  DownloadPage.Clear;
  DownloadPage.Add('https://go.microsoft.com/fwlink/p/?LinkId=2124703', 'MicrosoftEdgeWebview2Setup.exe', '');
  DownloadPage.Show;
  try
    try
      DownloadPage.Download;
      if not Exec(ExpandConstant('{tmp}\MicrosoftEdgeWebview2Setup.exe'), '/silent /install', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) or (ResultCode <> 0) then
        SuppressibleMsgBox('WebView2 could not be installed (code ' + IntToStr(ResultCode) + '). Staff Board opens in your web browser until it is installed.', mbInformation, MB_OK, IDOK);
    except
      SuppressibleMsgBox('WebView2 could not be downloaded: ' + GetExceptionMessage + #13#10#13#10 +
        'Setup goes on. Staff Board opens in your web browser until WebView2 is installed (search for "WebView2 Runtime" on Microsoft''s website).',
        mbInformation, MB_OK, IDOK);
    end;
  finally
    DownloadPage.Hide;
  end;
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  Address, Code: String;
begin
  Result := True;
  if (CurPageID = RolePage.ID) and (RoleBefore = SERVER) and (RolePage.SelectedValueIndex <> SERVER) then
    Result := SuppressibleMsgBox('This computer is the office''s main copy now.' + #13#10#13#10 +
      'If you go on, its Windows service is removed, and the other computers can''t work until there is another main copy. The boards themselves stay on this computer.' + #13#10#13#10 +
      'Go on?', mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES
  else if CurPageID = MainCopyPage.ID then
  begin
    Address := Trim(MainCopyPage.Values[0]);
    Code := Trim(MainCopyPage.Values[1]);
    if (Address = '') <> (Code = '') then
    begin
      SuppressibleMsgBox('Type both the address and the connection code, or leave both empty.', mbError, MB_OK, IDOK);
      Result := False;
    end;
  end
  else if (CurPageID = wpReady) and not WebView2Installed then
    GetWebView2;
end;

function UpdateReadyMemo(Space, NewLine, MemoUserInfoInfo, MemoDirInfo, MemoTypeInfo, MemoComponentsInfo, MemoGroupInfo, MemoTasksInfo: String): String;
var
  What: String;
begin
  case RolePage.SelectedValueIndex of
    SERVER: What := 'The main copy (the server), as a Windows service';
    OTHER:
      if Trim(MainCopyPage.Values[0]) <> '' then
        What := 'Another computer, with the main copy at ' + Trim(MainCopyPage.Values[0])
      else if RoleBefore = OTHER then
        What := 'Another computer, with the main copy it uses now'
      else
        What := 'Another computer; Staff Board asks for the main copy''s address when it starts';
  else
    What := 'Staff Board asks when it starts';
  end;
  Result := 'This computer:' + NewLine + Space + What + NewLine + NewLine + MemoDirInfo;
  if MemoTasksInfo <> '' then
    Result := Result + NewLine + NewLine + MemoTasksInfo;
end;

// PowerShell arguments that stop the programs still running from the install folder: first by
// closing their window, then by force.
function StopArgs: String;
begin
  Result := '-NoProfile -ExecutionPolicy Bypass -Command "$p = @(Get-Process staff-board, staff-board-cli -ErrorAction SilentlyContinue | ' +
    'Where-Object { $_.Path -and $_.Path.StartsWith(''' + PsQuotedDir('') + '\'', ''OrdinalIgnoreCase'') }); ' +
    '$p | ForEach-Object { [void]$_.CloseMainWindow() }; if ($p) { Start-Sleep -Seconds 3 }; ' +
    '$p | Where-Object { -not $_.HasExited } | Stop-Process -Force"';
end;

// Before an update: stop the service and the window properly, so every change is saved and the
// files can be replaced. An AI app may hold a copy of the program open for its connection (MCP);
// it starts a new one by itself the next time it needs it.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  Result := '';
  SetRole;
  if not DirExists(ExpandConstant('{app}')) then
    Exit;
  if IsAdminInstallMode and ServiceInstalled then
  try
    ExtractTemporaryFile('staff-board-cli.exe');
    Exec(ExpandConstant('{tmp}\staff-board-cli.exe'), 'service stop', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    ServiceStopped := True;
  except
    Log('Could not stop the service: ' + GetExceptionMessage);
  end;
  try
    ExtractTemporaryFile('staff-board.exe');
    Exec(ExpandConstant('{tmp}\staff-board.exe'), 'quit', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  except
    Log('Could not ask Staff Board to close: ' + GetExceptionMessage);
  end;
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'), StopArgs, '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

// Runs the installed staff-board-cli.exe with Params, hidden. True when it succeeded; what it printed
// goes in Output (for a message).
function RunCli(Params: String; var Output: String): Boolean;
var
  ResultCode: Integer;
  OutFile: String;
  Text: AnsiString;
begin
  OutFile := ExpandConstant('{tmp}\staff-board-cli-output.txt');
  DeleteFile(OutFile);
  Result := Exec(ExpandConstant('{cmd}'), '/C ""' + ExpandConstant('{app}\staff-board-cli.exe') + '" ' + Params + ' > "' + OutFile + '" 2>&1"',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode) and (ResultCode = 0);
  Output := '';
  if LoadStringFromFile(OutFile, Text) then
    Output := Trim(String(Text));
  Log('staff-board-cli ' + Params + ': ' + Output);
end;

// Only letters, digits and . : - can be in an address or a code: nothing else reaches a command.
function OnlyPlain(S: String): Boolean;
var
  I: Integer;
begin
  Result := S <> '';
  for I := 1 to Length(S) do
    if Pos(Uppercase(S[I]), 'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.:-[]') = 0 then
      Result := False;
end;

procedure SetUpServer;
var
  Output: String;
begin
  WizardForm.StatusLabel.Caption := 'Setting up the main copy...';
  // The window on the server opens onto its own service.
  DeleteFile(ExpandConstant('{app}\main-copy.json'));
  if not RunCli('service install', Output) then
    SuppressibleMsgBox('Staff Board could not be set up as a Windows service:' + #13#10 + #13#10 + Output + #13#10 + #13#10 +
      'You can try again in a Command Prompt opened as administrator: "' + ExpandConstant('{app}\staff-board-cli.exe') + '" service install',
      mbError, MB_OK, IDOK)
  else if Pos('Note:', Output) > 0 then
    SuppressibleMsgBox(Copy(Output, Pos('Note:', Output), MaxInt), mbInformation, MB_OK, IDOK);
end;

procedure SetUpOther;
var
  Address, Code, Everyone, Output: String;
begin
  Address := Trim(MainCopyPage.Values[0]);
  Code := Trim(MainCopyPage.Values[1]);
  if (Address = '') and (Code = '') then
    Exit;
  WizardForm.StatusLabel.Caption := 'Connecting to the main copy...';
  if IsAdminInstallMode then Everyone := ' --everyone' else Everyone := '';
  StringChangeEx(Code, ' ', '', True);
  if not OnlyPlain(Address) or not OnlyPlain(Code) then
    Output := 'The address or the connection code has characters that don''t belong there.'
  else if RunCli('use-main-copy ' + Address + ' ' + Code + Everyone, Output) then
    Exit;
  SuppressibleMsgBox('Staff Board is installed, but this computer isn''t connected to the main copy yet:' + #13#10 + #13#10 + Output + #13#10 + #13#10 +
    'Staff Board asks for the address and the code again when it starts.', mbInformation, MB_OK, IDOK);
end;

// After the files are in place.
procedure CurStepChanged(CurStep: TSetupStep);
var
  Output: String;
begin
  if CurStep <> ssPostInstall then
    Exit;
  ServiceHandled := True;
  if (RolePage.SelectedValueIndex = SERVER) and IsAdminInstallMode then
    SetUpServer
  else
  begin
    if (RoleBefore = SERVER) and IsAdminInstallMode then
    begin
      // Chosen and confirmed on the page. Without questions, the main copy stays what it is.
      if WizardSilent then
        RunCli('service start', Output)
      else
        RunCli('service remove', Output);
    end;
    if RolePage.SelectedValueIndex = OTHER then
      SetUpOther;
  end;
end;

// Setup was cancelled or failed after stopping the service for the update: start it again.
procedure DeinitializeSetup;
var
  ResultCode: Integer;
begin
  if ServiceStopped and not ServiceHandled then
    Exec(ExpandConstant('{sys}\sc.exe'), 'start StaffBoard', '', SW_HIDE, ewNoWait, ResultCode);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Kept, Folder: String;
begin
  if (CurUninstallStep <> usPostUninstall) or UninstallSilent then
    Exit;
  Kept := '';
  Folder := ExpandConstant('{commonappdata}\Staff Board');
  if DirExists(Folder) then
    Kept := Kept + #13#10 + Folder + ' (administrators only)';
  Folder := ExpandConstant('{localappdata}\Staff Board\data');
  if DirExists(Folder) then
    Kept := Kept + #13#10 + Folder;
  if Kept = '' then
    Exit;
  MsgBox('Staff Board has been removed. The boards have NOT been deleted. They are still in:' + #13#10 + Kept + #13#10 + #13#10 +
    'Installing Staff Board again finds them. Delete the folder when nobody needs them any more.', mbInformation, MB_OK);
end;
