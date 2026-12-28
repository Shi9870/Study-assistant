//! How far each task has come (SPEC 任務進度): completed focus rounds that
//! were for the task, plus the user's manual changes. A manual change is a
//! signed number of rounds with a reason, kept forever as it was entered: it
//! is never edited or removed, only added to by another change. Session rows
//! and the weekly statistics never see it.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use tauri::State;

use crate::calendar_store::clean_text;
use crate::now_ms;
use crate::storage::{Db, StorageError};
use crate::timer::Millis;

pub const MIGRATION_V15: &str = "CREATE TABLE progress_adjustments (
         id           INTEGER PRIMARY KEY,
         task_id      INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
         delta_rounds INTEGER NOT NULL
                      CHECK (delta_rounds <> 0 AND delta_rounds BETWEEN -100 AND 100),
         reason       TEXT NOT NULL CHECK (length(trim(reason)) > 0),
         created_ms   INTEGER NOT NULL
     );
     CREATE INDEX progress_adjustments_by_task ON progress_adjustments (task_id, id);";

/// Largest change in one go, either way.
pub const MAX_DELTA: i64 = 100;
/// Longest reason, in Unicode code points.
pub const MAX_REASON: usize = 200;

/// One manual change, as entered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Adjustment {
    pub id: i64,
    pub task_id: i64,
    pub delta_rounds: i64,
    pub reason: String,
    pub created_ms: Millis,
}

/// A task's progress.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub task_id: i64,
    /// Completed focus rounds that were for this task.
    pub focus_rounds: u32,
    /// Sum of the manual changes; may be negative.
    pub manual_rounds: i64,
    /// What counts as done: focus and manual rounds together, never below 0.
    pub completed: u32,
}

impl Progress {
    fn new(task_id: i64, focus_rounds: u32, manual_rounds: i64) -> Self {
        let completed = (i64::from(focus_rounds) + manual_rounds).max(0);
        Self {
            task_id,
            focus_rounds,
            manual_rounds,
            completed: u32::try_from(completed).unwrap_or(u32::MAX),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProgressError {
    InvalidDelta {
        max: i64,
    },
    InvalidReason {
        max: usize,
    },
    UnknownTask,
    /// The change would take the task below zero completed rounds.
    BelowZero {
        completed: u32,
    },
    Storage {
        message: String,
    },
}

impl From<StorageError> for ProgressError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

const SELECT_PROGRESS: &str = "SELECT t.id,
            (SELECT COUNT(*) FROM sessions s
              WHERE s.task_id = t.id AND s.kind = 'focusCompleted'),
            (SELECT COALESCE(SUM(a.delta_rounds), 0) FROM progress_adjustments a
              WHERE a.task_id = t.id)
     FROM tasks t";

fn row_to_progress(r: &Row) -> rusqlite::Result<Progress> {
    Ok(Progress::new(r.get(0)?, r.get(1)?, r.get(2)?))
}

fn progress_on(c: &Connection, task_id: i64) -> rusqlite::Result<Option<Progress>> {
    c.query_row(
        &format!("{SELECT_PROGRESS} WHERE t.id = ?1"),
        [task_id],
        row_to_progress,
    )
    .optional()
}

/// Progress of every task, done ones included, by task id.
pub fn progress_all(db: &Db) -> Result<BTreeMap<i64, Progress>, StorageError> {
    db.with(|c| {
        let mut stmt = c.prepare(&format!("{SELECT_PROGRESS} ORDER BY t.id"))?;
        let rows = stmt.query_map([], |r| row_to_progress(r).map(|p| (p.task_id, p)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

/// Records a manual change of `delta` rounds. Done tasks may be changed
/// too. The task's check and the write happen in one transaction, so the
/// total cannot be taken below zero by changes racing each other.
pub fn adjust(
    db: &Db,
    task_id: i64,
    delta: i64,
    reason: &str,
    now: Millis,
) -> Result<Progress, ProgressError> {
    if delta == 0 || !(-MAX_DELTA..=MAX_DELTA).contains(&delta) {
        return Err(ProgressError::InvalidDelta { max: MAX_DELTA });
    }
    let reason = clean_text(reason, MAX_REASON)
        .filter(|s| !s.is_empty())
        .ok_or(ProgressError::InvalidReason { max: MAX_REASON })?;
    db.with(|c| {
        let tx = c.transaction()?;
        let Some(before) = progress_on(&tx, task_id)? else {
            return Ok(Err(ProgressError::UnknownTask));
        };
        if i64::from(before.focus_rounds) + before.manual_rounds + delta < 0 {
            return Ok(Err(ProgressError::BelowZero {
                completed: before.completed,
            }));
        }
        tx.execute(
            "INSERT INTO progress_adjustments (task_id, delta_rounds, reason, created_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![task_id, delta, reason, now],
        )?;
        let after = progress_on(&tx, task_id)?;
        tx.commit()?;
        Ok(after.ok_or(ProgressError::UnknownTask))
    })?
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressHistory {
    pub progress: Progress,
    /// Newest first.
    pub adjustments: Vec<Adjustment>,
}

/// A task's progress and its manual changes, read together. `None` if
/// there is no such task.
pub fn history(db: &Db, task_id: i64) -> Result<Option<ProgressHistory>, StorageError> {
    db.with(|c| {
        let Some(progress) = progress_on(c, task_id)? else {
            return Ok(None);
        };
        let mut stmt = c.prepare(
            "SELECT id, task_id, delta_rounds, reason, created_ms FROM progress_adjustments
             WHERE task_id = ?1 ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([task_id], |r| {
            Ok(Adjustment {
                id: r.get(0)?,
                task_id: r.get(1)?,
                delta_rounds: r.get(2)?,
                reason: r.get(3)?,
                created_ms: r.get(4)?,
            })
        })?;
        let adjustments = rows.collect::<rusqlite::Result<_>>()?;
        Ok(Some(ProgressHistory {
            progress,
            adjustments,
        }))
    })
}

/// Every task's progress, by task id.
#[tauri::command]
pub fn progress_list(db: State<Db>) -> Result<Vec<Progress>, ProgressError> {
    Ok(progress_all(&db)?.into_values().collect())
}

#[tauri::command]
pub fn progress_adjust(
    db: State<Db>,
    task_id: i64,
    delta_rounds: i64,
    reason: String,
) -> Result<Progress, ProgressError> {
    adjust(&db, task_id, delta_rounds, &reason, now_ms())
}

#[tauri::command]
pub fn progress_history(db: State<Db>, task_id: i64) -> Result<ProgressHistory, ProgressError> {
    history(&db, task_id)?.ok_or(ProgressError::UnknownTask)
}

#[cfg(test)]
#[path = "plan_progress_tests.rs"]
mod tests;
