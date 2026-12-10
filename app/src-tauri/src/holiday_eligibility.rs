//! Blocking holiday eligibility (SPEC 開放時段規則): a calendar holiday counts
//! as a day off for open hours only if it was already a holiday before that
//! day began, in local time. Otherwise adding a 假日 event, changing an
//! event's category or adding a keyword rule would open a service at once.
//!
//! This is a separate idea from the calendar's own holidays
//! (`calendar_store::holidays_between`), which take effect at once and are
//! what the daily planner uses. A day is eligible only while it is still a
//! calendar holiday, so taking a holiday away restores the limits at once,
//! even if the record here is out of date.

use std::collections::BTreeSet;

use chrono::{Duration, Local, NaiveDate, NaiveDateTime};
use rusqlite::params;

use crate::calendar_store::{self, local_instant, local_midnight};
use crate::open_hours::Holidays;
use crate::storage::{Db, StorageError};
use crate::timer::Millis;

pub const MIGRATION_V10: &str = "CREATE TABLE holiday_marks (
         date     TEXT PRIMARY KEY,
         since_ms INTEGER NOT NULL
     );";

/// How far ahead holidays are recorded. Own all-day events last at most a
/// year, and a holiday is recorded long before its day comes.
const AHEAD_DAYS: i64 = 400;

const DATE: &str = "%Y-%m-%d";

fn ymd(d: NaiveDate) -> String {
    d.format(DATE).to_string()
}

/// Records when each calendar holiday from yesterday to `AHEAD_DAYS` ahead
/// first became one. A day already recorded keeps its time, so importing the
/// same data again changes nothing. A day that is no longer a holiday is
/// forgotten, so making it one again starts over. Past days are dropped.
pub fn sync(db: &Db, today: NaiveDate, now: Millis) -> Result<(), StorageError> {
    let from = today - Duration::days(1);
    let to = today + Duration::days(AHEAD_DAYS);
    let days = calendar_store::holidays_between(db, from, to)?;
    db.with(|c| {
        let tx = c.transaction()?;
        let recorded: Vec<String> = {
            let mut stmt = tx.prepare("SELECT date FROM holiday_marks")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for date in recorded {
            let keep = NaiveDate::parse_from_str(&date, DATE)
                .is_ok_and(|d| d >= from && (d >= to || days.contains(&d)));
            if !keep {
                tx.execute("DELETE FROM holiday_marks WHERE date = ?1", [&date])?;
            }
        }
        for d in &days {
            tx.execute(
                "INSERT OR IGNORE INTO holiday_marks (date, since_ms) VALUES (?1, ?2)",
                params![ymd(*d), now],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

/// `sync` at the current time. A failure only means new holidays are not
/// recorded yet, which is the stricter side.
pub fn sync_now(db: &Db) {
    let _ = sync(
        db,
        Local::now().date_naive(),
        chrono::Utc::now().timestamp_millis(),
    );
}

/// Days from `from` (inclusive) to `to` (exclusive) that open hours may
/// treat as holidays: calendar holidays right now that were recorded before
/// their day began. `local` turns a local wall-clock time into an instant.
pub fn eligible_between(
    db: &Db,
    from: NaiveDate,
    to: NaiveDate,
    local: impl Fn(NaiveDateTime) -> Option<Millis>,
) -> Result<BTreeSet<NaiveDate>, StorageError> {
    let current = calendar_store::holidays_between(db, from, to)?;
    let marks: Vec<(String, Millis)> = db.with(|c| {
        let mut stmt =
            c.prepare("SELECT date, since_ms FROM holiday_marks WHERE date >= ?1 AND date < ?2")?;
        let rows = stmt.query_map(params![ymd(from), ymd(to)], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?;
    Ok(marks
        .into_iter()
        .filter_map(|(date, since)| {
            let d = NaiveDate::parse_from_str(&date, DATE).ok()?;
            (current.contains(&d) && since < local_midnight(d, &local)).then_some(d)
        })
        .collect())
}

/// The eligible holidays the open-hours rules may look at on `today`: from
/// yesterday (a window crossing midnight) to a week ahead (the next
/// opening). None if the calendar cannot be read: weekends still count.
pub fn near(db: &Db, today: NaiveDate) -> Holidays {
    eligible_between(
        db,
        today - Duration::days(1),
        today + Duration::days(8),
        local_instant,
    )
    .map(Holidays::new)
    .unwrap_or_default()
}

#[cfg(test)]
#[path = "holiday_eligibility_tests.rs"]
mod tests;
