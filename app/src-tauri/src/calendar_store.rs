//! Imported calendars: read-only local copies of .ics files.
//!
//! Importing never connects anywhere: the user picks a file, it is read once
//! and the events are copied into the local database. Re-importing into the
//! same calendar replaces all of its events, so events removed at the source
//! (a cancelled class) disappear here too.
//!
//! Timed events are stored as instants (ms since the epoch, UTC); all-day
//! events as local dates with an exclusive end, so a holiday stays on its
//! date whatever the time zone.

use std::collections::BTreeSet;

use chrono::{Duration, Local, NaiveDate, NaiveDateTime, TimeZone};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use crate::calendar_rules::{self, Category};
use crate::holiday_eligibility;
use crate::ics::{self, When};
use crate::storage::{Db, StorageError};
use crate::timer::Millis;

/// v8: imported calendars and their events.
pub const MIGRATION_V8: &str = "CREATE TABLE calendars (
         id          INTEGER PRIMARY KEY,
         name        TEXT NOT NULL,
         imported_ms INTEGER NOT NULL
     );
     CREATE TABLE calendar_events (
         id          INTEGER PRIMARY KEY,
         calendar_id INTEGER NOT NULL REFERENCES calendars (id) ON DELETE CASCADE,
         uid         TEXT NOT NULL,
         title       TEXT NOT NULL,
         location    TEXT NOT NULL,
         start_ms    INTEGER,
         end_ms      INTEGER,
         start_date  TEXT,
         end_date    TEXT,
         UNIQUE (calendar_id, uid),
         CHECK ((start_ms IS NULL) = (start_date IS NOT NULL))
     );
     CREATE INDEX calendar_events_by_time ON calendar_events (start_ms, end_ms);
     CREATE INDEX calendar_events_by_date ON calendar_events (start_date, end_date);";

/// v9: keyword rules, the user's own calendar ("manual", never replaced by an
/// import), and a category an event can carry itself (the user's own events).
pub const MIGRATION_V9: &str = "CREATE TABLE calendar_rules (
         position INTEGER PRIMARY KEY,
         keyword  TEXT NOT NULL,
         category TEXT NOT NULL
     );
     ALTER TABLE calendars ADD COLUMN manual INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE calendar_events ADD COLUMN category TEXT;";

/// Calendar names are cut to this many characters.
pub const MAX_NAME: usize = 60;

pub type CalendarId = i64;

/// When an event happens, as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Span {
    Timed { start_ms: Millis, end_ms: Millis },
    AllDay { start: NaiveDate, end: NaiveDate },
}

/// Turns a parsed time into a stored one. `local` gives the instant of a
/// wall-clock time on this machine; passed in so tests need no time zone.
pub fn span(e: &ics::Event, local: impl Fn(NaiveDateTime) -> Option<Millis>) -> Option<Span> {
    // A wall-clock time that does not exist (skipped by a DST change) is
    // read as one hour later, the way clocks moved.
    let instant = |w: When| match w {
        When::Utc(ms) => Some(ms),
        When::Floating(dt) => local(dt).or_else(|| local(dt + Duration::hours(1))),
        When::Date(_) => None,
    };
    match (e.start, e.end) {
        (When::Date(start), When::Date(end)) => Some(Span::AllDay { start, end }),
        (s, e) => {
            let (start_ms, end_ms) = (instant(s)?, instant(e)?);
            Some(Span::Timed {
                start_ms,
                end_ms: end_ms.max(start_ms),
            })
        }
    }
}

/// The instant of a wall-clock time in the machine's time zone; the earlier
/// one when the time occurs twice (DST ending).
pub fn local_instant(dt: NaiveDateTime) -> Option<Millis> {
    Local
        .from_local_datetime(&dt)
        .earliest()
        .map(|t| t.timestamp_millis())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: CalendarId,
    pub name: String,
    pub imported_ms: Millis,
    pub events: u32,
    /// The user's own events, edited in the app rather than imported.
    pub manual: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedCounts {
    pub recurring: usize,
    pub time_zone: usize,
    pub cancelled: usize,
    pub invalid: usize,
}

impl From<ics::Skipped> for SkippedCounts {
    fn from(s: ics::Skipped) -> Self {
        Self {
            recurring: s.recurring,
            time_zone: s.time_zone,
            cancelled: s.cancelled,
            invalid: s.invalid,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSummary {
    pub calendar: Calendar,
    pub skipped: SkippedCounts,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CalendarError {
    /// Larger than `ics::MAX_BYTES`.
    TooLarge {
        max_mb: usize,
    },
    /// Not an iCalendar file.
    NotCalendar,
    /// The file could not be read.
    Unreadable,
    /// The calendar to replace no longer exists, or holds the user's own
    /// events (never replaced by an import).
    UnknownCalendar,
    /// A date that is not YYYY-MM-DD.
    InvalidDate,
    /// The user's own event: a title of 1 to `max` characters is required.
    InvalidTitle {
        max: usize,
    },
    LocationTooLong {
        max: usize,
    },
    /// Missing times, an end before the start, or longer than `max_days`.
    InvalidTime {
        max_days: i64,
    },
    /// "Hidden" is for imported events only.
    InvalidCategory,
    /// The event does not exist or is not one of the user's own.
    NotEditable,
    Storage {
        message: String,
    },
}

impl From<StorageError> for CalendarError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

impl From<rusqlite::Error> for CalendarError {
    fn from(e: rusqlite::Error) -> Self {
        StorageError::from(e).into()
    }
}

impl From<ics::IcsError> for CalendarError {
    fn from(e: ics::IcsError) -> Self {
        match e {
            ics::IcsError::TooLarge => Self::TooLarge {
                max_mb: ics::MAX_BYTES / (1024 * 1024),
            },
            ics::IcsError::NotCalendar => Self::NotCalendar,
        }
    }
}

/// Where an import goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A new calendar with this name.
    New(String),
    /// Replace every event of an existing calendar; its name is kept.
    Replace(CalendarId),
}

pub fn clean_name(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .filter(|&c| !is_stripped(c))
        .take(MAX_NAME)
        .collect();
    if name.is_empty() {
        "行事曆".to_string()
    } else {
        name
    }
}

/// Stores `parsed` into `target` in one transaction. Events whose time cannot
/// be placed are counted as invalid.
pub fn import(
    db: &Db,
    target: Target,
    parsed: &ics::Parsed,
    now: Millis,
    local: impl Fn(NaiveDateTime) -> Option<Millis>,
) -> Result<ImportSummary, CalendarError> {
    let mut skipped = parsed.skipped;
    let rows: Vec<(&ics::Event, Span)> = parsed
        .events
        .iter()
        .filter_map(|e| match span(e, &local) {
            Some(s) => Some((e, s)),
            None => {
                skipped.invalid += 1;
                None
            }
        })
        .collect();

    let id = db.with(|c| {
        let tx = c.transaction()?;
        let id = match &target {
            Target::New(name) => {
                tx.execute(
                    "INSERT INTO calendars (name, imported_ms) VALUES (?1, ?2)",
                    params![clean_name(name), now],
                )?;
                Some(tx.last_insert_rowid())
            }
            Target::Replace(id) => {
                let found = tx.execute(
                    "UPDATE calendars SET imported_ms = ?2 WHERE id = ?1 AND manual = 0",
                    params![id, now],
                )?;
                if found == 1 {
                    tx.execute("DELETE FROM calendar_events WHERE calendar_id = ?1", [id])?;
                    Some(*id)
                } else {
                    None
                }
            }
        };
        let Some(id) = id else {
            return Ok(None);
        };
        {
            // The same id twice in one file: the later one wins.
            let mut insert = tx.prepare(
                "INSERT INTO calendar_events
                     (calendar_id, uid, title, location, start_ms, end_ms, start_date, end_date)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (calendar_id, uid) DO UPDATE SET
                     title = excluded.title, location = excluded.location,
                     start_ms = excluded.start_ms, end_ms = excluded.end_ms,
                     start_date = excluded.start_date, end_date = excluded.end_date",
            )?;
            for (e, s) in &rows {
                let (start_ms, end_ms, start_date, end_date) = match *s {
                    Span::Timed { start_ms, end_ms } => (Some(start_ms), Some(end_ms), None, None),
                    Span::AllDay { start, end } => (
                        None,
                        None,
                        Some(start.format("%Y-%m-%d").to_string()),
                        Some(end.format("%Y-%m-%d").to_string()),
                    ),
                };
                insert.execute(params![
                    id, e.uid, e.title, e.location, start_ms, end_ms, start_date, end_date
                ])?;
            }
        }
        tx.commit()?;
        Ok(Some(id))
    })?;
    let id = id.ok_or(CalendarError::UnknownCalendar)?;
    let calendar = get(db, id)?.ok_or(CalendarError::UnknownCalendar)?;
    Ok(ImportSummary {
        calendar,
        skipped: skipped.into(),
    })
}

const SELECT_CALENDAR: &str = "SELECT c.id, c.name, c.imported_ms,
            (SELECT COUNT(*) FROM calendar_events e WHERE e.calendar_id = c.id),
            c.manual
     FROM calendars c";

fn calendar_row(r: &rusqlite::Row) -> rusqlite::Result<Calendar> {
    Ok(Calendar {
        id: r.get(0)?,
        name: r.get(1)?,
        imported_ms: r.get(2)?,
        events: r.get(3)?,
        manual: r.get(4)?,
    })
}

pub fn get(db: &Db, id: CalendarId) -> Result<Option<Calendar>, StorageError> {
    db.with(|c| {
        Ok(c.query_row(
            &format!("{SELECT_CALENDAR} WHERE c.id = ?1"),
            [id],
            calendar_row,
        )
        .optional()?)
    })
}

pub fn list(db: &Db) -> Result<Vec<Calendar>, StorageError> {
    db.with(|c| {
        let mut stmt = c.prepare(&format!("{SELECT_CALENDAR} ORDER BY c.manual DESC, c.id"))?;
        let rows = stmt.query_map([], calendar_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

/// Renames a calendar; the stored name, or `None` if there is no such calendar.
pub fn rename(db: &Db, id: CalendarId, name: &str) -> Result<Option<String>, StorageError> {
    let name = clean_name(name);
    db.with(|c| {
        let found = c.execute(
            "UPDATE calendars SET name = ?2 WHERE id = ?1",
            params![id, name],
        )?;
        Ok((found == 1).then_some(name))
    })
}

/// Deletes a calendar and its events. `false` if there was no such calendar.
pub fn delete(db: &Db, id: CalendarId) -> Result<bool, StorageError> {
    db.with(|c| Ok(c.execute("DELETE FROM calendars WHERE id = ?1", [id])? == 1))
}

/// An event as shown in the calendar window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShownEvent {
    pub id: i64,
    pub calendar_id: CalendarId,
    pub title: String,
    pub location: String,
    pub category: Category,
    /// Whether the event takes up time (drawn as a block, avoided by the planner).
    pub takes_time: bool,
    /// The user's own event, which can be edited.
    pub editable: bool,
    pub all_day: bool,
    /// Timed events: the instants (ms since the epoch).
    pub start_ms: Option<Millis>,
    pub end_ms: Option<Millis>,
    /// All-day events: local dates (YYYY-MM-DD), the end exclusive.
    pub start_date: Option<String>,
    pub end_date: Option<String>,
}

/// Midnight of a local date on this machine (one hour later if a DST change
/// skips midnight).
pub(crate) fn local_midnight(
    day: NaiveDate,
    local: &impl Fn(NaiveDateTime) -> Option<Millis>,
) -> Millis {
    let midnight = day.and_hms_opt(0, 0, 0).unwrap_or_default();
    local(midnight)
        .or_else(|| local(midnight + Duration::hours(1)))
        .unwrap_or_else(|| midnight.and_utc().timestamp_millis())
}

/// Events that overlap the local days `from` (inclusive) to `to`
/// (exclusive), sorted with the current rules; hidden ones are left out.
pub fn events_between(
    db: &Db,
    from: NaiveDate,
    to: NaiveDate,
    local: impl Fn(NaiveDateTime) -> Option<Millis>,
) -> Result<Vec<ShownEvent>, StorageError> {
    let rules = calendar_rules::load(db)?;
    let (from_ms, to_ms) = (local_midnight(from, &local), local_midnight(to, &local));
    let (from_day, to_day) = (
        from.format("%Y-%m-%d").to_string(),
        to.format("%Y-%m-%d").to_string(),
    );
    type Row = (
        i64,
        CalendarId,
        String,
        String,
        Option<Millis>,
        Option<Millis>,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
    );
    let rows: Vec<Row> = db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT e.id, e.calendar_id, e.title, e.location, e.start_ms, e.end_ms,
                    e.start_date, e.end_date, e.category, k.manual
             FROM calendar_events e JOIN calendars k ON k.id = e.calendar_id
             WHERE (e.start_ms IS NOT NULL AND e.start_ms < ?2
                    AND (e.end_ms > ?1 OR e.start_ms >= ?1))
                OR (e.start_date IS NOT NULL AND e.start_date < ?4 AND e.end_date > ?3)
             ORDER BY COALESCE(e.start_date, ''), e.start_ms, e.id",
        )?;
        let rows = stmt.query_map(params![from_ms, to_ms, from_day, to_day], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(
                id,
                calendar_id,
                title,
                location,
                start_ms,
                end_ms,
                start_date,
                end_date,
                own,
                manual,
            )| {
                let all_day = start_date.is_some();
                let category = own
                    .as_deref()
                    .and_then(Category::parse)
                    .unwrap_or_else(|| calendar_rules::classify(&title, all_day, &rules));
                (category != Category::Hidden).then_some(ShownEvent {
                    id,
                    calendar_id,
                    title,
                    location,
                    category,
                    takes_time: category.takes_time(),
                    editable: manual,
                    all_day,
                    start_ms,
                    end_ms,
                    start_date,
                    end_date,
                })
            },
        )
        .collect())
}

/// Calendar holidays: the days of all-day 假日 events from `from`
/// (inclusive) to `to` (exclusive), with the current rules, in effect at
/// once. Timed 假日 events do not make a day off. Open hours use only the
/// eligible ones (`holiday_eligibility`).
pub fn holidays_between(
    db: &Db,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<BTreeSet<NaiveDate>, StorageError> {
    let events = events_between(db, from, to, local_instant)?;
    let mut days = BTreeSet::new();
    for e in events {
        if e.category != Category::Holiday {
            continue;
        }
        let (Some(start), Some(end)) = (e.start_date, e.end_date) else {
            continue;
        };
        let (Ok(start), Ok(end)) = (
            NaiveDate::parse_from_str(&start, "%Y-%m-%d"),
            NaiveDate::parse_from_str(&end, "%Y-%m-%d"),
        ) else {
            continue;
        };
        let mut d = start.max(from);
        while d < end.min(to) {
            days.insert(d);
            d += Duration::days(1);
        }
    }
    Ok(days)
}

/// Reads and parses a picked file, refusing large ones before reading them.
pub fn read_file(path: &std::path::Path) -> Result<ics::Parsed, CalendarError> {
    let size = std::fs::metadata(path)
        .map_err(|_| CalendarError::Unreadable)?
        .len();
    if size > ics::MAX_BYTES as u64 {
        return Err(ics::IcsError::TooLarge.into());
    }
    let bytes = std::fs::read(path).map_err(|_| CalendarError::Unreadable)?;
    Ok(ics::parse(&String::from_utf8_lossy(&bytes))?)
}

#[tauri::command]
pub fn calendar_list(db: State<Db>) -> Result<Vec<Calendar>, CalendarError> {
    Ok(list(&db)?)
}

/// Opens the file picker and imports the chosen .ics file into a new
/// calendar, or in place of the events of `replace`. `None` if the user
/// cancelled.
#[tauri::command]
pub async fn calendar_import(
    app: AppHandle,
    db: State<'_, Db>,
    replace: Option<CalendarId>,
) -> Result<Option<ImportSummary>, CalendarError> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("選擇要匯入的行事曆")
            .add_filter("iCalendar 行事曆", &["ics", "ical", "ifb", "icalendar"])
            .blocking_pick_file()
    })
    .await
    .map_err(|_| CalendarError::Unreadable)?;
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    let parsed = read_file(&path)?;
    let target = match replace {
        Some(id) => Target::Replace(id),
        None => Target::New(
            parsed
                .name
                .clone()
                .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .unwrap_or_default(),
        ),
    };
    let now = chrono::Utc::now().timestamp_millis();
    let summary = import(&db, target, &parsed, now, local_instant)?;
    holiday_eligibility::sync_now(&db);
    Ok(Some(summary))
}

/// The seven days from `start` (YYYY-MM-DD, normally a Monday).
#[tauri::command]
pub fn calendar_week(db: State<Db>, start: String) -> Result<Vec<ShownEvent>, CalendarError> {
    let from =
        NaiveDate::parse_from_str(&start, "%Y-%m-%d").map_err(|_| CalendarError::InvalidDate)?;
    Ok(events_between(
        &db,
        from,
        from + Duration::days(7),
        local_instant,
    )?)
}

#[tauri::command]
pub fn calendar_rename(
    db: State<Db>,
    id: CalendarId,
    name: String,
) -> Result<String, CalendarError> {
    rename(&db, id, &name)?.ok_or(CalendarError::UnknownCalendar)
}

#[tauri::command]
pub fn calendar_delete(db: State<Db>, id: CalendarId) -> Result<bool, CalendarError> {
    let deleted = delete(&db, id)?;
    holiday_eligibility::sync_now(&db);
    Ok(deleted)
}

pub const MAX_TITLE: usize = 100;
pub const MAX_LOCATION: usize = 100;
/// Longest own event: two weeks when timed, a year when all-day.
pub const MAX_TIMED_DAYS: i64 = 14;
pub const MAX_ALL_DAY_DAYS: i64 = 366;
/// Name of the calendar holding the user's own events.
pub const OWN_CALENDAR: &str = "我的行程";

/// An event the user adds or edits themselves.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnEvent {
    pub title: String,
    #[serde(default)]
    pub location: String,
    pub category: Category,
    pub all_day: bool,
    #[serde(default)]
    pub start_ms: Option<Millis>,
    #[serde(default)]
    pub end_ms: Option<Millis>,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
}

/// An own event, checked and ready to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedEvent {
    pub title: String,
    pub location: String,
    pub category: Category,
    pub span: Span,
}

/// Characters no stored text keeps: control characters (line breaks
/// included) and the bidirectional embedding, override and isolate marks
/// (U+202A–U+202E, U+2066–U+2069), which can make text read differently
/// from what was stored. Every text input uses this one rule.
pub(crate) fn is_stripped(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Text without stripped characters, trimmed; `None` if longer than `max`
/// Unicode code points (not what a reader sees as one character: an emoji
/// made of several code points counts as several).
pub(crate) fn clean_text(s: &str, max: usize) -> Option<String> {
    let s: String = s.chars().filter(|&c| !is_stripped(c)).collect();
    let s = s.trim();
    (s.chars().count() <= max).then(|| s.to_string())
}

/// Checks an own event. A deadline may be a single instant; anything else
/// timed must end after it starts.
pub fn check(e: &OwnEvent) -> Result<CheckedEvent, CalendarError> {
    let title = clean_text(&e.title, MAX_TITLE)
        .filter(|t| !t.is_empty())
        .ok_or(CalendarError::InvalidTitle { max: MAX_TITLE })?;
    let location = clean_text(&e.location, MAX_LOCATION)
        .ok_or(CalendarError::LocationTooLong { max: MAX_LOCATION })?;
    if e.category == Category::Hidden {
        return Err(CalendarError::InvalidCategory);
    }
    let span = if e.all_day {
        let date = |d: &Option<String>| {
            d.as_deref()
                .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        };
        let bad = CalendarError::InvalidTime {
            max_days: MAX_ALL_DAY_DAYS,
        };
        let (start, end) = (date(&e.start_date), date(&e.end_date));
        let (Some(start), Some(end)) = (start, end) else {
            return Err(bad);
        };
        let days = (end - start).num_days();
        if !(1..=MAX_ALL_DAY_DAYS).contains(&days) {
            return Err(bad);
        }
        Span::AllDay { start, end }
    } else {
        let bad = CalendarError::InvalidTime {
            max_days: MAX_TIMED_DAYS,
        };
        let (Some(start_ms), Some(end_ms)) = (e.start_ms, e.end_ms) else {
            return Err(bad);
        };
        let length = end_ms - start_ms;
        let min = if e.category == Category::Deadline {
            0
        } else {
            1
        };
        if !(min..=MAX_TIMED_DAYS * 24 * 3_600_000).contains(&length) {
            return Err(bad);
        }
        Span::Timed { start_ms, end_ms }
    };
    Ok(CheckedEvent {
        title,
        location,
        category: e.category,
        span,
    })
}

fn span_columns(
    s: Span,
) -> (
    Option<Millis>,
    Option<Millis>,
    Option<String>,
    Option<String>,
) {
    match s {
        Span::Timed { start_ms, end_ms } => (Some(start_ms), Some(end_ms), None, None),
        Span::AllDay { start, end } => (
            None,
            None,
            Some(start.format("%Y-%m-%d").to_string()),
            Some(end.format("%Y-%m-%d").to_string()),
        ),
    }
}

/// Adds an own event, creating the own calendar the first time.
pub fn add_own(db: &Db, e: &CheckedEvent) -> Result<i64, StorageError> {
    let (start_ms, end_ms, start_date, end_date) = span_columns(e.span);
    db.with(|c| {
        let tx = c.transaction()?;
        let existing: Option<CalendarId> = tx
            .query_row("SELECT id FROM calendars WHERE manual = 1 ORDER BY id LIMIT 1", [], |r| {
                r.get(0)
            })
            .optional()?;
        let calendar = match existing {
            Some(id) => id,
            None => {
                tx.execute(
                    "INSERT INTO calendars (name, imported_ms, manual) VALUES (?1, 0, 1)",
                    [OWN_CALENDAR],
                )?;
                tx.last_insert_rowid()
            }
        };
        // The id is only known after the insert; a unique placeholder first.
        tx.execute(
            "INSERT INTO calendar_events
                 (calendar_id, uid, title, location, start_ms, end_ms, start_date, end_date, category)
             VALUES (?1, 'own:new', ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                calendar,
                e.title,
                e.location,
                start_ms,
                end_ms,
                start_date,
                end_date,
                e.category.as_str()
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "UPDATE calendar_events SET uid = 'own:' || id WHERE id = ?1",
            [id],
        )?;
        tx.commit()?;
        Ok(id)
    })
}

const OWN_ONLY: &str = "calendar_id IN (SELECT id FROM calendars WHERE manual = 1)";

/// Changes an own event; `false` if there is no such own event.
pub fn update_own(db: &Db, id: i64, e: &CheckedEvent) -> Result<bool, StorageError> {
    let (start_ms, end_ms, start_date, end_date) = span_columns(e.span);
    db.with(|c| {
        Ok(c.execute(
            &format!(
                "UPDATE calendar_events SET title = ?2, location = ?3, start_ms = ?4, end_ms = ?5,
                     start_date = ?6, end_date = ?7, category = ?8
                 WHERE id = ?1 AND {OWN_ONLY}"
            ),
            params![
                id,
                e.title,
                e.location,
                start_ms,
                end_ms,
                start_date,
                end_date,
                e.category.as_str()
            ],
        )? == 1)
    })
}

/// Deletes an own event; `false` if there is no such own event.
pub fn delete_own(db: &Db, id: i64) -> Result<bool, StorageError> {
    db.with(|c| {
        Ok(c.execute(
            &format!("DELETE FROM calendar_events WHERE id = ?1 AND {OWN_ONLY}"),
            [id],
        )? == 1)
    })
}

#[tauri::command]
pub fn calendar_own_add(db: State<Db>, event: OwnEvent) -> Result<i64, CalendarError> {
    let id = add_own(&db, &check(&event)?)?;
    holiday_eligibility::sync_now(&db);
    Ok(id)
}

#[tauri::command]
pub fn calendar_own_update(db: State<Db>, id: i64, event: OwnEvent) -> Result<(), CalendarError> {
    if update_own(&db, id, &check(&event)?)? {
        holiday_eligibility::sync_now(&db);
        Ok(())
    } else {
        Err(CalendarError::NotEditable)
    }
}

#[tauri::command]
pub fn calendar_own_delete(db: State<Db>, id: i64) -> Result<(), CalendarError> {
    if delete_own(&db, id)? {
        holiday_eligibility::sync_now(&db);
        Ok(())
    } else {
        Err(CalendarError::NotEditable)
    }
}

#[cfg(test)]
#[path = "calendar_store_tests.rs"]
mod tests;
