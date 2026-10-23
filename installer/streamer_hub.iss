; Instalador de Streamer Hub (Inno Setup 6). No se compila a mano: lo arma tools/armar_instalador.py,
; que prepara SourceDir (código + backend\node_modules) y pasa la versión.
;
; No trae Python ni Node.js: los instala el usuario (installer\antes_de_instalar.txt). Al instalar se
; crea {app}\.venv con el Python de la PC y se instalan ahí las versiones de requirements-lock.txt.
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
InfoBeforeFile=antes_de_instalar.txt
; Si la app está abierta, la cierra antes de reemplazar archivos (Restart Manager)
CloseApplications=yes
RestartApplications=no
UninstallDisplayName=Streamer Hub

[Languages]
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "Crear un acceso en el escritorio"; GroupDescription: "Accesos:"
Name: "ffmpeg"; Description: "Instalar ffmpeg con winget (lo usa el Clipper para cortar y exportar)"; GroupDescription: "Opcional:"; Flags: unchecked

[Files]
; Todo lo preparado, salvo la configuración en blanco (va aparte para no pisar la del usuario)
Source: "{#SourceDir}\*"; DestDir: "{app}"; Excludes: "backend\config.default.json"; Flags: recursesubdirs createallsubdirs ignoreversion
Source: "{#SourceDir}\backend\config.default.json"; DestDir: "{app}\backend"; DestName: "config.json"; Flags: onlyifdoesntexist uninsneveruninstall
Source: "antes_de_instalar.txt"; DestDir: "{app}"; DestName: "LEEME.txt"; Flags: ignoreversion

[InstallDelete]
; Al actualizar, los paquetes de Node viejos se reemplazan enteros (no quedan restos)
Type: filesandordirs; Name: "{app}\backend\node_modules"
Type: filesandordirs; Name: "{app}\app\__pycache__"

[Icons]
Name: "{group}\Streamer Hub"; Filename: "{app}\.venv\Scripts\pythonw.exe"; Parameters: """{app}\streamer_hub.pyw"""; WorkingDir: "{app}"; Comment: "Herramientas de stream de Uplifto"
Name: "{group}\Leeme"; Filename: "{app}\LEEME.txt"
Name: "{autodesktop}\Streamer Hub"; Filename: "{app}\.venv\Scripts\pythonw.exe"; Parameters: """{app}\streamer_hub.pyw"""; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{cmd}"; Parameters: "/c winget install -e --id Gyan.FFmpeg --accept-source-agreements --accept-package-agreements"; StatusMsg: "Instalando ffmpeg..."; Tasks: ffmpeg; Flags: runhidden waituntilterminated
Filename: "{app}\.venv\Scripts\pythonw.exe"; Parameters: """{app}\streamer_hub.pyw"""; WorkingDir: "{app}"; Description: "Abrir Streamer Hub"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Lo que se genera al instalar y usar la app y no es del usuario: el entorno de Python, cachés, el PID
Type: filesandordirs; Name: "{app}\.venv"
Type: filesandordirs; Name: "{app}\backend\node_modules"
Type: filesandordirs; Name: "{app}\app\__pycache__"
Type: files; Name: "{app}\backend\.server.pid"
Type: files; Name: "{app}\instalacion.log"
; Los ajustes, cuentas, clips y registros quedan en la carpeta: se borran a mano si se quiere

[Code]
var
  PythonCmd: String;

{ Corre un comando en una consola oculta y devuelve si salió con código 0 }
function RunHidden(const Params: String): Boolean;
var
  Code: Integer;
begin
  Result := Exec(ExpandConstant('{cmd}'), '/c ' + Params, '', SW_HIDE, ewWaitUntilTerminated, Code) and (Code = 0);
end;

{ El lanzador "py" (viene con el instalador de python.org) o, si no está, "python" del PATH.
  Se pide 3.10 o más nuevo; el "python" falso de la Microsoft Store no pasa esta prueba. }
function FindPython(): String;
begin
  Result := '';
  if RunHidden('py -3 -c "import sys; sys.exit(sys.version_info < (3, 10))"') then
    Result := 'py -3'
  else if RunHidden('python -c "import sys; sys.exit(sys.version_info < (3, 10))"') then
    Result := 'python';
end;

function InitializeSetup(): Boolean;
begin
  Result := True;
  PythonCmd := FindPython();
  if PythonCmd = '' then
  begin
    SuppressibleMsgBox('Falta Python 3.10 o más nuevo.' + #13#10#13#10 +
      'Bajalo de https://www.python.org/downloads/ (al instalarlo, marcá "Add python.exe to PATH") ' +
      'y volvé a abrir este instalador.', mbError, MB_OK, IDOK);
    Result := False;
    Exit;
  end;
  if not RunHidden('node --version') then
    if SuppressibleMsgBox('No se encontró Node.js. Sin él no arranca el servidor local (chat, alertas y ' +
      'fuentes de OBS).' + #13#10#13#10 + 'Bajalo de https://nodejs.org (versión LTS). ¿Seguir igual ' +
      'e instalarlo después?', mbConfirmation, MB_YESNO, IDYES) = IDNO then
      Result := False;
end;

// Arma .venv en la carpeta de la app con el Python de la PC e instala las versiones fijadas. Al actualizar se reusa.
procedure CurStepChanged(CurStep: TSetupStep);
var
  App, Log: String;
begin
  if CurStep <> ssPostInstall then
    Exit;
  App := ExpandConstant('{app}');
  Log := '"' + App + '\instalacion.log"';
  WizardForm.StatusLabel.Caption := 'Instalando lo que usa la app (puede tardar unos minutos)...';
  if not FileExists(App + '\.venv\Scripts\python.exe') then
    if not RunHidden(PythonCmd + ' -m venv "' + App + '\.venv" > ' + Log + ' 2>&1') then
    begin
      SuppressibleMsgBox('No se pudo crear el entorno de Python. El detalle quedó en ' + Log + '.',
        mbError, MB_OK, IDOK);
      Exit;
    end;
  if not RunHidden('""' + App + '\.venv\Scripts\python.exe" -m pip install --require-hashes --disable-pip-version-check ' +
    '--no-warn-script-location -r "' + App + '\requirements-lock.txt" >> ' + Log + ' 2>&1"') then
    SuppressibleMsgBox('No se pudieron instalar las dependencias de Python (hace falta internet). ' +
      'Volvé a correr el instalador; el detalle quedó en ' + Log + '.', mbError, MB_OK, IDOK);
end;
