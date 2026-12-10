//! F1 session log: completed focus sessions, early ends, sleep interruptions and
//! skipped breaks, stored locally for "rounds completed today" (F18 intercept
//! screen) and later statistics (F10).
//!
//! Each row keeps the local calendar date it happened on, so "today" queries
//! need no time zone math and stay correct across DST changes.

use chrono::{Local, TimeZone};
use rusqlite::params;

use crate::storage::{Db, Result};
use crate::timer::{Event, Millis, Phase};

/// v7: time focused in each round. Rows from before this are left `NULL`:
/// they still count as rounds, but their time is unknown.
pub const MIGRATION_V7: &str = "ALTER TABLE sessions ADD COLUMN focused_ms INTEGER;";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    FocusCompleted,
    FocusEndedEarly,
    FocusInterrupted,
    BreakSkipped,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::FocusCompleted => "focusCompleted",
            Self::FocusEndedEarly => "focusEndedEarly",
            Self::FocusInterrupted => "focusInterrupted",
            Self::BreakSkipped => "breakSkipped",
        }
    }
}

/// One loggable record: when, what, and the time involved (remaining time for
/// early ends and skips, sleep length for interruptions, 0 for completions).
#[derive(Debug, PartialEq, Eq)]
pub struct Record {
    pub at: Millis,
    pub kind: Kind,
    pub amount_ms: Millis,
    /// Time focused in the round (`None` for a skipped break).
    pub focused_ms: Option<Millis>,
}

/// Picks the events worth logging. Pure, so it is tested without a database.
pub fn records_from(events: &[Event]) -> Vec<Record> {
    events
        .iter()
        .filter_map(|e| match *e {
            Event::PhaseCompleted {
                phase: Phase::Focus,
                at,
                length_ms,
            } => Some(Record {
                at,
                kind: Kind::FocusCompleted,
                amount_ms: 0,
                focused_ms: Some(length_ms),
            }),
            Event::FocusEndedEarly {
                at,
                remaining_ms,
                focused_ms,
            } => Some(Record {
                at,
                kind: Kind::FocusEndedEarly,
                amount_ms: remaining_ms,
                focused_ms: Some(focused_ms),
            }),
            Event::FocusInterrupted {
                at,
                slept_ms,
                focused_ms,
            } => Some(Record {
                at,
                kind: Kind::FocusInterrupted,
                amount_ms: slept_ms,
                focused_ms: Some(focused_ms),
            }),
            Event::BreakSkipped {
                at, remaining_ms, ..
            } => Some(Record {
                at,
                kind: Kind::BreakSkipped,
                amount_ms: remaining_ms,
                focused_ms: None,
            }),
            _ => None,
        })
        .collect()
}

/// Local calendar date (YYYY-MM-DD) of a wall-clock timestamp.
pub fn local_date(at: Millis) -> String {
    Local
        .timestamp_millis_opt(at)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

pub fn record(db: &Db, events: &[Event]) -> Result<()> {
    let records = records_from(events);
    if records.is_empty() {
        return Ok(());
    }
    db.with(|c| {
        let tx = c.transaction()?;
        for r in &records {
            tx.execute(
                "INSERT INTO sessions (at_ms, local_date, kind, amount_ms, focused_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    r.at,
                    local_date(r.at),
                    r.kind.as_str(),
                    r.amount_ms,
                    r.focused_ms
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

/// Number of completed focus sessions on a local date (YYYY-MM-DD).
pub fn focus_completed_on(db: &Db, date: &str) -> Result<u32> {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*) FROM sessions WHERE local_date = ?1 AND kind = 'focusCompleted'",
            [date],
            |r| r.get(0),
        )?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_only_loggable_events() {
        let events = [
            Event::PhaseStarted {
                phase: Phase::Focus,
                at: 1,
                ends_at: 2,
            },
            Event::PhaseCompleted {
                phase: Phase::Focus,
                at: 2,
                length_ms: 2,
            },
            Event::PhaseCompleted {
                phase: Phase::ShortBreak,
                at: 3,
                length_ms: 3,
            },
            Event::FocusEndedEarly {
                at: 4,
                remaining_ms: 40,
                focused_ms: 4,
            },
            Event::FocusInterrupted {
                at: 5,
                slept_ms: 50,
                focused_ms: 5,
            },
            Event::BreakSkipped {
                phase: Phase::LongBreak,
                at: 6,
                remaining_ms: 60,
            },
            Event::Stopped { at: 7 },
        ];
        let kinds: Vec<Kind> = records_from(&events).into_iter().map(|r| r.kind).collect();
        assert_eq!(
            kinds,
            [
                Kind::FocusCompleted,
                Kind::FocusEndedEarly,
                Kind::FocusInterrupted,
                Kind::BreakSkipped
            ]
        );
    }

    #[test]
    fn counts_completed_focus_per_local_day() {
        let db = Db::open_in_memory().unwrap();
        let now = Local::now().timestamp_millis();
        let yesterday = now - 24 * 60 * 60 * 1000;
        record(
            &db,
            &[
                Event::PhaseCompleted {
                    phase: Phase::Focus,
                    at: now,
                    length_ms: 1,
                },
                Event::PhaseCompleted {
                    phase: Phase::Focus,
                    at: now,
                    length_ms: 1,
                },
                Event::FocusEndedEarly {
                    at: now,
                    remaining_ms: 1,
                    focused_ms: 1,
                },
                Event::PhaseCompleted {
                    phase: Phase::Focus,
                    at: yesterday,
                    length_ms: 1,
                },
            ],
        )
        .unwrap();
        assert_eq!(focus_completed_on(&db, &local_date(now)).unwrap(), 2);
        assert_eq!(focus_completed_on(&db, &local_date(yesterday)).unwrap(), 1);
    }
}
