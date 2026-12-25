#ifndef AppVersion
  #define AppVersion "0.7.1"
#endif
#ifndef ReleaseTag
  #define ReleaseTag AppVersion
#endif

#define AppExeName "Duckify.exe"

[Setup]
AppId={{63F62DA4-7B4A-4B93-9010-23C78F23F60B}
AppName=Duckify
AppVersion={#AppVersion}
AppPublisher=Duckify
DefaultDirName={localappdata}\Programs\Duckify
DefaultGroupName=Duckify
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
OutputDir=..\..\target\release
OutputBaseFilename=Duckify-{#ReleaseTag}-windows-x64-setup
SetupLogging=yes
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
SetupIconFile=..\icons\duckify.ico
UninstallDisplayIcon={app}\{#AppExeName}

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"

[Files]
Source: "..\..\target\release\duckify.exe"; DestDir: "{app}"; DestName: "{#AppExeName}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Duckify"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\{#AppExeName}"
Name: "{autodesktop}\Duckify"; Filename: "{app}\{#AppExeName}"; IconFilename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch Duckify"; Flags: postinstall nowait skipifsilent

[UninstallDelete]
; The program that an update replaced; Duckify removes it at its next start.
Type: files; Name: "{app}\Duckify.old.exe"

[Code]
const
  // Held while Duckify runs (bin/duckify/src/instance.rs).
  RunningMutex = 'Local\Duckify.SingleInstance';

// CloseApplications is only for Setup. A running Duckify, also one that is only in the
// tray, keeps its files and Soloist open and would write some of them again.
function InitializeUninstall: Boolean;
begin
  Result := True;
  while Result and CheckForMutexes(RunningMutex) do
    Result := SuppressibleMsgBox(
      'Duckify is still running. Quit it from its icon in the system tray, then click OK to continue.',
      mbError, MB_OKCANCEL, IDCANCEL) = IDOK;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ResultCode: Integer;
begin
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent then
  begin
    if MsgBox(
      'Do you also want to delete Duckify settings, cached songs and covers, Soloist, and saved sign-in data? This cannot be undone.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DelTree(ExpandConstant('{userappdata}\duckify'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\duckify'), True, True, True);
      Exec(ExpandConstant('{sys}\cmdkey.exe'), '/delete:secrets.duckify', '',
        SW_HIDE, ewWaitUntilTerminated, ResultCode);
    end;
  end;
end;
