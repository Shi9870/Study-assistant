; Installer hooks for the NSIS bundle (tauri.conf.json: bundle.windows.nsis.installerHooks).
; See docs/adr/0022-uninstall-cleanup.md.
;
; What the app leaves outside its install folder, and what this removes:
; - the browser extension link: a key under the current user's Chrome
;   NativeMessagingHosts (browser_link.rs; Edge reads the same key), and the
;   manifest it points at, native-host.json in the app's data folder;
; - the phone reminder's bot key in Credential Manager (secrets.rs).
; The rest of the data folder is Tauri's own "delete app data" checkbox.
;
; An upgrade runs the old uninstaller with /UPDATE ($UpdateMode = 1). Nothing
; is removed then, so an upgrade keeps the bot key, and the app registers the
; extension link again on its next start if the user still consents.
;
; POSTUNINSTALL runs after the app has been closed and its exe deleted, so all
; of this is done here, with NSIS itself, as the current user.

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Google\Chrome\NativeMessagingHosts\dev.shi9870.studyassistant"
    SetShellVarContext current
    Delete "$APPDATA\dev.shi9870.studyassistant\native-host.json"
    ; CredDeleteW(target, CRED_TYPE_GENERIC = 1, flags = 0). A missing key is fine.
    System::Call 'advapi32::CredDeleteW(w "StudyAssistant/discord-bot", i 1, i 0) i .r0'
  ${EndIf}
!macroend
