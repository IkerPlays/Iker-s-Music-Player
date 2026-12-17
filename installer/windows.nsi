; Instalador por usuario (no pide permisos de administrador).
Unicode true
!include "MUI2.nsh"
!include "FileFunc.nsh"
Name "Iker's Music Player"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\IkersMusic"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "..\assets\icon.ico"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\IkersMusic"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_RUN "$INSTDIR\ikers-music.exe"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "Spanish"

Section
  SetOutPath "$INSTDIR"
  ; Al actualizar, la app puede tardar un momento en cerrarse.
  StrCpy $1 0
  retry:
  ClearErrors
  Delete "$INSTDIR\ikers-music.exe"
  IfErrors 0 copy
  IntOp $1 $1 + 1
  IntCmp $1 40 copy 0 copy
  Sleep 500
  Goto retry
  copy:
  File "..\target\release\ikers-music.exe"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  CreateShortcut "$SMPROGRAMS\Iker's Music Player.lnk" "$INSTDIR\ikers-music.exe"
  CreateShortcut "$DESKTOP\Iker's Music Player.lnk" "$INSTDIR\ikers-music.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "Iker's Music Player"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "Publisher" "Iker's Studio"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\ikers-music.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  ; /RUN: vuelve a abrir la app tras una actualización silenciosa.
  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/RUN" $1
  IfErrors done
  Exec '"$INSTDIR\ikers-music.exe"'
  done:
SectionEnd

Section "Uninstall"
  Delete "$INSTDIR\ikers-music.exe"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\Iker's Music Player.lnk"
  Delete "$DESKTOP\Iker's Music Player.lnk"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
