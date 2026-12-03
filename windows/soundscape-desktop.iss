#ifndef AppVersion
  #define AppVersion "0.0.6"
#endif
#ifndef SourceDir
  #define SourceDir "..\dist\windows\soundscape-desktop"
#endif
#ifndef OutputDir
  #define OutputDir "..\dist\windows"
#endif

[Setup]
AppId={{8C9B5D6E-4D7A-4F6B-9E3A-1D2C3B4A5E6F}
AppName=Soundscape Desktop
AppVersion={#AppVersion}
AppPublisher=novakr12
AppPublisherURL=https://github.com/novakr12/soundscape-desktop
DefaultDirName={autopf}\Soundscape
DefaultGroupName=Soundscape Desktop
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
AppMutex=Local\io.github.novakr12.SoundscapeDesktop,Local\io.github.novakr12.SoundscapeNative
CloseApplications=force
SetupIconFile=..\icons\icon.ico
UninstallDisplayIcon={app}\soundscape-desktop.exe
OutputDir={#OutputDir}
OutputBaseFilename=soundscape-desktop-{#AppVersion}-x86_64-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Soundscape Desktop"; Filename: "{app}\soundscape-desktop.exe"; AppUserModelID: "io.github.novakr12.SoundscapeDesktop"
Name: "{autoprograms}\Soundscape Native"; Filename: "{app}\soundscape-native.exe"; AppUserModelID: "io.github.novakr12.SoundscapeNative"
Name: "{autodesktop}\Soundscape Desktop"; Filename: "{app}\soundscape-desktop.exe"; Tasks: desktopicon; AppUserModelID: "io.github.novakr12.SoundscapeDesktop"
Name: "{autodesktop}\Soundscape Native"; Filename: "{app}\soundscape-native.exe"; Tasks: desktopicon; AppUserModelID: "io.github.novakr12.SoundscapeNative"

[Run]
Filename: "{app}\soundscape-desktop.exe"; Description: "Launch Soundscape Desktop"; Flags: nowait postinstall skipifsilent
Filename: "{app}\soundscape-desktop.exe"; Flags: nowait; Check: ShouldRelaunch

[UninstallDelete]
Type: filesandordirs; Name: "{localappdata}\io.github.novakr12.SoundscapeDesktop\updates"

[Code]
function ShouldRelaunch: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:RELAUNCH|0}') = '1');
end;
