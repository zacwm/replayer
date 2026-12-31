; Extra steps for the NSIS installer that Tauri generates.

!macro NSIS_HOOK_POSTUNINSTALL
  ; Skipped when a newer installer replaces this version.
  ${If} $UpdateMode <> 1
    ; Thumbnails and preview audio. Clips and settings are kept.
    RMDir /r "$LOCALAPPDATA\Replayer\cache"
    ; Stored game catalogs.
    RMDir /r "$LOCALAPPDATA\Replayer\catalogs"
    ; Files the built-in updater may have left behind.
    Delete "$INSTDIR\replayer.old.exe"
    Delete "$INSTDIR\replayer.new.exe"
    RMDir "$INSTDIR"
  ${EndIf}
!macroend
