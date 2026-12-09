//! Local log of interceptions and unlocks (SPEC "開放時段規則": every unlock
//! is recorded and shown in the weekly stats). Only the time, the service
//! and the reason are kept: never which other programs were running.
//!
//! The service name is copied so the log still reads right after a service
//! is renamed or deleted.

use chrono::{Local, NaiveDateTime, TimeZone};
use rusqlite::params;
use serde::Serialize;

use crate::open_hours::{Unlock, UnlockLevel, Verdict};
use crate::sessions::local_date;
use crate::storage::{Db, StorageError};
use crate::timer::Millis;

/// Schema v6.
pub const MIGRATION_V6: &str = "CREATE TABLE interceptions (
     id           INTEGER PRIMARY KEY,
     at_ms        INTEGER NOT NULL,
     local_date   TEXT NOT NULL,
     service_id   INTEGER,
     service_name TEXT NOT NULL,
     focus        INTEGER NOT NULL,
     hours        INTEGER NOT NULL,
     closed       INTEGER NOT NULL
 );
 CREATE TABLE unlocks (
     id             INTEGER PRIMARY KEY,
     at_ms          INTEGER NOT NULL,
     local_date     TEXT NOT NULL,
     service_id     INTEGER,
     service_name   TEXT NOT NULL,
     level          TEXT NOT NULL,
     reason         TEXT,
     valid_until_ms INTEGER NOT NULL
 );
 CREATE INDEX unlocks_by_service ON unlocks (service_id, valid_until_ms);";

type Result<T> = std::result::Result<T, StorageError>;

pub fn to_local(ms: Millis) -> NaiveDateTime {
    Local
        .timestamp_millis_opt(ms)
        .earliest()
        .map(|t| t.naive_local())
        .unwrap_or_default()
}

pub fn to_ms(t: NaiveDateTime) -> Millis {
    Local
        .from_local_datetime(&t)
        .earliest()
        .map(|t| t.timestamp_millis())
        .unwrap_or_default()
}

/// A program was stopped (or could not be: `closed` false) at launch.
pub fn record_interception(
    db: &Db,
    at: Millis,
    service_id: Option<i64>,
    service_name: &str,
    why: &Verdict,
    closed: bool,
) -> Result<()> {
    db.with(|c| {
        c.execute(
            "INSERT INTO interceptions
             (at_ms, local_date, service_id, service_name, focus, hours, closed)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                at,
                local_date(at),
                service_id,
                service_name,
                why.focus,
                why.hours,
                closed
            ],
        )?;
        Ok(())
    })
}

fn level_name(level: UnlockLevel) -> &'static str {
    match level {
        UnlockLevel::Lenient => "lenient",
        UnlockLevel::Standard => "standard",
        UnlockLevel::Strict => "strict",
    }
}

/// "仍要開啟": lifts the open-hours limit until `valid_until`.
pub fn record_unlock(
    db: &Db,
    at: Millis,
    service_id: i64,
    service_name: &str,
    level: UnlockLevel,
    reason: Option<&str>,
    valid_until: Millis,
) -> Result<()> {
    let reason = reason.map(str::trim).filter(|r| !r.is_empty());
    db.with(|c| {
        c.execute(
            "INSERT INTO unlocks
             (at_ms, local_date, service_id, service_name, level, reason, valid_until_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                at,
                local_date(at),
                service_id,
                service_name,
                level_name(level),
                reason,
                valid_until
            ],
        )?;
        Ok(())
    })
}

/// Unlocks still in force at `now`.
pub fn active_unlocks(db: &Db, now: Millis) -> Result<Vec<Unlock>> {
    db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT service_id, at_ms, valid_until_ms FROM unlocks
             WHERE service_id IS NOT NULL AND at_ms <= ?1 AND valid_until_ms > ?1",
        )?;
        let rows = stmt.query_map([now], |r| {
            Ok(Unlock {
                service_id: r.get(0)?,
                at: to_local(r.get(1)?),
                valid_until: to_local(r.get(2)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

/// Counts for the weekly stats: (interceptions, unlocks) per local date.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayCounts {
    pub date: String,
    pub interceptions: u32,
    pub unlocks: u32,
}

pub fn counts_between(db: &Db, from: &str, to: &str) -> Result<Vec<DayCounts>> {
    db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT d, SUM(i), SUM(u) FROM (
                 SELECT local_date AS d, 1 AS i, 0 AS u FROM interceptions
                 UNION ALL
                 SELECT local_date AS d, 0 AS i, 1 AS u FROM unlocks
             ) WHERE d BETWEEN ?1 AND ?2 GROUP BY d ORDER BY d",
        )?;
        let rows = stmt.query_map([from, to], |r| {
            Ok(DayCounts {
                date: r.get(0)?,
                interceptions: r.get(1)?,
                unlocks: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, h: u32) -> Millis {
        to_ms(
            chrono::NaiveDate::from_ymd_opt(2025, 1, day)
                .unwrap()
                .and_hms_opt(h, 0, 0)
                .unwrap(),
        )
    }

    #[test]
    fn local_time_round_trips() {
        let ms = at(3, 10);
        assert_eq!(to_ms(to_local(ms)), ms);
    }

    #[test]
    fn unlocks_are_active_only_inside_their_window() {
        let db = Db::open_in_memory().unwrap();
        record_unlock(
            &db,
            at(3, 10),
            7,
            "原神",
            UnlockLevel::Strict,
            Some(" 朋友 "),
            at(3, 18),
        )
        .unwrap();
        assert!(active_unlocks(&db, at(3, 9)).unwrap().is_empty());
        let now = active_unlocks(&db, at(3, 12)).unwrap();
        assert_eq!(now.len(), 1);
        assert_eq!(now[0].service_id, 7);
        assert_eq!(now[0].valid_until, to_local(at(3, 18)));
        assert!(active_unlocks(&db, at(3, 18)).unwrap().is_empty());
        let reason: Option<String> = db
            .with(|c| Ok(c.query_row("SELECT reason FROM unlocks", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(reason.as_deref(), Some("朋友"));
    }

    #[test]
    fn daily_counts_cover_interceptions_and_unlocks() {
        let db = Db::open_in_memory().unwrap();
        let hours = Verdict {
            focus: false,
            hours: true,
        };
        record_interception(&db, at(3, 10), Some(7), "原神", &hours, true).unwrap();
        record_interception(&db, at(3, 11), Some(7), "原神", &hours, false).unwrap();
        record_unlock(
            &db,
            at(3, 11),
            7,
            "原神",
            UnlockLevel::Lenient,
            None,
            at(3, 18),
        )
        .unwrap();
        record_interception(&db, at(5, 9), None, "已刪除", &hours, true).unwrap();
        let counts = counts_between(&db, "2025-01-01", "2025-01-07").unwrap();
        assert_eq!(
            counts,
            vec![
                DayCounts {
                    date: "2025-01-03".into(),
                    interceptions: 2,
                    unlocks: 1
                },
                DayCounts {
                    date: "2025-01-05".into(),
                    interceptions: 1,
                    unlocks: 0
                },
            ]
        );
    }
}
