; Added to Tauri's Windows installer (bundle.windows.nsis.installerHooks). Runs at the end of every uninstall.
;
; Tauri's uninstaller leaves two of the installer's own notes in the registry unless "Delete the application data" is
; ticked (the second one always). They are no data of the user, so they go here:
; - HKCU\Software\<publisher>\<product>: the install folder and the language of the installer.
; - HKCU\Software\Classes\.remotessh: the file type, which would name a program that is gone.
; Only what the installer wrote is removed, and a key only when nothing else is in it: other programs of the same
; publisher have theirs beside ours, and another program may have taken over the file type.
; An update (/UPDATE) keeps everything: the next version goes into the same folder.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" ""
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"

    ; "RemoteSSH sites" is the name in bundle.fileAssociations. After an install over an older one the backup holds
    ; that name too, and the uninstaller has just put it back.
    DeleteRegValue HKCU "Software\Classes\.remotessh" "RemoteSSH sites_backup"
    ReadRegStr $R0 HKCU "Software\Classes\.remotessh" ""
    ${If} $R0 == ""
    ${OrIf} $R0 == "RemoteSSH sites"
      DeleteRegValue HKCU "Software\Classes\.remotessh" ""
    ${EndIf}
    DeleteRegKey /ifempty HKCU "Software\Classes\.remotessh"
  ${EndIf}
!macroend
