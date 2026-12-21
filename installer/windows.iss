#define AppName "MarkdownConverter"
#ifndef AppVersion
#define AppVersion "0.1.0"
#endif
#define AppPublisher "MarkdownConverter contributors"
#define AppExeName "MarkdownConverter.exe"

[Setup]
AppId={{8E29C8B4-0D8B-4C13-B04B-2F0848C81F9A}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher={#AppPublisher}
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
UninstallDisplayIcon={app}\{#AppExeName}
OutputDir=..\dist
OutputBaseFilename=MarkdownConverter-Setup
SetupIconFile=..\app_icon.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
LicenseFile=..\LICENSE

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Files]
Source: "..\dist\MarkdownConverter\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\MarkdownConverter"; Filename: "{app}\{#AppExeName}"
Name: "{autodesktop}\MarkdownConverter"; Filename: "{app}\{#AppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExeName}"; Description: "Launch MarkdownConverter"; Flags: postinstall nowait skipifsilent
