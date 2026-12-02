; ChatJimmy Tray — per-user NSIS installer
; Installs chatjimmy-tray.exe for the current user only (no admin rights).
; The uninstaller deliberately PRESERVES the data\ folder next to the exe
; (config.toml / history.json are user data).

Unicode true
SetCompressor /SOLID lzma

!ifndef VERSION
  !define VERSION "0.1.3"
!endif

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

VIProductVersion "0.1.3.0"
VIAddVersionKey "ProductName" "ChatJimmy Tray"
VIAddVersionKey "FileDescription" "ChatJimmy Tray Setup"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" "MIT License"

Page directory
Page instfiles

UninstPage uninstConfirm
UninstPage instfiles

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
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\chatjimmy-tray.exe"
  Delete "$INSTDIR\Uninstall.exe"

  Delete "$SMPROGRAMS\ChatJimmy Tray\ChatJimmy Tray.lnk"
  RMDir "$SMPROGRAMS\ChatJimmy Tray"

  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ChatJimmyTray"

  ; NOTE: $INSTDIR\data\ is intentionally left in place — it holds the
  ; user's config.toml and optional history.json. RMDir only succeeds if
  ; the install directory is otherwise empty, so user data is preserved.
  RMDir "$INSTDIR"
SectionEnd
