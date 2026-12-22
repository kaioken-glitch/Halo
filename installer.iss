[Setup]
AppName=Halo
AppVersion=0.1.3
AppPublisher=kaioken-glitch
DefaultDirName={localappdata}\Programs\Halo
DefaultGroupName=Halo
UninstallDisplayIcon={app}\halo.exe
SetupIconFile=assets\halo.ico
Compression=lzma2/ultra64
SolidCompression=yes
OutputDir=release
OutputBaseFilename=Halo-Setup-0.1.3
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
DisableWelcomePage=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop icon"; GroupDescription: "Additional icons:"

[InstallDelete]
; The server is hosted now, so remove the local one that older versions installed.
Type: files; Name: "{app}\lb-server.exe"
Type: files; Name: "{app}\yt-dlp.exe"
Type: files; Name: "{app}\deno.exe"

[Files]
Source: "release\Halo\halo.exe"; DestDir: "{app}"; Flags: ignoreversion
; Public settings only. Never put DATABASE_URL or the JWT secret in this file.
Source: "release\Halo\.env"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Halo"; Filename: "{app}\halo.exe"
Name: "{autodesktop}\Halo"; Filename: "{app}\halo.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\halo.exe"; Description: "Launch Halo"; Flags: nowait postinstall
