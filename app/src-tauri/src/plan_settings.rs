//! Planning settings (SPEC 每日計畫與排程): when the user can study, dates
//! that differ, and the limits the planner (not built yet) must keep. The
//! available time is an upper bound, never a target.

use chrono::{Duration, Local, NaiveDate};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::calendar_store::clean_text;
use crate::services::{MIDNIGHT, Window};
use crate::storage::{Db, StorageError};

pub const MIGRATION_V12: &str = "CREATE TABLE plan_exceptions (
         date    TEXT PRIMARY KEY,
         windows TEXT NOT NULL
     );";

pub(crate) const AVAILABILITY_KEY: &str = "plan.availability";
pub(crate) const PREFS_KEY: &str = "plan.prefs";
pub(crate) const PROTECTED_KEY: &str = "plan.protected";
pub const MAX_WINDOWS: usize = 6;
pub const MAX_PROTECTED: usize = 6;
/// Code points in a protected time's name.
pub const MAX_PROTECTED_NAME: usize = 20;
/// The fewest minutes a protected time keeps.
pub const MIN_KEEP_MIN: u16 = 5;
/// Exceptions can be set up to a year ahead.
pub const MAX_DAYS_AHEAD: i64 = 366;

/// From one whole hour to another.
const fn hours(start: u16, end: u16) -> Window {
    Window {
        start_min: start * 60,
        end_min: end * 60,
    }
}

/// When the user can study. A window ending at or before its start runs
/// past midnight and belongs to the day it starts on, as with open hours.
/// Days off are weekends and calendar holidays, at once (not the blocking
/// eligibility).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Availability {
    pub weekday: Vec<Window>,
    pub day_off: Vec<Window>,
}

impl Default for Availability {
    /// Weekdays 19:00–22:00; days off 09:00–12:00 and 14:00–18:00.
    fn default() -> Self {
        Self {
            weekday: vec![hours(19, 22)],
            day_off: vec![hours(9, 12), hours(14, 18)],
        }
    }
}

/// The planner's limits, all the user's to change. Read through
/// [`StoredPrefs`], which fills in fields added since a value was saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "StoredPrefs")]
pub struct Prefs {
    pub daily_max_rounds: u32,
    /// Minutes between planned blocks: new ones, and new and confirmed ones.
    pub gap_min: u32,
    /// Minutes kept free before and after a calendar event that takes time.
    pub event_buffer_min: u32,
    /// Rounds in one block at most.
    pub block_max_rounds: u32,
    /// Minutes of the available time kept unplanned each day. Busy events
    /// and planned focus do not count as free.
    pub min_free_min: u32,
    /// The shortest block in minutes, its breaks included; 0 is no minimum.
    pub min_block_min: u32,
}

/// Preferences as saved or sent, where fields added later may be missing.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredPrefs {
    daily_max_rounds: u32,
    gap_min: u32,
    /// Missing before it existed: then the gap, which also kept events apart.
    event_buffer_min: Option<u32>,
    block_max_rounds: u32,
    min_free_min: u32,
    /// Missing before it existed: then the default.
    #[serde(default = "default_min_block_min")]
    min_block_min: u32,
}

impl From<StoredPrefs> for Prefs {
    fn from(p: StoredPrefs) -> Self {
        Self {
            daily_max_rounds: p.daily_max_rounds,
            gap_min: p.gap_min,
            event_buffer_min: p.event_buffer_min.unwrap_or(p.gap_min),
            block_max_rounds: p.block_max_rounds,
            min_free_min: p.min_free_min,
            min_block_min: p.min_block_min,
        }
    }
}

fn default_min_block_min() -> u32 {
    45
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            daily_max_rounds: 8,
            gap_min: 10,
            event_buffer_min: 15,
            block_max_rounds: 4,
            min_free_min: 60,
            min_block_min: default_min_block_min(),
        }
    }
}

/// The days a protected time is kept on. Days off are weekends and calendar
/// holidays; a date with an exception is still a weekday or a day off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProtectedDays {
    #[default]
    Every,
    Weekday,
    DayOff,
}

/// Time kept for something else, such as lunch: on its days, at least
/// `keep_min` minutes in one piece within `start_min..end_min` are left
/// unplanned. When `keep_min` is the whole range, nothing is planned in it.
/// The range does not cross midnight. There is none unless the user adds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Protected {
    /// May be empty.
    pub name: String,
    pub days: ProtectedDays,
    pub start_min: u16,
    pub end_min: u16,
    pub keep_min: u16,
}

/// Allowed range of each preference.
pub const DAILY_MAX_ROUNDS: (u32, u32) = (1, 24);
pub const GAP_MIN: (u32, u32) = (0, 120);
pub const EVENT_BUFFER_MIN: (u32, u32) = (0, 120);
pub const BLOCK_MAX_ROUNDS: (u32, u32) = (1, 12);
pub const MIN_FREE_MIN: (u32, u32) = (0, 720);
pub const MIN_BLOCK_MIN: (u32, u32) = (0, 240);

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlanSettingsError {
    /// A window is not a real time span, or two overlap.
    InvalidWindows,
    TooManyWindows {
        max: usize,
    },
    /// `field` is the preference's name as the frontend spells it.
    OutOfRange {
        field: String,
        min: u32,
        max: u32,
    },
    /// Not a date, in the past, or too far ahead.
    InvalidDate {
        max_days: i64,
    },
    TooManyProtected {
        max: usize,
    },
    /// A protected time's range is not within one day, or it keeps fewer
    /// than `min_keep` minutes or more than its range.
    InvalidProtected {
        min_keep: u16,
    },
    ProtectedNameTooLong {
        max: usize,
    },
    Storage {
        message: String,
    },
}

impl From<StorageError> for PlanSettingsError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

impl From<rusqlite::Error> for PlanSettingsError {
    fn from(e: rusqlite::Error) -> Self {
        StorageError::from(e).into()
    }
}

/// Minutes from the start of the day a window starts on, the end past
/// midnight when it crosses it.
fn span(w: &Window) -> (u16, u16) {
    if w.end_min <= w.start_min {
        (w.start_min, w.end_min + MIDNIGHT)
    } else {
        (w.start_min, w.end_min)
    }
}

/// Checks one day's windows and sorts them by start. Each must start before
/// 24:00, end by 24:00 and not end where it starts; none may overlap.
pub fn check_windows(ws: &[Window]) -> Result<Vec<Window>, PlanSettingsError> {
    if ws.len() > MAX_WINDOWS {
        return Err(PlanSettingsError::TooManyWindows { max: MAX_WINDOWS });
    }
    let real =
        |w: &Window| w.start_min < MIDNIGHT && w.end_min <= MIDNIGHT && w.start_min != w.end_min;
    if !ws.iter().all(real) {
        return Err(PlanSettingsError::InvalidWindows);
    }
    let mut sorted = ws.to_vec();
    sorted.sort_by_key(|w| w.start_min);
    let overlaps = sorted.windows(2).any(|p| span(&p[0]).1 > p[1].start_min)
        || sorted
            .first()
            .zip(sorted.last())
            .is_some_and(|(first, last)| span(last).1 > first.start_min + MIDNIGHT);
    if overlaps {
        return Err(PlanSettingsError::InvalidWindows);
    }
    Ok(sorted)
}

pub fn check_availability(a: &Availability) -> Result<Availability, PlanSettingsError> {
    Ok(Availability {
        weekday: check_windows(&a.weekday)?,
        day_off: check_windows(&a.day_off)?,
    })
}

pub fn check_prefs(p: &Prefs) -> Result<Prefs, PlanSettingsError> {
    let fields = [
        ("dailyMaxRounds", p.daily_max_rounds, DAILY_MAX_ROUNDS),
        ("gapMin", p.gap_min, GAP_MIN),
        ("eventBufferMin", p.event_buffer_min, EVENT_BUFFER_MIN),
        ("blockMaxRounds", p.block_max_rounds, BLOCK_MAX_ROUNDS),
        ("minFreeMin", p.min_free_min, MIN_FREE_MIN),
        ("minBlockMin", p.min_block_min, MIN_BLOCK_MIN),
    ];
    for (field, value, (min, max)) in fields {
        if !(min..=max).contains(&value) {
            return Err(PlanSettingsError::OutOfRange {
                field: field.into(),
                min,
                max,
            });
        }
    }
    Ok(*p)
}

/// Checks the protected times, in the order given, and cleans their names.
pub fn check_protected(list: &[Protected]) -> Result<Vec<Protected>, PlanSettingsError> {
    if list.len() > MAX_PROTECTED {
        return Err(PlanSettingsError::TooManyProtected { max: MAX_PROTECTED });
    }
    list.iter()
        .map(|p| {
            let name = clean_text(&p.name, MAX_PROTECTED_NAME).ok_or(
                PlanSettingsError::ProtectedNameTooLong {
                    max: MAX_PROTECTED_NAME,
                },
            )?;
            // Keeping at least the minimum means the range runs forward.
            let length = p.end_min.saturating_sub(p.start_min);
            if p.end_min > MIDNIGHT || !(MIN_KEEP_MIN..=length).contains(&p.keep_min) {
                return Err(PlanSettingsError::InvalidProtected {
                    min_keep: MIN_KEEP_MIN,
                });
            }
            Ok(Protected { name, ..p.clone() })
        })
        .collect()
}

/// A stored value, or the default when missing or no longer valid.
fn read<T: for<'de> Deserialize<'de> + Default>(
    db: &Db,
    key: &str,
    valid: impl Fn(&T) -> bool,
) -> Result<T, StorageError> {
    Ok(db
        .get_setting(key)?
        .and_then(|s| serde_json::from_str::<T>(&s).ok())
        .filter(|v| valid(v))
        .unwrap_or_default())
}

pub fn availability(db: &Db) -> Result<Availability, StorageError> {
    read(db, AVAILABILITY_KEY, |a| check_availability(a).is_ok())
}

pub fn prefs(db: &Db) -> Result<Prefs, StorageError> {
    read(db, PREFS_KEY, |p| check_prefs(p).is_ok())
}

pub fn protected(db: &Db) -> Result<Vec<Protected>, StorageError> {
    read(db, PROTECTED_KEY, |p: &Vec<Protected>| {
        check_protected(p).is_ok_and(|c| c == *p)
    })
}

fn json(v: &impl Serialize) -> String {
    serde_json::to_string(v).expect("plain settings serialize")
}

pub fn save_availability(db: &Db, a: &Availability) -> Result<Availability, PlanSettingsError> {
    let a = check_availability(a)?;
    db.set_setting(AVAILABILITY_KEY, &json(&a))?;
    Ok(a)
}

pub fn save_prefs(db: &Db, p: &Prefs) -> Result<Prefs, PlanSettingsError> {
    let p = check_prefs(p)?;
    db.set_setting(PREFS_KEY, &json(&p))?;
    Ok(p)
}

pub fn save_protected(db: &Db, list: &[Protected]) -> Result<Vec<Protected>, PlanSettingsError> {
    let list = check_protected(list)?;
    db.set_setting(PROTECTED_KEY, &json(&list))?;
    Ok(list)
}

// ---- dates that differ ------------------------------------------------------

/// One date that differs from the usual: other windows, or none at all
/// (nothing is planned that day).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Exception {
    /// YYYY-MM-DD.
    pub date: String,
    pub windows: Vec<Window>,
}

const DATE: &str = "%Y-%m-%d";

fn check_date(date: &str, today: NaiveDate) -> Result<NaiveDate, PlanSettingsError> {
    NaiveDate::parse_from_str(date.trim(), DATE)
        .ok()
        .filter(|d| *d >= today && *d <= today + Duration::days(MAX_DAYS_AHEAD))
        .ok_or(PlanSettingsError::InvalidDate {
            max_days: MAX_DAYS_AHEAD,
        })
}

/// Exceptions from `today` on, by date. Past ones are removed first.
pub fn exceptions(db: &Db, today: NaiveDate) -> Result<Vec<Exception>, StorageError> {
    let today = today.format(DATE).to_string();
    let rows: Vec<(String, String)> = db.with(|c| {
        c.execute("DELETE FROM plan_exceptions WHERE date < ?1", [&today])?;
        let mut stmt = c.prepare("SELECT date, windows FROM plan_exceptions ORDER BY date")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?;
    Ok(rows
        .into_iter()
        .filter_map(|(date, windows)| {
            let windows: Vec<Window> = serde_json::from_str(&windows).ok()?;
            check_windows(&windows).ok()?;
            Some(Exception { date, windows })
        })
        .collect())
}

/// Sets (or replaces) the exception for one date.
pub fn set_exception(
    db: &Db,
    e: &Exception,
    today: NaiveDate,
) -> Result<Exception, PlanSettingsError> {
    let date = check_date(&e.date, today)?.format(DATE).to_string();
    let windows = check_windows(&e.windows)?;
    let stored = json(&windows);
    db.with(|c| {
        c.execute(
            "INSERT INTO plan_exceptions (date, windows) VALUES (?1, ?2)
             ON CONFLICT(date) DO UPDATE SET windows = excluded.windows",
            params![date, stored],
        )?;
        Ok(())
    })?;
    Ok(Exception { date, windows })
}

/// `false` if that date had no exception.
pub fn delete_exception(db: &Db, date: &str) -> Result<bool, StorageError> {
    db.with(|c| Ok(c.execute("DELETE FROM plan_exceptions WHERE date = ?1", [date.trim()])? == 1))
}

// ---- commands ----------------------------------------------------------------

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSettings {
    pub availability: Availability,
    pub prefs: Prefs,
    pub protected: Vec<Protected>,
    pub exceptions: Vec<Exception>,
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

#[tauri::command]
pub fn plan_settings_get(db: State<Db>) -> Result<PlanSettings, PlanSettingsError> {
    Ok(PlanSettings {
        availability: availability(&db)?,
        prefs: prefs(&db)?,
        protected: protected(&db)?,
        exceptions: exceptions(&db, today())?,
    })
}

/// Saves the usual times, the limits and the protected times together;
/// nothing is saved if any is invalid.
#[tauri::command]
pub fn plan_settings_set(
    db: State<Db>,
    availability: Availability,
    prefs: Prefs,
    protected: Vec<Protected>,
) -> Result<PlanSettings, PlanSettingsError> {
    save_settings(&db, &availability, &prefs, &protected)
}

pub fn save_settings(
    db: &Db,
    availability: &Availability,
    prefs: &Prefs,
    protected: &[Protected],
) -> Result<PlanSettings, PlanSettingsError> {
    check_availability(availability)?;
    check_prefs(prefs)?;
    check_protected(protected)?;
    Ok(PlanSettings {
        availability: save_availability(db, availability)?,
        prefs: save_prefs(db, prefs)?,
        protected: save_protected(db, protected)?,
        exceptions: exceptions(db, today())?,
    })
}

#[tauri::command]
pub fn plan_exception_set(
    db: State<Db>,
    exception: Exception,
) -> Result<Exception, PlanSettingsError> {
    set_exception(&db, &exception, today())
}

#[tauri::command]
pub fn plan_exception_delete(db: State<Db>, date: String) -> Result<bool, PlanSettingsError> {
    Ok(delete_exception(&db, &date)?)
}

#[cfg(test)]
#[path = "plan_settings_tests.rs"]
mod tests;
