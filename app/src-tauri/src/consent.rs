//! Privacy consent (SPEC "隱私原則"): every privacy-sensitive capability is
//! off until the user has read what it does and agreed. Consent is stored
//! with the version of the explanation they agreed to; when the explanation
//! changes in substance, the version goes up and they are asked again.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use crate::storage::{Db, StorageError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    /// Reading the list of running programs, for program blocking.
    ProcessMonitor,
}

impl Capability {
    fn key(self) -> &'static str {
        match self {
            Self::ProcessMonitor => "consent.process_monitor",
        }
    }

    /// Bump when the explanation shown to the user changes in substance.
    pub fn current_version(self) -> u32 {
        match self {
            Self::ProcessMonitor => 1,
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
    set(&db, capability, agree).map_err(|e| e.to_string())?;
    let _ = app.emit("consent:changed", capability);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAP: Capability = Capability::ProcessMonitor;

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
    fn consent_to_an_older_explanation_does_not_count() {
        let db = Db::open_in_memory().unwrap();
        let old = CAP.current_version() - 1;
        db.set_setting(CAP.key(), &old.to_string()).unwrap();
        assert!(!granted(&db, CAP).unwrap());
    }
}
