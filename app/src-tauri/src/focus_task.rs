//! The task focus rounds are for (SPEC 每日計畫與排程, 進度).
//!
//! The user picks a current task; each focus round takes it when it starts
//! and keeps it until it ends, so its session row says which task it was
//! for even if the choice changes meanwhile (it cannot while a round is on).
//!
//! Tagging runs with the timer lock held, right where the events are made
//! (`lib.rs`), and the session rows are written there too: rows then follow
//! the order rounds ended in, and nothing reads the current choice later to
//! guess. Locks are always taken timer → this → database, never the other
//! way round.

use std::sync::{Mutex, MutexGuard};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use tauri::State;

use crate::AppTimer;
use crate::early_end;
use crate::sessions::{self, LatestFocus, ReassignError};
use crate::storage::{Db, StorageError};
use crate::timer::{Event, Millis, Phase, State as TimerState};

/// Where the current task is kept across restarts.
pub const SETTING_KEY: &str = "focus.task_id";

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FocusTaskError {
    /// A focus round is on (running, paused or away): its task is fixed.
    InFocus,
    UnknownTask,
    TaskDone,
    /// The focus row is no longer the latest one.
    NotLatest,
    Storage {
        message: String,
    },
}

impl From<StorageError> for FocusTaskError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

impl From<ReassignError> for FocusTaskError {
    fn from(e: ReassignError) -> Self {
        match e {
            ReassignError::UnknownTask => Self::UnknownTask,
            ReassignError::TaskDone => Self::TaskDone,
            ReassignError::NotLatest => Self::NotLatest,
        }
    }
}

/// The current choice and the round in progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rounds {
    /// The task chosen for the next round.
    pub selected: Option<i64>,
    /// The task of the focus round in progress, taken when it started.
    pub round: Option<i64>,
}

impl Rounds {
    /// Pairs each event with the task of its focus round: a round takes the
    /// chosen task when it starts, and its completed, ended-early or
    /// interrupted event carries it (and ends it). Every other event,
    /// skipped breaks included, carries none. Same length as `events`.
    pub fn tag(&mut self, events: &[Event]) -> Vec<Option<i64>> {
        events
            .iter()
            .map(|e| match e {
                Event::PhaseStarted {
                    phase: Phase::Focus,
                    ..
                } => {
                    self.round = self.selected;
                    None
                }
                Event::PhaseCompleted {
                    phase: Phase::Focus,
                    ..
                }
                | Event::FocusEndedEarly { .. }
                | Event::FocusInterrupted { .. } => self.round.take(),
                _ => None,
            })
            .collect()
    }
}

/// The current task, as shown.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentTask {
    pub id: i64,
    pub title: String,
    pub profile_id: Option<i64>,
}

/// Whether a task exists and is open.
enum Check {
    Open(CurrentTask),
    Done,
    Missing,
}

fn check(db: &Db, id: i64) -> Result<Check, StorageError> {
    let row: Option<(String, Option<i64>, Option<Millis>)> = db.with(|c| {
        Ok(c.query_row(
            "SELECT title, profile_id, done_ms FROM tasks WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?)
    })?;
    Ok(match row {
        None => Check::Missing,
        Some((_, _, Some(_))) => Check::Done,
        Some((title, profile_id, None)) => Check::Open(CurrentTask {
            id,
            title,
            profile_id,
        }),
    })
}

pub struct FocusTask(Mutex<Rounds>);

impl FocusTask {
    /// The stored choice, if it still names an open task.
    pub fn load(db: &Db) -> Self {
        let stored = db
            .get_setting(SETTING_KEY)
            .ok()
            .flatten()
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|&id| matches!(check(db, id), Ok(Check::Open(_))));
        Self(Mutex::new(Rounds {
            selected: stored,
            round: None,
        }))
    }

    pub fn lock(&self) -> MutexGuard<'_, Rounds> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The current task, checked: one deleted or done since it was chosen
    /// is forgotten and reads as none.
    pub fn current(&self, db: &Db) -> Result<Option<CurrentTask>, StorageError> {
        let Some(id) = self.lock().selected else {
            return Ok(None);
        };
        match check(db, id)? {
            Check::Open(t) => Ok(Some(t)),
            Check::Done | Check::Missing => {
                self.forget(db, id)?;
                Ok(None)
            }
        }
    }

    /// Chooses the task for the next round. `timer` is the timer's state,
    /// read under the timer lock the caller still holds, so no round can
    /// start in between.
    pub fn set(
        &self,
        db: &Db,
        timer: TimerState,
        task_id: Option<i64>,
    ) -> Result<Option<CurrentTask>, FocusTaskError> {
        if early_end::in_focus(timer) {
            return Err(FocusTaskError::InFocus);
        }
        let current = match task_id {
            None => None,
            Some(id) => match check(db, id)? {
                Check::Open(t) => Some(t),
                Check::Done => return Err(FocusTaskError::TaskDone),
                Check::Missing => return Err(FocusTaskError::UnknownTask),
            },
        };
        let mut rounds = self.lock();
        match task_id {
            Some(id) => db.set_setting(SETTING_KEY, &id.to_string())?,
            None => clear_setting(db, None)?,
        }
        rounds.selected = task_id;
        Ok(current)
    }

    /// Drops the choice if it is `task_id` (done or deleted). A round in
    /// progress keeps its task; the row is written without it if the task
    /// is gone by then.
    pub fn forget(&self, db: &Db, task_id: i64) -> Result<(), StorageError> {
        let mut rounds = self.lock();
        if rounds.selected == Some(task_id) {
            rounds.selected = None;
        }
        clear_setting(db, Some(task_id))
    }
}

/// Removes the stored choice (only if it is `only`, when given).
fn clear_setting(db: &Db, only: Option<i64>) -> Result<(), StorageError> {
    db.with(|c| {
        match only {
            Some(id) => c.execute(
                "DELETE FROM settings WHERE key = ?1 AND value = ?2",
                params![SETTING_KEY, id.to_string()],
            )?,
            None => c.execute("DELETE FROM settings WHERE key = ?1", [SETTING_KEY])?,
        };
        Ok(())
    })
}

/// Tags the events with their rounds' tasks and writes the session rows.
/// The caller holds the timer lock, so rows follow the order the events
/// happened in. Takes no lock and touches no database without events.
pub fn log_events(focus: &FocusTask, db: &Db, events: &[Event]) -> Result<(), StorageError> {
    if events.is_empty() {
        return Ok(());
    }
    let tags = focus.lock().tag(events);
    sessions::record(db, events, &tags)
}

// ---- commands ---------------------------------------------------------------------

#[tauri::command]
pub fn focus_task_get(
    db: State<Db>,
    focus: State<FocusTask>,
) -> Result<Option<CurrentTask>, FocusTaskError> {
    Ok(focus.current(&db)?)
}

#[tauri::command]
pub fn focus_task_set(
    db: State<Db>,
    timer: State<AppTimer>,
    focus: State<FocusTask>,
    task_id: Option<i64>,
) -> Result<Option<CurrentTask>, FocusTaskError> {
    // Held until the choice is stored: no round starts in between.
    let t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    focus.set(&db, t.state(), task_id)
}

/// The focus row written last, for 修正歸屬.
#[tauri::command]
pub fn focus_last_session(db: State<Db>) -> Result<Option<LatestFocus>, FocusTaskError> {
    Ok(sessions::latest_focus(&db)?)
}

/// Changes the task of the latest focus row (allowed during a round: the
/// round in progress has no row yet).
#[tauri::command]
pub fn focus_session_reassign(
    db: State<Db>,
    session_id: i64,
    task_id: Option<i64>,
) -> Result<(), FocusTaskError> {
    Ok(sessions::reassign_latest(&db, session_id, task_id)??)
}

#[cfg(test)]
#[path = "focus_task_tests.rs"]
mod tests;
