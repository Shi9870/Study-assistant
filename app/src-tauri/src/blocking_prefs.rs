//! Global open-hours preferences: the unlock level and the optional weekend
//! early opening. Like service edits, a looser change waits until tomorrow
//! (a lower level, turning early opening on, fewer rounds); a stricter one
//! applies at once and drops any waiting change.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::open_hours::{EarlyOpen, UnlockLevel};
use crate::storage::{Db, StorageError};

const KEY: &str = "blocking_prefs";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlockingPrefs {
    pub unlock_level: UnlockLevel,
    pub early_open: EarlyOpen,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPrefs {
    /// Local date (`YYYY-MM-DD`) it takes effect.
    pub from: String,
    pub prefs: BlockingPrefs,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stored {
    pub current: BlockingPrefs,
    pub pending: Option<PendingPrefs>,
}

fn rank(l: UnlockLevel) -> u8 {
    match l {
        UnlockLevel::Lenient => 0,
        UnlockLevel::Standard => 1,
        UnlockLevel::Strict => 2,
    }
}

/// Rounds needed to open early; `None` when early opening is off.
fn early_rounds(e: EarlyOpen) -> Option<u32> {
    e.enabled.then_some(e.rounds)
}

pub fn is_looser(old: &BlockingPrefs, new: &BlockingPrefs) -> bool {
    let level = rank(new.unlock_level) < rank(old.unlock_level);
    let early = match (early_rounds(old.early_open), early_rounds(new.early_open)) {
        (None, Some(_)) => true,
        (Some(o), Some(n)) => n < o,
        _ => false,
    };
    level || early
}

fn load(db: &Db) -> Result<Stored, StorageError> {
    Ok(db
        .get_setting(KEY)?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default())
}

fn store(db: &Db, s: &Stored) -> Result<(), StorageError> {
    db.set_setting(KEY, &serde_json::to_string(s).expect("prefs serialize"))
}

/// The stored prefs, after applying a waiting change whose day has come.
pub fn read(db: &Db, today: NaiveDate) -> Result<Stored, StorageError> {
    let mut s = load(db)?;
    if let Some(p) = s.pending.clone()
        && p.from.as_str() <= today.to_string().as_str()
    {
        s = Stored {
            current: p.prefs,
            pending: None,
        };
        store(db, &s)?;
    }
    Ok(s)
}

/// The prefs in force today.
pub fn current(db: &Db, today: NaiveDate) -> BlockingPrefs {
    read(db, today).map(|s| s.current).unwrap_or_default()
}

/// Saves new prefs: at once if not looser, otherwise from tomorrow.
pub fn save(db: &Db, new: BlockingPrefs, today: NaiveDate) -> Result<Stored, StorageError> {
    let mut new = new;
    new.early_open.rounds = new.early_open.rounds.clamp(1, 24);
    let s = read(db, today)?;
    let s = if is_looser(&s.current, &new) {
        Stored {
            current: s.current,
            pending: Some(PendingPrefs {
                from: today.succ_opt().unwrap_or(today).to_string(),
                prefs: new,
            }),
        }
    } else {
        Stored {
            current: new,
            pending: None,
        }
    };
    store(db, &s)?;
    Ok(s)
}

pub fn cancel_pending(db: &Db, today: NaiveDate) -> Result<Stored, StorageError> {
    let s = Stored {
        pending: None,
        ..read(db, today)?
    };
    store(db, &s)?;
    Ok(s)
}

fn today() -> NaiveDate {
    chrono::Local::now().date_naive()
}

#[tauri::command]
pub fn blocking_prefs_get(db: State<Db>) -> Result<Stored, String> {
    read(&db, today()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn blocking_prefs_save(db: State<Db>, prefs: BlockingPrefs) -> Result<Stored, String> {
    save(&db, prefs, today()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn blocking_prefs_cancel(db: State<Db>) -> Result<Stored, String> {
    cancel_pending(&db, today()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2025, 1, d).unwrap()
    }

    fn prefs(level: UnlockLevel, early: Option<u32>) -> BlockingPrefs {
        BlockingPrefs {
            unlock_level: level,
            early_open: EarlyOpen {
                enabled: early.is_some(),
                rounds: early.unwrap_or(4),
            },
        }
    }

    use UnlockLevel::*;

    #[test]
    fn defaults_are_lenient_without_early_opening() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(current(&db, day(3)), prefs(Lenient, None));
    }

    #[test]
    fn what_counts_as_looser() {
        assert!(is_looser(&prefs(Strict, None), &prefs(Standard, None)));
        assert!(!is_looser(&prefs(Standard, None), &prefs(Strict, None)));
        assert!(is_looser(&prefs(Lenient, None), &prefs(Lenient, Some(4))));
        assert!(is_looser(
            &prefs(Lenient, Some(4)),
            &prefs(Lenient, Some(2))
        ));
        assert!(!is_looser(
            &prefs(Lenient, Some(2)),
            &prefs(Lenient, Some(4))
        ));
        assert!(!is_looser(&prefs(Lenient, Some(4)), &prefs(Lenient, None)));
    }

    #[test]
    fn stricter_applies_now_looser_waits_a_day() {
        let db = Db::open_in_memory().unwrap();
        save(&db, prefs(Strict, None), day(3)).unwrap();
        assert_eq!(current(&db, day(3)), prefs(Strict, None));

        let s = save(&db, prefs(Lenient, Some(3)), day(3)).unwrap();
        assert_eq!(s.pending.as_ref().unwrap().from, "2025-01-04");
        assert_eq!(current(&db, day(3)), prefs(Strict, None));
        assert_eq!(current(&db, day(4)), prefs(Lenient, Some(3)));
        assert_eq!(read(&db, day(4)).unwrap().pending, None);
    }

    #[test]
    fn a_stricter_save_or_cancel_drops_the_waiting_change() {
        let db = Db::open_in_memory().unwrap();
        save(&db, prefs(Standard, None), day(3)).unwrap();
        save(&db, prefs(Lenient, None), day(3)).unwrap();
        save(&db, prefs(Strict, None), day(3)).unwrap();
        assert_eq!(current(&db, day(9)), prefs(Strict, None));

        save(&db, prefs(Lenient, None), day(3)).unwrap();
        cancel_pending(&db, day(3)).unwrap();
        assert_eq!(current(&db, day(9)), prefs(Strict, None));
    }

    #[test]
    fn rounds_are_kept_in_a_sensible_range() {
        let db = Db::open_in_memory().unwrap();
        let s = save(&db, prefs(Strict, Some(0)), day(3)).unwrap();
        // Turning early opening on is looser, so it waits.
        assert_eq!(s.pending.unwrap().prefs.early_open.rounds, 1);
    }
}
