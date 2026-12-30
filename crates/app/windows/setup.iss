; The installer for Windows, made by `cargo run -p xtask -- windows-download` with Inno Setup 6.
; For one user, without a password. Designs and settings stay when it is taken away.

#define Name "Falkonda"
#define Home "https://github.com/falkonda/falkonda-ecad"

[Setup]
; Never change this: by it an older version is found and replaced.
AppId={{B6B0C3E4-52D7-4C0B-9C6E-6F1E3F0A7D21}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} ({#Build})
AppPublisher={#Name}
AppPublisherURL={#Home}
AppSupportURL={#Home}/issues
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
LicenseFile=..\..\..\LICENSE
SetupIconFile=falkonda.ico
UninstallDisplayIcon={app}\Falkonda.exe
UninstallDisplayName={#Name}
OutputBaseFilename=Falkonda-Setup
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
Compression=lzma2/max
SolidCompression=yes
; Both programs hold the same libraries. With room for a whole one, these are packed only once.
LZMADictionarySize=262144
LZMAUseSeparateProcess=yes
WizardStyle=modern
ChangesAssociations=yes
ChangesEnvironment=yes
CloseApplications=yes

[Tasks]
Name: desktop; Description: "Put an icon on the desktop"; Flags: unchecked
Name: files; Description: "Open KiCad files with {#Name} on a double click"; Flags: unchecked

[Files]
Source: "{#Programs}\ecad-app.exe"; DestDir: "{app}"; DestName: "Falkonda.exe"; Flags: ignoreversion
Source: "{#Programs}\ecad.exe"; DestDir: "{app}\bin"; Flags: ignoreversion
Source: "..\..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\..\NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[InstallDelete]
; What the Falkonda with the CAD in it has here and this one does not. While `cad-exchange.exe` is here, `InitializeSetup` asks.
Type: files; Name: "{app}\cad-exchange.exe"; Check: Replaces
Type: filesandordirs; Name: "{app}\licences"; Check: Replaces
; What that one fetched and kept to renew itself is not for this one.
Type: filesandordirs; Name: "{app}\next"; Check: Replaces
Type: filesandordirs; Name: "{app}\before"; Check: Replaces
Type: files; Name: "{app}\news.json"; Check: Replaces
Type: files; Name: "{app}\renewal*"; Check: Replaces

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\Falkonda.exe"; Comment: "Draw schematics, make circuit boards and try them out"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\Falkonda.exe"; Tasks: desktop

; In the list "Open with" always. KiCad keeps its files unless the user chose otherwise.
#define Kind(Ending, Words) \
  'Root: HKA; Subkey: "Software\Classes\Falkonda.' + Ending + '"; ValueType: string; ValueData: "' + Words + '"; Flags: uninsdeletekey' + NewLine + \
  'Root: HKA; Subkey: "Software\Classes\Falkonda.' + Ending + '\DefaultIcon"; ValueType: string; ValueData: "{app}\Falkonda.exe,0"' + NewLine + \
  'Root: HKA; Subkey: "Software\Classes\Falkonda.' + Ending + '\shell\open\command"; ValueType: string; ValueData: """{app}\Falkonda.exe"" ""%1"""' + NewLine + \
  'Root: HKA; Subkey: "Software\Classes\.' + Ending + '\OpenWithProgids"; ValueType: string; ValueName: "Falkonda.' + Ending + '"; ValueData: ""; Flags: uninsdeletevalue' + NewLine + \
  'Root: HKA; Subkey: "Software\Classes\.' + Ending + '"; ValueType: string; ValueData: "Falkonda.' + Ending + '"; Tasks: files; Flags: uninsclearvalue'

[Registry]
#emit Kind("kicad_pro", "KiCad project")
#emit Kind("kicad_sch", "KiCad schematic")
#emit Kind("kicad_pcb", "KiCad board")

[UninstallDelete]
; What the program keeps here to renew itself, see `ecad-renew`.
Type: filesandordirs; Name: "{app}\next"
Type: filesandordirs; Name: "{app}\before"
Type: filesandordirs; Name: "{app}\before.new"
Type: files; Name: "{app}\renewal*"
Type: files; Name: "{app}\news.json"
Type: files; Name: "{app}\*.old"
Type: files; Name: "{app}\bin\*.old"

[Run]
Filename: "{app}\Falkonda.exe"; Description: "Open {#Name}"; Flags: nowait postinstall skipifsilent
; The program has started this to renew itself, and wants to be opened again.
Filename: "{app}\Falkonda.exe"; Parameters: "{code:Design}"; Flags: nowait; Check: Reopens

[Code]
{ The command `ecad` works in every terminal once its folder is in the PATH of the user. }

const
  Settings = 'Environment';
  { So long the program has to end, in quarters of a second. }
  Patience = 120;
  Installed = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{B6B0C3E4-52D7-4C0B-9C6E-6F1E3F0A7D21}_is1';

var
  IsDone: Boolean;
  TakesOver: Boolean;

function Replaces: Boolean;
begin
  Result := TakesOver;
end;

{ The Falkonda with the CAD in it has the same place. It is only replaced if somebody wants that: never silently,
  unless `/ALONE=1` says so. }
function MayReplace: Boolean;
var
  Home: String;
begin
  Result := True;
  if not RegQueryStringValue(HKCU, Installed, 'Inno Setup: App Path', Home) then
    exit;
  TakesOver := FileExists(AddBackslash(Home) + 'cad-exchange.exe');
  if TakesOver and (ExpandConstant('{param:ALONE|0}') <> '1') then
    Result := SuppressibleMsgBox('The Falkonda on this PC has circuit boards and 3D parts in one.' + #13#10 +
      'This one is for circuit boards alone and would take its place.' + #13#10#13#10 +
      'Do you want that? Your designs stay either way.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES;
end;

function Reopens: Boolean;
begin
  Result := ExpandConstant('{param:REOPEN|0}') = '1';
end;

{ The design that was open, as an argument. }
function Design(Param: String): String;
begin
  Result := ExpandConstant('{param:OPEN|}');
  if Result <> '' then
    Result := '"' + Result + '"';
end;

{ A program that runs cannot be written to. }
function IsFree(Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := True;
  if not FileExists(Path) then
    exit;
  try
    Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive);
    Stream.Free;
  except
    Result := False;
  end;
end;

{ The program and the command that asked for this are still about to end. }
function InitializeSetup: Boolean;
var
  Own: String;
  I: Integer;
begin
  Result := MayReplace;
  Own := ExpandConstant('{param:RENEW|}');
  if (Own = '') or not Result then
    exit;
  for I := 1 to Patience do
  begin
    if IsFree(Own) and IsFree(ExtractFilePath(Own) + 'bin\ecad.exe') then
      exit;
    Sleep(250);
  end;
end;

{ Nobody should stand without the program because a new version could not be put in place. }
procedure DeinitializeSetup;
var
  Own: String;
  Code: Integer;
begin
  Own := ExpandConstant('{param:RENEW|}');
  if (Own <> '') and Reopens and not IsDone and FileExists(Own) then
    Exec(Own, Design(''), '', SW_SHOW, ewNoWait, Code);
end;

function Folder: String;
begin
  Result := ExpandConstant('{app}\bin');
end;

procedure CurStepChanged(Step: TSetupStep);
var
  Path: String;
begin
  if Step = ssDone then
    IsDone := True;
  if Step <> ssPostInstall then
    exit;
  if not RegQueryStringValue(HKCU, Settings, 'Path', Path) then
    Path := '';
  if Pos(';' + Lowercase(Folder) + ';', ';' + Lowercase(Path) + ';') > 0 then
    exit;
  if (Path <> '') and (Path[Length(Path)] <> ';') then
    Path := Path + ';';
  RegWriteExpandStringValue(HKCU, Settings, 'Path', Path + Folder);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Path: String;
  At: Integer;
begin
  if Step <> usUninstall then
    exit;
  if not RegQueryStringValue(HKCU, Settings, 'Path', Path) then
    exit;
  At := Pos(';' + Lowercase(Folder) + ';', ';' + Lowercase(Path) + ';');
  if At = 0 then
    exit;
  Delete(Path, At, Length(Folder) + 1);
  { It was the last one. }
  if (At > 1) and (At > Length(Path)) then
    Delete(Path, Length(Path), 1);
  RegWriteExpandStringValue(HKCU, Settings, 'Path', Path);
end;
