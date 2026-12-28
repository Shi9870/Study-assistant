//! Tasks for daily planning (SPEC 每日計畫與排程): what the user wants to get
//! done. Only the user's own actions change a task; the planner (not built
//! yet) will only read them. Calendar events and the daily plan are kept
//! elsewhere.

use chrono::{NaiveDate, NaiveTime};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::calendar_store::clean_text;
use crate::focus_task::FocusTask;
use crate::storage::{Db, StorageError};
use crate::timer::Millis;
use crate::{now_ms, profiles};

pub const MIGRATION_V11: &str = "CREATE TABLE tasks (
         id            INTEGER PRIMARY KEY,
         title         TEXT NOT NULL,
         rounds        INTEGER NOT NULL CHECK (rounds BETWEEN 1 AND 100),
         priority      TEXT NOT NULL CHECK (priority IN ('low', 'medium', 'high')),
         deadline_date TEXT,
         deadline_time TEXT,
         profile_id    INTEGER REFERENCES profiles (id) ON DELETE SET NULL,
         preferred     TEXT CHECK (preferred IN ('morning', 'afternoon', 'evening')),
         created_ms    INTEGER NOT NULL,
         done_ms       INTEGER,
         CHECK (deadline_time IS NULL OR deadline_date IS NOT NULL)
     );";

pub const MAX_TITLE: usize = 100;
pub const MAX_ROUNDS: u32 = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    Low,
    #[default]
    Medium,
    High,
}

impl Priority {
    fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "low" => Self::Low,
            "high" => Self::High,
            _ => Self::Medium,
        }
    }
}

/// When in the day the user would rather do a task: a hint for ordering,
/// never a hard limit. Morning 00:00–11:59, afternoon 12:00–17:59, evening
/// 18:00–23:59.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Preferred {
    Morning,
    Afternoon,
    Evening,
}

impl Preferred {
    fn as_str(self) -> &'static str {
        match self {
            Self::Morning => "morning",
            Self::Afternoon => "afternoon",
            Self::Evening => "evening",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "morning" => Some(Self::Morning),
            "afternoon" => Some(Self::Afternoon),
            "evening" => Some(Self::Evening),
            _ => None,
        }
    }
}

/// A task as the user enters it. Unknown fields are refused.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskInput {
    pub title: String,
    pub rounds: u32,
    #[serde(default)]
    pub priority: Priority,
    /// YYYY-MM-DD.
    #[serde(default)]
    pub deadline_date: Option<String>,
    /// HH:MM, only with a date.
    #[serde(default)]
    pub deadline_time: Option<String>,
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default)]
    pub preferred: Option<Preferred>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: i64,
    pub title: String,
    pub rounds: u32,
    pub priority: Priority,
    pub deadline_date: Option<String>,
    pub deadline_time: Option<String>,
    pub profile_id: Option<i64>,
    pub preferred: Option<Preferred>,
    pub created_ms: Millis,
    /// When it was marked done; `None` while open.
    pub done_ms: Option<Millis>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TaskError {
    InvalidTitle { max: usize },
    InvalidRounds { max: u32 },
    InvalidDeadline,
    UnknownProfile,
    UnknownTask,
    Storage { message: String },
}

impl From<StorageError> for TaskError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

/// A task that passed `check`: the only kind that reaches the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedTask {
    title: String,
    rounds: u32,
    priority: Priority,
    deadline_date: Option<String>,
    deadline_time: Option<String>,
    profile_id: Option<i64>,
    preferred: Option<Preferred>,
}

/// A field the user filled in; blank counts as not given.
fn given(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// Checks a task. A profile must exist; empty deadline fields mean none.
pub fn check(db: &Db, t: &TaskInput) -> Result<CheckedTask, TaskError> {
    let title = clean_text(&t.title, MAX_TITLE)
        .filter(|s| !s.is_empty())
        .ok_or(TaskError::InvalidTitle { max: MAX_TITLE })?;
    if !(1..=MAX_ROUNDS).contains(&t.rounds) {
        return Err(TaskError::InvalidRounds { max: MAX_ROUNDS });
    }
    let deadline_date = given(&t.deadline_date)
        .map(|d| {
            NaiveDate::parse_from_str(d, "%Y-%m-%d")
                .map(|d| d.format("%Y-%m-%d").to_string())
                .map_err(|_| TaskError::InvalidDeadline)
        })
        .transpose()?;
    let deadline_time = given(&t.deadline_time)
        .map(|s| {
            NaiveTime::parse_from_str(s, "%H:%M")
                .map(|t| t.format("%H:%M").to_string())
                .map_err(|_| TaskError::InvalidDeadline)
        })
        .transpose()?;
    if deadline_time.is_some() && deadline_date.is_none() {
        return Err(TaskError::InvalidDeadline);
    }
    if let Some(id) = t.profile_id {
        profiles::get(db, id).map_err(|_| TaskError::UnknownProfile)?;
    }
    Ok(CheckedTask {
        title,
        rounds: t.rounds,
        priority: t.priority,
        deadline_date,
        deadline_time,
        profile_id: t.profile_id,
        preferred: t.preferred,
    })
}

const SELECT_TASK: &str = "SELECT id, title, rounds, priority, deadline_date, deadline_time,
                                  profile_id, preferred, created_ms, done_ms
                           FROM tasks";

fn row_to_task(r: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: r.get(0)?,
        title: r.get(1)?,
        rounds: r.get(2)?,
        priority: Priority::parse(&r.get::<_, String>(3)?),
        deadline_date: r.get(4)?,
        deadline_time: r.get(5)?,
        profile_id: r.get(6)?,
        preferred: r
            .get::<_, Option<String>>(7)?
            .as_deref()
            .and_then(Preferred::parse),
        created_ms: r.get(8)?,
        done_ms: r.get(9)?,
    })
}

/// Open tasks first, the more pressing at the top (priority, then deadline,
/// then oldest); then the done ones, most recently done first. Only an
/// order for the list, not a plan.
pub fn list(db: &Db) -> Result<Vec<Task>, StorageError> {
    db.with(|c| {
        let mut stmt = c.prepare(&format!(
            "{SELECT_TASK}
             ORDER BY done_ms IS NOT NULL, done_ms DESC,
                      CASE priority WHEN 'high' THEN 0 WHEN 'medium' THEN 1 ELSE 2 END,
                      deadline_date IS NULL, deadline_date, deadline_time IS NULL, deadline_time,
                      created_ms, id"
        ))?;
        let rows = stmt.query_map([], row_to_task)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

pub fn get(db: &Db, id: i64) -> Result<Option<Task>, StorageError> {
    db.with(|c| {
        Ok(
            c.query_row(&format!("{SELECT_TASK} WHERE id = ?1"), [id], row_to_task)
                .optional()?,
        )
    })
}

pub fn add(db: &Db, t: &CheckedTask, now: Millis) -> Result<i64, StorageError> {
    db.with(|c| {
        c.execute(
            "INSERT INTO tasks (title, rounds, priority, deadline_date, deadline_time,
                                profile_id, preferred, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                t.title,
                t.rounds,
                t.priority.as_str(),
                t.deadline_date,
                t.deadline_time,
                t.profile_id,
                t.preferred.map(Preferred::as_str),
                now
            ],
        )?;
        Ok(c.last_insert_rowid())
    })
}

/// `false` if there is no such task.
pub fn update(db: &Db, id: i64, t: &CheckedTask) -> Result<bool, StorageError> {
    db.with(|c| {
        Ok(c.execute(
            "UPDATE tasks SET title = ?2, rounds = ?3, priority = ?4, deadline_date = ?5,
                              deadline_time = ?6, profile_id = ?7, preferred = ?8
             WHERE id = ?1",
            params![
                id,
                t.title,
                t.rounds,
                t.priority.as_str(),
                t.deadline_date,
                t.deadline_time,
                t.profile_id,
                t.preferred.map(Preferred::as_str)
            ],
        )? == 1)
    })
}

/// Marks a task done at `now`, or open again. Marking a done task done
/// keeps its first time. `false` if there is no such task.
pub fn set_done(db: &Db, id: i64, done: bool, now: Millis) -> Result<bool, StorageError> {
    db.with(|c| {
        let n = if done {
            c.execute(
                "UPDATE tasks SET done_ms = COALESCE(done_ms, ?2) WHERE id = ?1",
                params![id, now],
            )?
        } else {
            c.execute("UPDATE tasks SET done_ms = NULL WHERE id = ?1", [id])?
        };
        Ok(n == 1)
    })
}

/// `false` if there is no such task.
pub fn delete(db: &Db, id: i64) -> Result<bool, StorageError> {
    db.with(|c| Ok(c.execute("DELETE FROM tasks WHERE id = ?1", [id])? == 1))
}

fn found(db: &Db, id: i64, ok: bool) -> Result<Task, TaskError> {
    if !ok {
        return Err(TaskError::UnknownTask);
    }
    get(db, id)?.ok_or(TaskError::UnknownTask)
}

#[tauri::command]
pub fn tasks_list(db: State<Db>) -> Result<Vec<Task>, TaskError> {
    Ok(list(&db)?)
}

#[tauri::command]
pub fn task_add(db: State<Db>, task: TaskInput) -> Result<Task, TaskError> {
    let id = add(&db, &check(&db, &task)?, now_ms())?;
    found(&db, id, true)
}

#[tauri::command]
pub fn task_update(db: State<Db>, id: i64, task: TaskInput) -> Result<Task, TaskError> {
    let ok = update(&db, id, &check(&db, &task)?)?;
    found(&db, id, ok)
}

#[tauri::command]
pub fn task_set_done(
    db: State<Db>,
    focus: State<FocusTask>,
    id: i64,
    done: bool,
) -> Result<Task, TaskError> {
    let ok = set_done(&db, id, done, now_ms())?;
    if ok && done {
        focus.forget(&db, id)?;
    }
    found(&db, id, ok)
}

/// Its session rows stay (without the task); it stops being the current task.
#[tauri::command]
pub fn task_delete(db: State<Db>, focus: State<FocusTask>, id: i64) -> Result<(), TaskError> {
    if delete(&db, id)? {
        focus.forget(&db, id)?;
        Ok(())
    } else {
        Err(TaskError::UnknownTask)
    }
}

#[cfg(test)]
#[path = "plan_tasks_tests.rs"]
mod tests;
