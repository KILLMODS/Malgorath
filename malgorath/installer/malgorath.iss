; Мастер установки Malgorath v3.3 для Inno Setup 6+
#define MyAppName "Malgorath"
#define MyAppVersion "3.3.0"
#define MyAppPublisher "Malgorath Contributors"
#define MyAppExeName "malgo-raf.exe"

[Setup]
AppId={{8F1C9A20-4B3E-4E89-9A01-7C6D4E5A3000}
AppName={#MyAppName} v{#MyAppVersion}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={localappdata}\Malgorath
DefaultGroupName={#MyAppName} v{#MyAppVersion}
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
OutputDir=output
OutputBaseFilename=Malgorath-Setup-{#MyAppVersion}
SetupIconFile=..\assets\malgorath.ico
UninstallDisplayIcon={app}\assets\malgorath.ico
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ChangesEnvironment=yes
ChangesAssociations=yes

[Languages]
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"

[Types]
Name: "full"; Description: "Полная установка (рекомендуется)"
Name: "compact"; Description: "Минимальная установка (только компилятор и VM)"
Name: "custom"; Description: "Выборочная установка"; Flags: iscustom

[Components]
Name: "compiler"; Description: "Компилятор malgo-raf, CLI mlg и стандартные библиотеки"; Types: full compact custom; Flags: fixed
Name: "lsp"; Description: "Языковой сервер malgorath-lsp (автодополнение и диагностика)"; Types: full custom
Name: "ide"; Description: "Расширения и шаблоны IDE (VS Code, Visual Studio, Sublime, Vim, Notepad++)"; Types: full custom
Name: "examples"; Description: "Примеры программ и учебные проекты"; Types: full custom
Name: "docs"; Description: "Спецификация SPEC.md и самоучитель MANUAL_RU.md"; Types: full custom

[Tasks]
Name: "addtopath"; Description: "Добавить каталог bin в переменную PATH пользователя"; GroupDescription: "Интеграция с системой:"
Name: "associate"; Description: "Связать файлы .mlg с иконкой Malgorath и добавить пункт меню «Запустить Malgorath»"; GroupDescription: "Интеграция с системой:"

[Files]
Source: "..\VERSION"; DestDir: "{app}"; Components: compiler; Flags: ignoreversion
Source: "..\target\release\malgo-raf.exe"; DestDir: "{app}\bin"; Components: compiler; Flags: ignoreversion
Source: "..\target\release\mlg.exe"; DestDir: "{app}\bin"; Components: compiler; Flags: ignoreversion
Source: "..\target\release\malgorath-lsp.exe"; DestDir: "{app}\bin"; Components: lsp; Flags: ignoreversion
Source: "..\assets\*"; DestDir: "{app}\assets"; Components: compiler; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\libraries\*"; DestDir: "{app}\libraries"; Components: compiler; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\ide\*"; DestDir: "{app}\ide"; Components: ide; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\examples\*"; DestDir: "{app}\examples"; Components: examples; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\docs\*"; DestDir: "{app}\docs"; Components: docs; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\README.md"; DestDir: "{app}"; Components: compiler; Flags: ignoreversion
Source: "..\CHANGELOG.md"; DestDir: "{app}"; Components: compiler; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; Components: compiler; Flags: ignoreversion

[Registry]
Root: HKA; Subkey: "Software\Classes\.mlg"; ValueType: string; ValueName: ""; ValueData: "Malgorath.SourceFile"; Tasks: associate; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mlg"; ValueType: string; ValueName: "Content Type"; ValueData: "text/plain"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Malgorath.SourceFile"; ValueType: string; ValueName: ""; ValueData: "Исходный код Malgorath v{#MyAppVersion}"; Tasks: associate; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Malgorath.SourceFile\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\assets\malgorath.ico"",0"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Malgorath.SourceFile\shell\open"; ValueType: string; ValueName: ""; ValueData: "Открыть с помощью Malgorath"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Malgorath.SourceFile\shell\open\command"; ValueType: string; ValueName: ""; ValueData: "cmd.exe /k """"{app}\bin\malgo-raf.exe"" ""%1"""""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Malgorath.SourceFile\shell\RunMalgorath"; ValueType: string; ValueName: ""; ValueData: "Запустить Malgorath"; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Malgorath.SourceFile\shell\RunMalgorath"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\assets\malgorath.ico"""; Tasks: associate
Root: HKA; Subkey: "Software\Classes\Malgorath.SourceFile\shell\RunMalgorath\command"; ValueType: string; ValueName: ""; ValueData: "cmd.exe /k """"{app}\bin\malgo-raf.exe"" ""%1"""""; Tasks: associate

[Icons]
Name: "{group}\Самодиагностика Malgorath (--doctor)"; Filename: "{app}\bin\malgo-raf.exe"; Parameters: "--doctor"; IconFilename: "{app}\assets\malgorath.ico"
Name: "{group}\Методичка (MANUAL_RU.md)"; Filename: "{app}\docs\MANUAL_RU.md"; Components: docs
Name: "{group}\Удалить Malgorath"; Filename: "{uninstallexe}"

[Code]
procedure AddDirToPath(Dir: string);
var
  OldPath: string;
begin
  if not RegQueryStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OldPath) then
    OldPath := '';
  if Pos(';' + UpperCase(Dir) + ';', ';' + UpperCase(OldPath) + ';') = 0 then
  begin
    if OldPath <> '' then
      OldPath := Dir + ';' + OldPath
    else
      OldPath := Dir;
    RegWriteExpandStringValue(HKEY_CURRENT_USER, 'Environment', 'Path', OldPath);
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then
    AddDirToPath(ExpandConstant('{app}\bin'));
end;

[Run]
Filename: "cmd.exe"; Parameters: "/k """"{app}\bin\malgo-raf.exe"" --doctor"""; Description: "Проверить установку Malgorath (--doctor)"; Flags: postinstall nowait skipifsilent unchecked
