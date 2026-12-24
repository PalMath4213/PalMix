Unicode true
!include MUI2.nsh
!include LogicLib.nsh
Name "PalMix"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\Programs\PalMix"
RequestExecutionLevel user
SetCompressor /SOLID lzma
!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\PalMix"
!define MUI_FINISHPAGE_RUN "$INSTDIR\palmix.exe"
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
LangString TextOpen ${LANG_ENGLISH} "PalMix is open. Close it and continue?$\r$\nThe microphone turns off. Your sounds and settings are kept."
LangString TextOpen ${LANG_ITALIAN} "PalMix è aperto. Lo chiudo e continuo?$\r$\nIl microfono si spegne. Suoni e impostazioni restano."
LangString TextStuck ${LANG_ENGLISH} "PalMix is still open and nothing was changed. Restart your PC and try again."
LangString TextStuck ${LANG_ITALIAN} "PalMix è ancora aperto e non è stato cambiato niente. Riavvia il PC e riprova."

; Prima di toccare qualsiasi file: Windows non lascia scrivere su un programma in esecuzione.
; $0 = 1 se PalMix è aperto.
!macro IsOpen
  StrCpy $0 0
  System::Call 'kernel32::OpenMutexW(i 0x100000, i 0, w "PalMixOpen") p .r1'
  ${If} $1 <> 0
    System::Call 'kernel32::CloseHandle(p r1)'
    StrCpy $0 1
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\python\pythonw.exe" ; versioni 1.x
    ClearErrors
    FileOpen $1 "$INSTDIR\python\pythonw.exe" a
    ${If} ${Errors}
      StrCpy $0 1
    ${Else}
      FileClose $1
    ${EndIf}
  ${EndIf}
!macroend

!macro ClosePalMix
  !insertmacro IsOpen
  ${If} $0 = 1
    MessageBox MB_OKCANCEL|MB_ICONQUESTION "$(TextOpen)" /SD IDOK IDOK +2
    Abort
    nsExec::Exec `taskkill /F /IM palmix.exe`
    Pop $1
    ; versioni 1.x: solo i processi avviati da questa cartella, non altri Python
    ; (si passa da WMI: l'installer è a 32 bit e Get-Process da lì non vede il percorso dei programmi a 64)
    ${If} ${FileExists} "$INSTDIR\python\pythonw.exe"
      nsExec::Exec `powershell -NoProfile -NonInteractive -Command "Get-CimInstance Win32_Process | Where-Object { $$_.ExecutablePath -like ($$env:LOCALAPPDATA + '\Programs\PalMix\python\*') } | ForEach-Object { Stop-Process -Id $$_.ProcessId -Force }"`
      Pop $1
    ${EndIf}
    ${For} $2 1 20
      Sleep 250
      !insertmacro IsOpen
      ${If} $0 = 0
        ${ExitFor}
      ${EndIf}
    ${Next}
    ${If} $0 = 1
      MessageBox MB_ICONSTOP "$(TextStuck)" /SD IDOK
      Abort
    ${EndIf}
  ${EndIf}
!macroend

; La cartella è sempre la stessa e queste sottocartelle contengono solo file di PalMix.
!macro RemoveFiles
  RMDir /r "$INSTDIR\python"
  RMDir /r "$INSTDIR\app"
  RMDir /r "$INSTDIR\lib"
  Delete "$INSTDIR\palmix.exe"
  Delete "$INSTDIR\palmix.ico"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\LICENSES-THIRD-PARTY.txt"
  RMDir /r "$APPDATA\PalMix\finestra" ; memoria temporanea della finestra delle versioni 1.x
!macroend

Section
  !insertmacro ClosePalMix
  !insertmacro RemoveFiles
  SetOutPath "$INSTDIR"
  File /r "${SRC}/*.*"
  Delete "$INSTDIR\Disinstalla.exe" ; versioni fino alla 1.6
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortcut "$SMPROGRAMS\PalMix.lnk" "$INSTDIR\palmix.exe"
  WriteRegStr HKCU "${KEY}" "DisplayName" "PalMix"
  WriteRegStr HKCU "${KEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${KEY}" "DisplayIcon" "$INSTDIR\palmix.exe"
  WriteRegStr HKCU "${KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegDWORD HKCU "${KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${KEY}" "NoRepair" 1
SectionEnd

Section Uninstall
  !insertmacro ClosePalMix
  !insertmacro RemoveFiles
  Delete "$SMPROGRAMS\PalMix.lnk"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${KEY}"
SectionEnd
