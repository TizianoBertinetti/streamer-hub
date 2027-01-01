; Instalador por usuario de Streamer Hub (no pide permisos de administrador). Lo llama tools/release.ps1:
;   ISCC /DVersion=0.1.0 /DCarpeta=<carpeta armada> /DSalida=<dist> tools\instalador.iss
#ifndef Version
  #error Falta /DVersion (lo pasa tools/release.ps1)
#endif

[Setup]
AppId={{6F1C3C2E-8B4A-4E0B-9C55-2D7A1F3B9E41}
AppName=Streamer Hub
AppVersion={#Version}
AppPublisher=Tiziano Bertinetti
AppPublisherURL=https://github.com/TizianoBertinetti/streamer-hub
AppSupportURL=https://github.com/TizianoBertinetti/streamer-hub/issues
VersionInfoVersion={#Version}
PrivilegesRequired=lowest
DefaultDirName={autopf}\Streamer Hub
DefaultGroupName=Streamer Hub
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputDir={#Salida}
OutputBaseFilename=StreamerHub-{#Version}-instalador
SetupIconFile=..\crates\app\icons\icon.ico
UninstallDisplayIcon={app}\streamer_hub.exe
LicenseFile={#Carpeta}\LICENSE-GPL-3.0.txt
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Code]
// Con la app abierta (o en la bandeja) sus archivos están en uso y quedarían sin borrar.
// El mutex lo crea la app (crates/app/src/win.rs).
function InitializeUninstall(): Boolean;
begin
  Result := True;
  while CheckForMutexes('StreamerHubRustAbierta') do
    if SuppressibleMsgBox('Streamer Hub está abierto. Cerralo (clic derecho en el ícono de la bandeja, Salir) y tocá Aceptar.', mbError, MB_OKCANCEL, IDCANCEL) <> IDOK then
    begin
      Result := False;
      Exit;
    end;
end;

// La configuración se queda salvo que la persona pida borrarla (en una desinstalación silenciosa, se queda).
// Los clips están en Videos y no se tocan.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Datos: String;
begin
  Datos := ExpandConstant('{userappdata}\Streamer Hub');
  if (CurUninstallStep = usPostUninstall) and DirExists(Datos) then
    if SuppressibleMsgBox('¿Borrar también tu configuración de Streamer Hub?' + #13#10 + #13#10 +
      'Incluye ajustes, cuentas conectadas, puntos y lo que la app bajó. Tus clips no se tocan.' + #13#10 +
      'Si conectaste la cuenta de Kick, desconectala antes desde la app.',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
      DelTree(Datos, True, True, True);
end;

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
; Todo lo que armó release.ps1: el exe, las licencias y, si estaba, motor-voz
Source: "{#Carpeta}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Streamer Hub"; Filename: "{app}\streamer_hub.exe"
Name: "{autodesktop}\Streamer Hub"; Filename: "{app}\streamer_hub.exe"; Tasks: desktopicon

[Registry]
; La app anota acá «abrir con Windows»: al desinstalar se borra. Los datos de %APPDATA%\Streamer Hub, solo si se pide (arriba)
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "StreamerHubRust"; Flags: dontcreatekey uninsdeletevalue

[Run]
Filename: "{app}\streamer_hub.exe"; Description: "{cm:LaunchProgram,Streamer Hub}"; Flags: nowait postinstall skipifsilent
