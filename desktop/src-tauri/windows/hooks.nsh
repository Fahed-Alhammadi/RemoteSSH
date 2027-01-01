; Added to Tauri's Windows installer (bundle.windows.nsis.installerHooks), so that an uninstall leaves the registry as the
; install found it. scripts/check-package.py checks it. An update (/UPDATE) cleans nothing up: the next version goes into
; the same folder.
;
; The installer's key, HKCU\Software\<publisher>\<product>, holds its folder and language. Tauri removes it only when
; "Delete the application data" is ticked. Other programs of the same publisher have theirs beside it.
;
; The file type, HKCU\Software\Classes\.remotessh. Tauri's installer notes in "<our class>_backup" which program had it
; before, and its uninstaller always puts that back. Three things go wrong there:
; - an install over an older version notes our own class, and the program before us is forgotten;
; - a program that took the type over since loses it again;
; - the note and an empty entry stay.
!define SITES_TYPE "Software\Classes\.remotessh"
!define SITES_CLASS "RemoteSSH sites" ; the name in bundle.fileAssociations
!define SITES_NOTE "${SITES_CLASS}_backup"

Var TypeBefore
Var NoteBefore

; Only looked at here and written at the end: an install that is cancelled in between changes nothing.
!macro NSIS_HOOK_PREINSTALL
  ReadRegStr $TypeBefore HKCU "${SITES_TYPE}" ""
  ReadRegStr $NoteBefore HKCU "${SITES_TYPE}" "${SITES_NOTE}"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $TypeBefore == "${SITES_CLASS}"
    ${If} $NoteBefore == "${SITES_CLASS}" ; from an update to 3.1.4 or older: who was before us is lost
      StrCpy $NoteBefore ""
    ${EndIf}
    WriteRegStr HKCU "${SITES_TYPE}" "${SITES_NOTE}" "$NoteBefore"
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ReadRegStr $TypeBefore HKCU "${SITES_TYPE}" ""
  ReadRegStr $NoteBefore HKCU "${SITES_TYPE}" "${SITES_NOTE}"
  ${If} $TypeBefore != "${SITES_CLASS}"
    ; Not ours any more: what is there now is what Tauri shall put back.
    WriteRegStr HKCU "${SITES_TYPE}" "${SITES_NOTE}" "$TypeBefore"
  ${ElseIf} $NoteBefore == "${SITES_CLASS}"
    WriteRegStr HKCU "${SITES_TYPE}" "${SITES_NOTE}" ""
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" ""
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"

    DeleteRegValue HKCU "${SITES_TYPE}" "${SITES_NOTE}"
    ReadRegStr $TypeBefore HKCU "${SITES_TYPE}" ""
    ${If} $TypeBefore == ""
      DeleteRegValue HKCU "${SITES_TYPE}" ""
    ${EndIf}
    DeleteRegKey /ifempty HKCU "${SITES_TYPE}"
  ${EndIf}
!macroend
