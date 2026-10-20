; Instalador de Streamer Hub (Inno Setup 6). No se compila a mano: lo arma tools/armar_instalador.py,
; que prepara SourceDir (código + runtime\python + runtime\node + backend\node_modules) y pasa la versión.
;
; Se instala por usuario (sin pedir administrador) en %LocalAppData%\Programs\Streamer Hub: la app
; guarda sus ajustes y registros en su propia carpeta, que tiene que poder escribirse.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\build\Streamer Hub"
#endif

[Setup]
AppId={{7FB1225C-8B7D-45CE-AAB9-AB4AB53BD21F}
AppName=Streamer Hub
AppVersion={#AppVersion}
AppVerName=Streamer Hub {#AppVersion}
AppPublisher=Uplifto
DefaultDirName={localappdata}\Programs\Streamer Hub
DefaultGroupName=Streamer Hub
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
OutputBaseFilename=Streamer Hub {#AppVersion} - Instalar
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Si la app está abierta, la cierra antes de reemplazar archivos (Restart Manager)
CloseApplications=yes
RestartApplications=no
UninstallDisplayName=Streamer Hub
UninstallDisplayIcon={app}\runtime\python\pythonw.exe

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "Crear un acceso en el escritorio"; GroupDescription: "Accesos:"
Name: "ffmpeg"; Description: "Instalar ffmpeg con winget (lo usa el Clipper para cortar y exportar)"; GroupDescription: "Opcional:"; Flags: unchecked

[Files]
; Todo lo preparado, salvo la configuración en blanco (va aparte para no pisar la del usuario)
Source: "{#SourceDir}\*"; DestDir: "{app}"; Excludes: "backend\config.default.json"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "{#SourceDir}\backend\config.default.json"; DestDir: "{app}\backend"; DestName: "config.json"; Flags: onlyifdoesntexist uninsneveruninstall

[InstallDelete]
; Al actualizar, el Python y los paquetes de Node viejos se reemplazan enteros (no quedan restos)
Type: filesandordirs; Name: "{app}\runtime"
Type: filesandordirs; Name: "{app}\backend\node_modules"
Type: filesandordirs; Name: "{app}\app\__pycache__"

[Icons]
Name: "{group}\Streamer Hub"; Filename: "{app}\runtime\python\pythonw.exe"; Parameters: """{app}\streamer_hub.pyw"""; WorkingDir: "{app}"; Comment: "Herramientas de stream de Uplifto"
Name: "{autodesktop}\Streamer Hub"; Filename: "{app}\runtime\python\pythonw.exe"; Parameters: """{app}\streamer_hub.pyw"""; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{cmd}"; Parameters: "/c winget install -e --id Gyan.FFmpeg --accept-source-agreements --accept-package-agreements"; StatusMsg: "Instalando ffmpeg..."; Tasks: ffmpeg; Flags: runhidden waituntilterminated
Filename: "{app}\runtime\python\pythonw.exe"; Parameters: """{app}\streamer_hub.pyw"""; WorkingDir: "{app}"; Description: "Abrir Streamer Hub"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Lo que se genera al usar la app y no es del usuario: extras instalados con pip, cachés, el PID del servidor
Type: filesandordirs; Name: "{app}\runtime"
Type: filesandordirs; Name: "{app}\backend\node_modules"
Type: filesandordirs; Name: "{app}\app\__pycache__"
Type: files; Name: "{app}\backend\.server.pid"
; Los ajustes, cuentas, clips y registros quedan en la carpeta: se borran a mano si se quiere
