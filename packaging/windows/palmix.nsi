Unicode true
!include MUI2.nsh
!include LogicLib.nsh
Name "PalMix"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\PalMix"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "${SRC}/palmix.ico"
!define MUI_UNICON "${SRC}/palmix.ico"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\PalMix"
!define MUI_FINISHPAGE_RUN "$INSTDIR\python\pythonw.exe"
!define MUI_FINISHPAGE_RUN_PARAMETERS "-s -m palmix"
!define MUI_FINISHPAGE_RUN_TEXT "$(TextRun)"
!define MUI_FINISHPAGE_TEXT "$(TextFinish)"
!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
; la prima è quella usata quando Windows non è in nessuna delle due
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Italian"
LangString TextRun ${LANG_ENGLISH} "Open PalMix"
LangString TextRun ${LANG_ITALIAN} "Apri PalMix"
LangString TextFinish ${LANG_ENGLISH} "The virtual microphone also needs VB-CABLE, a free driver. If you don't have it, PalMix shows you the download link."
LangString TextFinish ${LANG_ITALIAN} "Per il microfono virtuale serve anche VB-CABLE, un driver gratuito. Se non lo hai, PalMix ti mostra il link per scaricarlo."
LangString TextOpen ${LANG_ENGLISH} "PalMix is open: close it and try again. If it's in the background, open it from the Start menu, press X and choose No."
LangString TextOpen ${LANG_ITALIAN} "PalMix è aperto: chiudilo e riprova. Se è in sottofondo, aprilo dal menu Start, premi la X e scegli No."

; La cartella è sempre la stessa e queste sottocartelle contengono solo file di PalMix.
!macro RemoveFiles
  RMDir /r "$INSTDIR\python"
  RMDir /r "$INSTDIR\app"
  Delete "$INSTDIR\palmix.ico"
!macroend

Section
  !insertmacro RemoveFiles
  ${If} ${FileExists} "$INSTDIR\python\pythonw.exe"
    MessageBox MB_ICONSTOP "$(TextOpen)" /SD IDOK
    Abort
  ${EndIf}
  SetOutPath "$INSTDIR"
  File /r "${SRC}/*.*"
  Delete "$INSTDIR\Disinstalla.exe" ; versioni fino alla 1.6
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\PalMix.lnk" "$INSTDIR\python\pythonw.exe" "-s -m palmix" "$INSTDIR\palmix.ico"
  WriteRegStr HKCU "${KEY}" "DisplayName" "PalMix"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\palmix.ico"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section Uninstall
  !insertmacro RemoveFiles
  Delete "$SMPROGRAMS\PalMix.lnk"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
