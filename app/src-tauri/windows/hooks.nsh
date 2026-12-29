; Installer hooks for the NSIS bundle (tauri.conf.json: bundle.windows.nsis.installerHooks).
; See docs/adr/0022-uninstall-cleanup.md.
;
; What the app leaves outside its install folder, and what this removes:
; - the browser extension link: a key under the current user's Chrome
;   NativeMessagingHosts (browser_link.rs; Edge reads the same key), and the
;   manifest it points at, native-host.json in the app's data folder. Always
;   removed: the app registers it again on its next start if the user still
;   consents, so an upgrade loses nothing;
; - the phone reminder's bot key in Credential Manager (secrets.rs). It is the
;   user's data, so it goes with Tauri's own "Delete the application data"
;   checkbox ($DeleteAppDataCheckboxState), like the data folder.
;
; Upgrading by hand runs the old uninstaller from the new installer's
; "Uninstall before installing" choice, without /UPDATE. So $UpdateMode
; cannot tell an upgrade from an uninstall here; the checkbox can, because
; whoever upgrades leaves it unticked. /UPDATE (Tauri's updater, not used
; yet) still removes nothing.
;
; POSTUNINSTALL runs after the app has been closed and its exe deleted, so all
; of this is done here, with NSIS itself, as the current user.

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\dev.shi9870.studyassistant"
    SetShellVarContext current
    Delete "$APPDATA\dev.shi9870.studyassistant\native-host.json"
    ${If} $DeleteAppDataCheckboxState = 1
      ; CredDeleteW(target, CRED_TYPE_GENERIC = 1, flags = 0). A missing key is fine.
      System::Call 'advapi32::CredDeleteW(w "StudyAssistant/discord-bot", i 1, i 0) i .r0'
    ${EndIf}
  ${EndIf}
!macroend
