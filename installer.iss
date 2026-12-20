[Setup]
SetupIconFile=assets\icons\logo-white.ico
AppName=Halo
AppVersion=0.1.0
DefaultDirName={autopf}\Halo
DefaultGroupName=Halo
OutputBaseFilename=HaloSetup-0.1.0-x64
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Files]
Source: "target\release\halo.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "target\release\lb-server.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Halo"; Filename: "{app}\halo.exe"; WorkingDir: "{app}"
Name: "{autodesktop}\Halo"; Filename: "{app}\halo.exe"; WorkingDir: "{app}"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"

[Run]
Filename: "{app}\halo.exe"; Description: "Launch Halo"; Flags: nowait postinstall skipifsilent

[Code]
var
  ServerPage: TInputQueryWizardPage;

procedure InitializeWizard;
begin
  ServerPage := CreateInputQueryPage(
    wpSelectDir,
    'Server Configuration',
    'Where should Halo connect for music and accounts?',
    'Enter your lb-server URL (or keep localhost for local testing).'
  );
  ServerPage.Add('Server URL (HALO_SERVER):', False);
  ServerPage.Values[0] := 'http://127.0.0.1:3001';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  CfgPath: String;
begin
  if CurStep = ssPostInstall then
  begin
    CfgPath := ExpandConstant('{app}\halo-server.txt');
    SaveStringToFile(CfgPath, Trim(ServerPage.Values[0]) + #13#10, False);
  end;
end;
