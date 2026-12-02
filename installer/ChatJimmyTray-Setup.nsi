; ChatJimmy Tray — per-user NSIS installer
; Installs chatjimmy-tray.exe for the current user only (no admin rights).
; The uninstaller deliberately PRESERVES the data\ folder next to the exe
; (config.toml / history.json are user data).

Unicode true
SetCompressor /SOLID lzma

!include "nsDialogs.nsh"

!ifndef VERSION
  !define VERSION "0.2.0"
!endif

; App icon for the installer AND uninstaller executables themselves.
; Pass /DICON_SRC=<full path to icon.ico> at build time if needed.
!ifndef ICON_SRC
  !define ICON_SRC "..\assets\icon.ico"
!endif
Icon "${ICON_SRC}"
UninstallIcon "${ICON_SRC}"

; Source exe: pass /DEXE_SRC=<full path to chatjimmy-tray.exe> at build time.
; Default matches the Windows/MSVC release route used by scripts/build-release.ps1.
!ifndef EXE_SRC
  !define EXE_SRC "..\target\x86_64-pc-windows-msvc\release\chatjimmy-tray.exe"
!endif

; Output installer: pass /DOUT_FILE=<full path> at build time if needed.
!ifndef OUT_FILE
  !define OUT_FILE "..\dist\ChatJimmyTray-v${VERSION}-x64-Setup.exe"
!endif

Name "ChatJimmy Tray"
Caption "ChatJimmy Tray ${VERSION} Setup"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\ChatJimmyTray"
RequestExecutionLevel user
ShowInstDetails show
ShowUninstDetails show

VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "ChatJimmy Tray"
VIAddVersionKey "FileDescription" "ChatJimmy Tray Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

; Startup-options page state (checkbox handles + 0/1 results).
Var OptAutostartChk
Var OptStartMinChk
Var OptAutostart
Var OptStartMin

Page directory
PageEx custom
  PageCallbacks StartupOptionsCreate StartupOptionsLeave
  Caption " Startup options"
PageExEnd
Page instfiles

UninstPage uninstConfirm
UninstPage instfiles

Function StartupOptionsCreate
  nsDialogs::Create 1018
  Pop $0
  ${If} $0 == error
    Abort
  ${EndIf}
  ${NSD_CreateLabel} 0 0 100% 24u "Optional: how ChatJimmy Tray starts. Leave both unchecked to keep things as they are — you can change these any time from the tray icon menu (Start with Windows / Start minimized)."
  Pop $0
  ${NSD_CreateCheckbox} 0 30u 100% 12u "Start ChatJimmy Tray when I sign in to Windows"
  Pop $OptAutostartChk
  ${NSD_CreateCheckbox} 0 48u 100% 12u "Start minimized in the system tray"
  Pop $OptStartMinChk
  nsDialogs::Show
FunctionEnd

Function StartupOptionsLeave
  ${NSD_GetState} $OptAutostartChk $OptAutostart
  ${NSD_GetState} $OptStartMinChk $OptStartMin
FunctionEnd

Section "ChatJimmy Tray" SecMain
  SetOutPath "$INSTDIR"
  File /oname=chatjimmy-tray.exe "${EXE_SRC}"

  ; Start Menu shortcut
  CreateDirectory "$SMPROGRAMS\ChatJimmy Tray"
  CreateShortCut "$SMPROGRAMS\ChatJimmy Tray\ChatJimmy Tray.lnk" "$INSTDIR\chatjimmy-tray.exe"

  ; Uninstaller + per-user Add/Remove Programs entry
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray" "DisplayName" "ChatJimmy Tray"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray" "Publisher" "Sean Shaffer"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray" "NoRepair" 1

  ; Startup options from the options page. Only CHECKED options are
  ; applied — unchecked ones change nothing, so upgrades keep the
  ; user's existing settings. Applied by the app's own CLI (the
  ; settings flags touch only the registry / config file and never
  ; start the GUI), so no config-format logic lives in this script.
  ${If} $OptAutostart == 1
    ExecWait '"$INSTDIR\chatjimmy-tray.exe" --set-autostart on'
  ${EndIf}
  ${If} $OptStartMin == 1
    ExecWait '"$INSTDIR\chatjimmy-tray.exe" --set-start-minimized on'
  ${EndIf}
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\chatjimmy-tray.exe"
  Delete "$INSTDIR\Uninstall.exe"

  Delete "$SMPROGRAMS\ChatJimmy Tray\ChatJimmy Tray.lnk"
  RMDir "$SMPROGRAMS\ChatJimmy Tray"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray"

  ; Remove the autostart entry if the user enabled one (the Run value
  ; is not part of the preserved data\ folder).
  DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "ChatJimmy Tray"

  ; NOTE: $INSTDIR\data\ is intentionally left in place — it holds the
  ; user's config.toml and optional history.json. RMDir only succeeds if
  ; the install directory is otherwise empty, so user data is preserved.
  RMDir "$INSTDIR"
SectionEnd
