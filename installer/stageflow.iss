; The recipe for stageflow-setup-<version>.exe, read by Inno Setup.
; make_installer.ps1 fills the folder it packs and gives the version.
#ifndef Version
  #error Run make_installer.ps1; it gives the version and the files
#endif

[Setup]
; the same for every version, so a newer one updates the one that is there
AppId={{6B0E3C52-6E0B-4C53-9C0B-5D1B7A4F2E31}
AppName=stageflow
AppVersion={#Version}
AppVerName=stageflow {#Version}
AppPublisher=Om Bhartiya
VersionInfoVersion={#Version}
; for this Windows user only: no administrator password, and the program can keep the
; user's projects beside itself
PrivilegesRequired=lowest
DefaultDirName={autopf}\stageflow
DisableProgramGroupPage=yes
AllowNoIcons=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
InfoBeforeFile={#Files}\README.txt
SetupIconFile={#Files}\stageflow.ico
UninstallDisplayIcon={app}\stageflow.ico
UninstallDisplayName=stageflow
WizardStyle=modern
Compression=lzma2
SolidCompression=yes
CloseApplications=no
OutputDir={#Out}
OutputBaseFilename=stageflow-setup-{#Version}

[Tasks]
Name: desktop; Description: "Put a stageflow icon on the desktop"

[Files]
Source: "{#Files}\*"; DestDir: "{app}"; Flags: recursesubdirs ignoreversion

[Dirs]
; never taken away with files in it
Name: "{app}\projects"
; the watched-folder example looks here for a newer model
Name: "{app}\output\office\incoming"

[Icons]
Name: "{autoprograms}\stageflow"; Filename: "{app}\stageflow.exe"; WorkingDir: "{app}"; IconFilename: "{app}\stageflow.ico"
Name: "{autodesktop}\stageflow"; Filename: "{app}\stageflow.exe"; WorkingDir: "{app}"; IconFilename: "{app}\stageflow.ico"; Tasks: desktop

[Run]
Filename: "{app}\stageflow.exe"; WorkingDir: "{app}"; Description: "Start stageflow"; Flags: postinstall nowait skipifsilent

[Code]
{ Windows locks a program while it runs, so then it can't be replaced or removed. }
function IsLocked(): Boolean;
var
  F: TFileStream;
begin
  Result := False;
  if FileExists(ExpandConstant('{app}\stageflow.exe')) then
  try
    F := TFileStream.Create(ExpandConstant('{app}\stageflow.exe'), fmOpenReadWrite or fmShareExclusive);
    F.Free;
  except
    Result := True;
  end;
end;

{ A virus scanner may hold the file for a moment after stageflow is closed, so a locked
  file is looked at again for up to five seconds before it counts as running. }
function IsRunning(): Boolean;
var
  Tries: Integer;
begin
  Result := IsLocked();
  Tries := 0;
  while Result and (Tries < 10) do
  begin
    Sleep(500);
    Result := IsLocked();
    Tries := Tries + 1;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if IsRunning() then
    Result := 'stageflow is running. Close its black window, then go back and click Install again.';
end;

function InitializeUninstall(): Boolean;
begin
  Result := True;
  while Result and IsRunning() do
    Result := SuppressibleMsgBox('stageflow is running. Close its black window, then click Retry.', mbError, MB_RETRYCANCEL, IDCANCEL) = IDRETRY;
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if (Step = usPostUninstall) and DirExists(ExpandConstant('{app}\projects')) then
    SuppressibleMsgBox('Your own projects are still there, in' + #13#10 + ExpandConstant('{app}\projects'), mbInformation, MB_OK, IDOK);
end;
