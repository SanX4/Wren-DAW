; Wren's Windows setup, for Inno Setup 6.6 or newer.
; Build it with installer\package.ps1, which passes the version and the folders.

#ifndef AppVersion
  #error Run installer\package.ps1 instead of compiling this file directly.
#endif

#define AppName "Wren"
; Never change this: it is how a newer setup finds and updates an older one.
#define AppGuid "CBFCEB07-B2F9-4A32-A298-A4930E734FED"
#define AppPublisher "SanX4"
#define AppUrl "https://github.com/SanX4/Wren-DAW"
#define AppExe "wren.exe"
#define ProjectType "Wren.Project"
#define Repo ".."
; Pass /DWizardLook="modern light" (or dark) to preview the other appearance.
#ifndef WizardLook
  #define WizardLook "modern dynamic"
#endif
#define SidePictures "images\wizard-202.png,images\wizard-269.png,images\wizard-336.png,images\wizard-430.png,images\wizard-534.png"
#define SmallPictures "images\wizard-small-58.png,images\wizard-small-77.png,images\wizard-small-97.png,images\wizard-small-124.png,images\wizard-small-159.png"

[Setup]
AppId={{{#AppGuid}}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppName} {#AppVersion}
AppPublisher={#AppPublisher}
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}/issues
AppUpdatesURL={#AppUrl}/releases
AppCopyright=Copyright (c) 2026 {#AppPublisher}. GPL-3.0-only.
VersionInfoVersion={#AppVersion}
VersionInfoCompany={#AppPublisher}
VersionInfoDescription={#AppName} Setup
VersionInfoProductName={#AppName}
VersionInfoProductVersion={#AppVersion}

; Installs for the current user without administrator rights. The first
; window offers to install for everyone instead.
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DefaultDirName={autopf}\{#AppName}
; Ask where to install every time, also when updating, with the folder used
; before filled in.
DisableDirPage=no
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0

; Look. "dynamic" follows the Windows light or dark setting. Dark mode has its
; own picture settings: without them it shows Inno Setup's default pictures.
WizardStyle={#WizardLook}
DisableWelcomePage=no
WizardImageFile={#SidePictures}
WizardImageFileDynamicDark={#SidePictures}
WizardImageBackColor=#14132a
WizardImageBackColorDynamicDark=#14132a
WizardSmallImageFile={#SmallPictures}
WizardSmallImageFileDynamicDark={#SmallPictures}
; Keeps the icon's rounded corners see-through.
WizardSmallImageBackColor=none
WizardSmallImageBackColorDynamicDark=none
SetupIconFile={#Repo}\crates\ld-app\assets\wren.ico
LicenseFile={#Repo}\LICENSE

UninstallDisplayName={#AppName}
UninstallDisplayIcon={app}\{#AppExe}
ChangesAssociations=yes
CloseApplications=yes

Compression=lzma2/ultra64
SolidCompression=yes
OutputDir={#OutputDir}
OutputBaseFilename={#AppName}-{#AppVersion}-windows-x64-setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Messages]
WelcomeLabel2=This will install [name/ver] on your computer.%n%nWren is a small, free multitrack studio and practice room for guitarists.%n%nClose Wren before you continue.
LicenseLabel3=Wren is free software under the GNU General Public License, version 3, shown below. It sets out your rights to use, share and change Wren, and it comes with no warranty.

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "associate"; Description: "Open .wren project files with Wren"; GroupDescription: "File types:"

[Files]
Source: "{#SourceDir}\wren.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\wren-cli.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\README.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; Comment: "Multitrack studio and practice room for guitarists"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Registry]
; HKA is the current user's or the whole computer's classes, to match the way
; Setup was run. Uninstalling removes what is added here.
Root: HKA; Subkey: "Software\Classes\.wren"; ValueType: string; ValueName: ""; ValueData: "{#ProjectType}"; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: associate
Root: HKA; Subkey: "Software\Classes\.wren\OpenWithProgids"; ValueType: string; ValueName: "{#ProjectType}"; ValueData: ""; Flags: uninsdeletevalue uninsdeletekeyifempty; Tasks: associate
Root: HKA; Subkey: "Software\Classes\{#ProjectType}"; ValueType: string; ValueName: ""; ValueData: "Wren project"; Flags: uninsdeletekey; Tasks: associate
Root: HKA; Subkey: "Software\Classes\{#ProjectType}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\{#ProjectType}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""; Tasks: associate

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent

[Code]
// When an update goes to another folder, the copy in the old one is uninstalled
// first, so that two are not left behind. Uninstalling removes only what Setup
// put there: settings and songs stay.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Key, OldFolder, Uninstaller: String;
  Code: Integer;
begin
  Result := '';
  Key := 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{{#AppGuid}}_is1';
  if RegQueryStringValue(HKA, Key, 'Inno Setup: App Path', OldFolder) and
     (CompareText(RemoveBackslashUnlessRoot(OldFolder), RemoveBackslashUnlessRoot(ExpandConstant('{app}'))) <> 0) and
     RegQueryStringValue(HKA, Key, 'UninstallString', Uninstaller) then
    Exec(RemoveQuotes(Uninstaller), '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;
