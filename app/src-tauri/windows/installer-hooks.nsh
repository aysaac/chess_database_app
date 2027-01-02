; Added to Tauri's NSIS installer (docs/releasing.md, "Installing over an
; installed version"): running a new setup.exe on a computer that has the app
; updates it in place.
;
; Tauri includes this file at the top of its script, before its variables,
; plugins and definitions. So a Function here can't use them (the names below
; are written out; keep them as in tauri.conf.json), while the NSIS_HOOK_*
; macros can: they're expanded inside the sections.

!define MUI_CUSTOMFUNCTION_GUIINIT UpdateInstalledApp

; Tauri's own pages offer to uninstall the old version first, which also stops
; halfway when the app or its engine still runs. Instead: one question, then
; the same mode the app's own updates use. That mode is chosen by the command
; line, so the installer starts itself again.
;   /P no pages, only the progress   /UPDATE over the old version, keeping
;   the shortcuts as they are        /R start the app afterwards
; A silent install (/S) never gets here: it always goes over the old version.
Function UpdateInstalledApp
  ClearErrors
  ${GetOptions} $CMDLINE "/P" $0
  ${IfNot} ${Errors}
    Return
  ${EndIf}
  ReadRegStr $0 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Chess Database" "UninstallString"
  ${If} $0 == ""
    Return ; Not installed (or by the .msi, which Tauri's page uninstalls).
  ${EndIf}
  ReadRegStr $1 HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Chess Database" "DisplayVersion"
  MessageBox MB_OKCANCEL|MB_ICONINFORMATION "Chess Database $1 is installed. This installer replaces it with its own version; your databases and settings stay as they are.$\r$\n$\r$\nIf Chess Database is open, save your games first: it will be closed." IDOK update
  Quit
  update:
  Exec '"$EXEPATH" /P /UPDATE /R'
  Quit
FunctionEnd

; Windows can't overwrite a program that runs. The engine ends by itself
; once the app has, but a moment later; an engine used by another program
; (ours picked in ChessBase, say) doesn't. So: wait, then move the file out
; of the way, which Windows does allow.
!macro MakeReplaceable file
  Delete "${file}.old"
  StrCpy $R8 0
  ${DoWhile} ${FileExists} "${file}"
    ClearErrors
    FileOpen $R9 "${file}" a
    ${IfNot} ${Errors}
      FileClose $R9
      ${ExitDo}
    ${EndIf}
    IntOp $R8 $R8 + 1
    ${If} $R8 > 20
      Rename "${file}" "${file}.old"
      ${ExitDo}
    ${EndIf}
    Sleep 250
  ${Loop}
  ClearErrors
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro CheckIfAppIsRunning "${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro MakeReplaceable "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro MakeReplaceable "$INSTDIR\stockfish.exe"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro CheckIfAppIsRunning "${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro MakeReplaceable "$INSTDIR\${MAINBINARYNAME}.exe"
  !insertmacro MakeReplaceable "$INSTDIR\stockfish.exe"
!macroend

; What was moved out of the way, unless it still runs (the next install or
; the uninstaller takes it then).
!macro NSIS_HOOK_POSTINSTALL
  Delete "$INSTDIR\${MAINBINARYNAME}.exe.old"
  Delete "$INSTDIR\stockfish.exe.old"
!macroend
