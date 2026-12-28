//! Privacy consent (SPEC "隱私原則"): every privacy-sensitive capability is
//! off until the user has read what it does and agreed. Consent is stored
//! with the version of the explanation they agreed to; when the explanation
//! changes in substance, the version goes up and they are asked again.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::browser_link;
use crate::storage::{Db, StorageError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    /// Reading the list of running programs, for program blocking.
    ProcessMonitor,
    /// Letting the Chrome extension ask for site blocking rules.
    BrowserExtension,
    /// Sending the away reminder to the phone through the user's Discord bot.
    PhoneReminder,
    /// Reading the time of the last keyboard or mouse input.
    IdleDetection,
    /// Letting plugins on this computer (a desktop sprite) read the timer's
    /// state through the read-only channel (observe.rs).
    PluginObserve,
}

impl Capability {
    fn key(self) -> &'static str {
        match self {
            Self::ProcessMonitor => "consent.process_monitor",
            Self::BrowserExtension => "consent.browser_extension",
            Self::PhoneReminder => "consent.phone_reminder",
            Self::IdleDetection => "consent.idle_detection",
            Self::PluginObserve => "consent.plugin_observe",
        }
    }

    /// Bump when the explanation shown to the user changes in substance.
    pub fn current_version(self) -> u32 {
        match self {
            // v2 explains local unlock records and the timer details visible to plugins.
            Self::ProcessMonitor | Self::BrowserExtension | Self::PluginObserve => 2,
            Self::PhoneReminder | Self::IdleDetection => 1,
        }
    }
}

/// True only if the user agreed to the current explanation.
pub fn granted(db: &Db, cap: Capability) -> Result<bool, StorageError> {
    Ok(db
        .get_setting(cap.key())?
        .and_then(|v| v.parse::<u32>().ok())
        .is_some_and(|v| v == cap.current_version()))
}

/// Records agreement to the current explanation, or withdraws it.
pub fn set(db: &Db, cap: Capability, agree: bool) -> Result<(), StorageError> {
    let value = if agree {
        cap.current_version().to_string()
    } else {
        String::new()
    };
    db.set_setting(cap.key(), &value)
}

#[tauri::command]
pub fn consent_get(db: State<Db>, capability: Capability) -> Result<bool, String> {
    granted(&db, capability).map_err(|e| e.to_string())
}

/// Records the choice and tells every window, so open switches stay in step.
#[tauri::command]
pub fn consent_set(
    app: AppHandle,
    db: State<Db>,
    capability: Capability,
    agree: bool,
) -> Result<(), String> {
    if capability == Capability::BrowserExtension {
        // Register with Chrome before recording consent, so a failure
        // leaves the switch off rather than on but not working.
        let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
        if agree {
            browser_link::register(&dir)?;
        } else {
            browser_link::unregister(&dir)?;
        }
    }
    set(&db, capability, agree).map_err(|e| e.to_string())?;
    if capability == Capability::PluginObserve && !agree {
        plugins_withdrawn(&db, || app.state::<crate::observe::Observers>().close_all());
    }
    let _ = app.emit("consent:changed", capability);
    Ok(())
}

/// Consent for plugins withdrawn: linked plugins stop at once, not at the
/// next change (a sprite this app started quits on `disabled`), and the
/// 桌面小精靈 switch goes off, since it cannot work without it.
fn plugins_withdrawn(db: &Db, close_links: impl FnOnce()) {
    let _ = crate::sprite::save_on(db, false);
    close_links();
}

/// At start: refresh the Chrome registration if consent stands (the exe may
/// have moved), or make sure none is left behind if it does not.
pub fn sync_browser_link(app: &AppHandle, db: &Db) {
    let Ok(dir) = app.path().app_data_dir() else {
        return;
    };
    if granted(db, Capability::BrowserExtension).unwrap_or(false) {
        let _ = browser_link::register(&dir);
    } else {
        let _ = browser_link::unregister(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: Capability = Capability::ProcessMonitor;

    #[test]
    fn only_revised_disclosures_require_fresh_consent() {
        use Capability::*;
        let db = Db::open_in_memory().unwrap();
        let revised = [ProcessMonitor, BrowserExtension, PluginObserve];
        for cap in [
            ProcessMonitor,
            BrowserExtension,
            PluginObserve,
            IdleDetection,
            PhoneReminder,
        ] {
            db.set_setting(cap.key(), "1").unwrap();
            assert_eq!(
                granted(&db, cap).unwrap(),
                !revised.contains(&cap),
                "{cap:?}"
            );
        }
        for cap in revised {
            set(&db, cap, true).unwrap();
            for other in revised {
                assert_eq!(granted(&db, other).unwrap(), cap == other);
            }
            set(&db, cap, false).unwrap();
            assert!(!granted(&db, cap).unwrap());
        }
    }

    #[test]
    fn nothing_is_granted_by_default() {
        let db = Db::open_in_memory().unwrap();
        assert!(!granted(&db, CAP).unwrap());
    }

    #[test]
    fn consent_can_be_given_and_withdrawn() {
        let db = Db::open_in_memory().unwrap();
        set(&db, CAP, true).unwrap();
        assert!(granted(&db, CAP).unwrap());
        set(&db, CAP, false).unwrap();
        assert!(!granted(&db, CAP).unwrap());
    }

    #[test]
    fn plugins_are_off_until_agreed_and_named_as_the_window_names_them() {
        let db = Db::open_in_memory().unwrap();
        assert!(!granted(&db, Capability::PluginObserve).unwrap());
        assert_eq!(
            serde_json::to_string(&Capability::PluginObserve).unwrap(),
            "\"pluginObserve\""
        );
        assert_eq!(Capability::PluginObserve.key(), "consent.plugin_observe");
        set(&db, Capability::PluginObserve, true).unwrap();
        assert!(granted(&db, Capability::PluginObserve).unwrap());
        // Agreeing to plugins says nothing about the other capabilities.
        assert!(!granted(&db, Capability::BrowserExtension).unwrap());
    }

    #[test]
    fn withdrawing_plugin_consent_closes_links_and_turns_the_sprite_off() {
        let db = Db::open_in_memory().unwrap();
        crate::sprite::save_on(&db, true).unwrap();
        let mut closed = false;
        plugins_withdrawn(&db, || closed = true);
        assert!(closed);
        assert!(!crate::sprite::saved_on(&db));
    }

    #[test]
    fn consent_to_an_older_explanation_does_not_count() {
        let db = Db::open_in_memory().unwrap();
        let old = CAP.current_version() - 1;
        db.set_setting(CAP.key(), &old.to_string()).unwrap();
        assert!(!granted(&db, CAP).unwrap());
    }
}
