Unicode true
Icon "..\icons\icon.ico"
Name "Hurl UI ${VERSION}"
OutFile "upload\hurlui-${VERSION}-x86_64-pc-windows-msvc-installer.exe"
RequestExecutionLevel user
InstallDir "$LOCALAPPDATA\Programs\Hurl UI"
!define UNINSTALLKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\HurlUI"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section
  SetOutPath "$INSTDIR"
  File "release\hurlui.exe"
  File "..\..\..\LICENSE"
  File "..\icons\icon.ico"
  CreateShortcut "$SMPROGRAMS\Hurl UI.lnk" "$INSTDIR\hurlui.exe" "" "$INSTDIR\icon.ico"
  WriteUninstaller "$INSTDIR\uninstall-hurlui.exe"
  WriteRegStr HKCU "${UNINSTALLKEY}" "DisplayName" "Hurl UI"
  WriteRegStr HKCU "${UNINSTALLKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALLKEY}" "DisplayIcon" "$INSTDIR\icon.ico"
  WriteRegStr HKCU "${UNINSTALLKEY}" "UninstallString" "$\"$INSTDIR\uninstall-hurlui.exe$\""
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\Hurl UI.lnk"
  Delete "$INSTDIR\hurlui.exe"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\icon.ico"
  Delete "$INSTDIR\uninstall-hurlui.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNINSTALLKEY}"
SectionEnd
