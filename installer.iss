[Setup]
AppName=Halo
AppVersion=0.1.2
AppPublisher=kaioken-glitch
DefaultDirName={localappdata}\Programs\Halo
DefaultGroupName=Halo
UninstallDisplayIcon={app}\halo.exe
SetupIconFile=assets\halo.ico
Compression=lzma2/ultra64
SolidCompression=yes
OutputDir=release
OutputBaseFilename=Halo-Setup-0.1.2
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop icon"; GroupDescription: "Additional icons:"; Flags: unchecked

[Files]
Source: "release\Halo\halo.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "release\Halo\lb-server.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "release\Halo\yt-dlp.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "release\Halo\deno.exe"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "release\Halo\.env"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\Halo"; Filename: "{app}\halo.exe"
Name: "{autodesktop}\Halo"; Filename: "{app}\halo.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\halo.exe"; Description: "Launch Halo"; Flags: nowait postinstall