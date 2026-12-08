; Instalador de Windows (Inno Setup 6) de Mover paginas Cortadas 2027.
;
; La version NO se escribe aqui: la inyecta build_instalador.ps1 desde
; Cargo.toml (fuente unica de verdad):
;     iscc /DAppVersion=2.0.0 "/DAppTitle=Mover paginas Cortadas 2027 2.0.0" ^
;          /DOutputName=Mover_Paginas_Cortadas_2027_2.0.0_Win_x64_Installer installer.iss
;
; Requiere "Mover paginas Cortadas 2027.exe" en la raiz
; (build.ps1 / cargo build --release).
;
; AppId fijo: permite actualizar sobre la version anterior y que el
; desinstalador sea el mismo entre versiones. NO cambiar.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef AppTitle
  #define AppTitle "Mover paginas Cortadas 2027"
#endif
#ifndef OutputName
  #define OutputName "Mover_Paginas_Cortadas_2027_Win_x64_Installer"
#endif

#define AppName "Mover paginas Cortadas 2027"
#define AppExe "Mover paginas Cortadas 2027.exe"

[Setup]
AppId={{ADB379C3-B40C-4BFE-8BC0-FF58ED0053DE}
AppName={#AppName}
AppVersion={#AppVersion}
AppVerName={#AppTitle}
AppPublisher=JAPR
DefaultDirName={autopf}\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
OutputDir=dist-installers
OutputBaseFilename={#OutputName}
SetupIconFile=icono.ico
UninstallDisplayIcon={app}\{#AppExe}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Instala en C:\Archivos de programa (pide permisos de administrador).
PrivilegesRequired=admin
ArchitecturesAllowed=x64os
ArchitecturesInstallIn64BitMode=x64os
; La app no guarda preferencias; el resultado (_movido.pdf) se escribe en
; la MISMA carpeta que el PDF original. Cierra la app si estuviera abierta.
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "Mover paginas Cortadas 2027.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\{#AppExe}"
; Alias en el Escritorio (marcado por defecto en la pantalla de tareas).
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
