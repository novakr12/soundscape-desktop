#ifndef AppVersion
  #define AppVersion "0.1.10"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\windows\soundscape-native"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist\windows"
#endif

[Setup]
AppId={{B4E7A21D-9F3C-48A6-A51E-6D92C10B7F34}
AppName=Soundscape Native
AppVersion={#AppVersion}
AppPublisher=novakr12
AppPublisherURL=https://github.com/novakr12/soundscape-desktop
DefaultDirName={autopf}\Soundscape Native
DefaultGroupName=Soundscape Native
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
AppMutex=Local\io.github.novakr12.SoundscapeNative
CloseApplications=force
SetupIconFile=..\icons\icon.ico
UninstallDisplayIcon={app}\soundscape-native.exe
OutputDir={#OutputDir}
OutputBaseFilename=soundscape-native-{#AppVersion}-x86_64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Soundscape Native"; Filename: "{app}\soundscape-native.exe"; AppUserModelID: "io.github.novakr12.SoundscapeNative"
Name: "{autodesktop}\Soundscape Native"; Filename: "{app}\soundscape-native.exe"; Tasks: desktopicon; AppUserModelID: "io.github.novakr12.SoundscapeNative"

[Run]
Filename: "{app}\soundscape-native.exe"; Description: "Launch Soundscape Native"; Flags: nowait postinstall skipifsilent
Filename: "{app}\soundscape-native.exe"; Flags: nowait; Check: ShouldRelaunch

[Code]
function ShouldRelaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
