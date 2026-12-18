; RuSteam installer script (Inno Setup 6).
; Build with scripts\dist.ps1, or: ISCC /DAppVersion=0.1.0 /DSourceDir=<staging dir> /DOutputDirectory=<out dir> installer\rusteam.iss
; Installs per user (no administrator rights needed) and never touches Steam's own files.

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\target\dist-staging"
#endif
#ifndef OutputDirectory
  #define OutputDirectory ".."
#endif

[Setup]
AppId={{6F0D1E52-4B6B-4C3E-9B52-7A0E5D1C2A11}
AppName=RuSteam
AppVersion={#AppVersion}
AppPublisher=RuSteam contributors
AppPublisherURL=https://github.com/RuSteamDev/RuSteam
AppSupportURL=https://github.com/RuSteamDev/RuSteam/issues
AppUpdatesURL=https://github.com/RuSteamDev/RuSteam/releases
DefaultDirName={autopf}\RuSteam
DefaultGroupName=RuSteam
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir={#OutputDirectory}
OutputBaseFilename=RuSteam-{#AppVersion}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
UninstallDisplayName=RuSteam
UninstallDisplayIcon={app}\rusteam.exe
CloseApplications=force
RestartApplications=no
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
LicenseFile={#SourceDir}\LICENSE-MIT
ShowLanguageDialog=auto
#ifdef SignEnabled
SignTool=rusteamsign
SignedUninstaller=yes
#endif

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[CustomMessages]
en.TaskAutostart=Start RuSteam with Windows
en.TaskGroupStartup=Startup:
en.TaskDesktopIcon=Create a desktop shortcut
en.RunNow=Start RuSteam now
en.UninstallShortcut=Uninstall RuSteam
en.AskRemoveData=Also delete your RuSteam settings, themes and cache?%n%nChoose No to keep them in case you reinstall later.
tr.TaskAutostart=RuSteam'i Windows ile başlat
tr.TaskGroupStartup=Başlangıç:
tr.TaskDesktopIcon=Masaüstü kısayolu oluştur
tr.RunNow=RuSteam'i şimdi başlat
tr.UninstallShortcut=RuSteam'i kaldır
tr.AskRemoveData=RuSteam ayarların, temaların ve önbellek de silinsin mi?%n%nSonradan yeniden kurarsan kalmaları için Hayır'ı seç.
ru.TaskAutostart=Запускать RuSteam вместе с Windows
ru.TaskGroupStartup=Автозапуск:
ru.TaskDesktopIcon=Создать ярлык на рабочем столе
ru.RunNow=Запустить RuSteam сейчас
ru.UninstallShortcut=Удалить RuSteam
ru.AskRemoveData=Удалить также настройки, темы и кэш RuSteam?%n%nВыберите «Нет», чтобы сохранить их на случай повторной установки.
fr.TaskAutostart=Démarrer RuSteam avec Windows
fr.TaskGroupStartup=Démarrage :
fr.TaskDesktopIcon=Créer un raccourci sur le bureau
fr.RunNow=Lancer RuSteam maintenant
fr.UninstallShortcut=Désinstaller RuSteam
fr.AskRemoveData=Supprimer aussi vos paramètres, thèmes et cache RuSteam ?%n%nChoisissez Non pour les conserver si vous réinstallez plus tard.
es.TaskAutostart=Iniciar RuSteam con Windows
es.TaskGroupStartup=Inicio:
es.TaskDesktopIcon=Crear un acceso directo en el escritorio
es.RunNow=Iniciar RuSteam ahora
es.UninstallShortcut=Desinstalar RuSteam
es.AskRemoveData=¿Eliminar también tus ajustes, temas y caché de RuSteam?%n%nElige No para conservarlos por si lo reinstalas más adelante.
pt.TaskAutostart=Iniciar o RuSteam com o Windows
pt.TaskGroupStartup=Inicialização:
pt.TaskDesktopIcon=Criar um atalho na área de trabalho
pt.RunNow=Iniciar o RuSteam agora
pt.UninstallShortcut=Desinstalar o RuSteam
pt.AskRemoveData=Excluir também suas configurações, temas e cache do RuSteam?%n%nEscolha Não para mantê-los caso reinstale mais tarde.

[Tasks]
Name: "autostart"; Description: "{cm:TaskAutostart}"; GroupDescription: "{cm:TaskGroupStartup}"
Name: "desktopicon"; Description: "{cm:TaskDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\rusteam.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\rusteam-core.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\themes\*"; DestDir: "{app}\themes"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\CREDITS.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\RuSteam"; Filename: "{app}\rusteam.exe"
Name: "{group}\{cm:UninstallShortcut}"; Filename: "{uninstallexe}"
Name: "{userdesktop}\RuSteam"; Filename: "{app}\rusteam.exe"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "RuSteam"; ValueData: """{app}\rusteam.exe"""; Tasks: autostart; Flags: uninsdeletevalue

[Run]
Filename: "{app}\rusteam.exe"; Description: "{cm:RunNow}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
; Reverts everything RuSteam changed: removes the interface it injected into Steam, unfreezes frozen games,
; deletes the "Series: ..." collections it created, removes the "start with Windows" entry and removes the
; debug flag file only if RuSteam created it. A flag file you created yourself is never touched.
Filename: "{app}\rusteam-core.exe"; Parameters: "cleanup"; Flags: runhidden waituntilterminated; RunOnceId: "RuSteamCleanup"

[UninstallDelete]
Type: filesandordirs; Name: "{app}\themes"

[Code]
function InitializeUninstall(): Boolean;
var
  ResultCode: Integer;
begin
  { Stop the running app first so it cannot re-inject while the cleanup runs, and so no process keeps the
    installed files locked. Both executables are stopped: rusteam.exe is the background app, and a
    rusteam-core.exe started by hand would also hold its file open. }
  Exec('taskkill.exe', '/IM rusteam.exe /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Exec('taskkill.exe', '/IM rusteam-core.exe /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
  begin
    if not UninstallSilent then
      if MsgBox(CustomMessage('AskRemoveData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
        DelTree(ExpandConstant('{userappdata}\rusteam'), True, True, True);
  end;
end;
