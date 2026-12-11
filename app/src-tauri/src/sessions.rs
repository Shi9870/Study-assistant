//! F1 session log: completed focus sessions, early ends, sleep interruptions and
//! skipped breaks, stored locally for "rounds completed today" (F18 intercept
//! screen) and later statistics (F10).
//!
//! Each row keeps the local calendar date it happened on, so "today" queries
//! need no time zone math and stay correct across DST changes.
//!
//! Focus rows carry the task the round was started for (`focus_task`), so
//! a task's progress counts the rounds actually completed for it. Rows are
//! written under the timer lock (see `lib.rs`), so their ids follow the
//! order the rounds ended in; "the latest" focus row is the one with the
//! largest id, whatever the system clock did.

use std::collections::BTreeMap;

use chrono::{Local, TimeZone};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::storage::{Db, Result};
use crate::timer::{Event, Millis, Phase};

/// v7: time focused in each round. Rows from before this are left `NULL`:
/// they still count as rounds, but their time is unknown.
pub const MIGRATION_V7: &str = "ALTER TABLE sessions ADD COLUMN focused_ms INTEGER;";

/// v14: the task a focus round was for. Older rows stay `NULL` (no task);
/// a deleted task leaves its rows with `NULL` too, so stats keep them.
pub const MIGRATION_V14: &str =
    "ALTER TABLE sessions ADD COLUMN task_id INTEGER REFERENCES tasks (id) ON DELETE SET NULL;
     CREATE INDEX sessions_by_task ON sessions (task_id, kind);";

/// The kinds of row a focus round leaves.
const FOCUS_KINDS: &str = "('focusCompleted', 'focusEndedEarly', 'focusInterrupted')";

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
    /// The task the round was for; always `None` for a skipped break.
    pub task_id: Option<i64>,
}

/// Picks the events worth logging, each focus row with the task `tags`
/// gives its event (same length as `events`). Pure, so it is tested
/// without a database.
pub fn records_from(events: &[Event], tags: &[Option<i64>]) -> Vec<Record> {
    events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let mut r = record_of(e)?;
            if r.kind != Kind::BreakSkipped {
                r.task_id = tags.get(i).copied().flatten();
            }
            Some(r)
        })
        .collect()
}

fn record_of(e: &Event) -> Option<Record> {
    match *e {
        Event::PhaseCompleted {
            phase: Phase::Focus,
            at,
            length_ms,
        } => Some(Record {
            at,
            kind: Kind::FocusCompleted,
            amount_ms: 0,
            focused_ms: Some(length_ms),
            task_id: None,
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
            task_id: None,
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
            task_id: None,
        }),
        Event::BreakSkipped {
            at, remaining_ms, ..
        } => Some(Record {
            at,
            kind: Kind::BreakSkipped,
            amount_ms: remaining_ms,
            focused_ms: None,
            task_id: None,
        }),
        _ => None,
    }
}

/// Local calendar date (YYYY-MM-DD) of a wall-clock timestamp.
pub fn local_date(at: Millis) -> String {
    Local
        .timestamp_millis_opt(at)
        .single()
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

/// Writes the loggable events, each focus row with its tagged task. Does
/// nothing (and touches no database) when there is nothing to log. A task
/// deleted during its round is written as no task rather than losing the row.
pub fn record(db: &Db, events: &[Event], tags: &[Option<i64>]) -> Result<()> {
    let records = records_from(events, tags);
    if records.is_empty() {
        return Ok(());
    }
    db.with(|c| {
        let tx = c.transaction()?;
        for r in &records {
            tx.execute(
                "INSERT INTO sessions (at_ms, local_date, kind, amount_ms, focused_ms, task_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, (SELECT id FROM tasks WHERE id = ?6))",
                params![
                    r.at,
                    local_date(r.at),
                    r.kind.as_str(),
                    r.amount_ms,
                    r.focused_ms,
                    r.task_id
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    })
}

/// Completed focus rounds per task, for tasks that exist.
pub fn focus_completed_by_task(db: &Db) -> Result<BTreeMap<i64, u32>> {
    db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT s.task_id, COUNT(*) FROM sessions s JOIN tasks t ON t.id = s.task_id
             WHERE s.kind = 'focusCompleted'
             GROUP BY s.task_id ORDER BY s.task_id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

/// The focus row written last, with its task's title (none if the task
/// is gone or there was none).
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestFocus {
    pub id: i64,
    pub at_ms: Millis,
    pub kind: String,
    pub focused_ms: Option<Millis>,
    pub task_id: Option<i64>,
    pub task_title: Option<String>,
}

pub fn latest_focus(db: &Db) -> Result<Option<LatestFocus>> {
    db.with(|c| {
        Ok(c.query_row(
            &format!(
                "SELECT s.id, s.at_ms, s.kind, s.focused_ms, t.id, t.title
                 FROM sessions s LEFT JOIN tasks t ON t.id = s.task_id
                 WHERE s.kind IN {FOCUS_KINDS}
                 ORDER BY s.id DESC LIMIT 1"
            ),
            [],
            |r| {
                Ok(LatestFocus {
                    id: r.get(0)?,
                    at_ms: r.get(1)?,
                    kind: r.get(2)?,
                    focused_ms: r.get(3)?,
                    task_id: r.get(4)?,
                    task_title: r.get(5)?,
                })
            },
        )
        .optional()?)
    })
}

/// Why a focus row's task could not be changed.
#[derive(Debug, PartialEq, Eq)]
pub enum ReassignError {
    UnknownTask,
    TaskDone,
    /// `session_id` is not (or no longer) the latest focus row.
    NotLatest,
}

/// Sets the task of the latest focus row, and only of it: `session_id` must
/// still be the latest when the update runs, and the task must exist and be
/// open. Only `task_id` changes. Checked and written in one transaction.
pub fn reassign_latest(
    db: &Db,
    session_id: i64,
    task_id: Option<i64>,
) -> Result<std::result::Result<(), ReassignError>> {
    db.with(|c| {
        let tx = c.transaction()?;
        if let Some(id) = task_id {
            let done: Option<Option<Millis>> = tx
                .query_row("SELECT done_ms FROM tasks WHERE id = ?1", [id], |r| {
                    r.get(0)
                })
                .optional()?;
            match done {
                None => return Ok(Err(ReassignError::UnknownTask)),
                Some(Some(_)) => return Ok(Err(ReassignError::TaskDone)),
                Some(None) => {}
            }
        }
        let changed = tx.execute(
            &format!(
                "UPDATE sessions SET task_id = ?1
                 WHERE id = ?2
                   AND id = (SELECT MAX(id) FROM sessions WHERE kind IN {FOCUS_KINDS})"
            ),
            params![task_id, session_id],
        )?;
        if changed == 0 {
            return Ok(Err(ReassignError::NotLatest));
        }
        tx.commit()?;
        Ok(Ok(()))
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
        let kinds: Vec<Kind> = records_from(&events, &[None; 7])
            .into_iter()
            .map(|r| r.kind)
            .collect();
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
            &[None; 4],
        )
        .unwrap();
        assert_eq!(focus_completed_on(&db, &local_date(now)).unwrap(), 2);
        assert_eq!(focus_completed_on(&db, &local_date(yesterday)).unwrap(), 1);
    }
}
