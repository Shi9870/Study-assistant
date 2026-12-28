//! Proposals and the confirmed plan (SPEC 每日計畫與排程, 提案與確認).
//!
//! The app keeps the proposal it made; the window only says which of its
//! blocks to accept, never times. A proposal carries a fingerprint of
//! everything it was made from, and accepting checks it again, checks the
//! choice and writes the blocks in one transaction. Accepting or rejecting
//! clears the proposal. Confirmed blocks are their own data, not calendar
//! events, and the planner never changes them; the user can delete one
//! that has not ended.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Mutex;

use chrono::{Duration, Local, NaiveDate, NaiveTime};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use tauri::State;

use crate::calendar_store::{self, local_instant, local_midnight};
use crate::plan_engine::{self, Block, EngineTask, Input, Planned, Proposal, Reason, Shortfall};
use crate::plan_progress::{self, Progress};
use crate::plan_settings;
use crate::plan_tasks::{self, Task};
use crate::profile_commands::{self, ACTIVE_KEY};
use crate::storage::{Db, StorageError};
use crate::timer::{Millis, TimerConfig};
use crate::{now_ms, profiles};

pub const MIGRATION_V13: &str = "CREATE TABLE plan_blocks (
         id           INTEGER PRIMARY KEY,
         task_id      INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
         start_ms     INTEGER NOT NULL,
         end_ms       INTEGER NOT NULL,
         rounds       INTEGER NOT NULL CHECK (rounds >= 1),
         reasons      TEXT NOT NULL,
         confirmed_ms INTEGER NOT NULL,
         CHECK (end_ms > start_ms)
     );
     CREATE INDEX plan_blocks_start ON plan_blocks (start_ms);";

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlanError {
    /// Nothing waiting to be accepted (already accepted, rejected or never made).
    NoProposal,
    /// Tasks, calendar, times, limits or the plan changed since it was made.
    Stale,
    /// The choice names a block the proposal does not have, or none.
    InvalidSelection,
    InvalidDate,
    /// No confirmed block has this id (perhaps already deleted).
    UnknownBlock,
    /// The block has ended: it stays as a record.
    BlockEnded,
    Storage {
        message: String,
    },
}

impl From<StorageError> for PlanError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

impl From<rusqlite::Error> for PlanError {
    fn from(e: rusqlite::Error) -> Self {
        StorageError::from(e).into()
    }
}

// ---- the fingerprint -----------------------------------------------------------

/// Everything a proposal depends on, read on `c` so it can run inside the
/// accepting transaction. Settings other than planning's and the active
/// profile do not count, nor do focus rounds that were for no task.
const FINGERPRINT_QUERIES: &[&str] = &[
    "SELECT id, title, rounds, priority, deadline_date, deadline_time, profile_id,
            preferred, created_ms, done_ms FROM tasks ORDER BY id",
    "SELECT id, calendar_id, title, start_ms, end_ms, start_date, end_date, category
     FROM calendar_events ORDER BY id",
    "SELECT position, keyword, category FROM calendar_rules ORDER BY position",
    "SELECT date, windows FROM plan_exceptions ORDER BY date",
    "SELECT id, task_id, start_ms, end_ms, rounds FROM plan_blocks ORDER BY id",
    "SELECT id, data FROM profiles ORDER BY id",
    "SELECT task_id, COUNT(*) FROM sessions
     WHERE kind = 'focusCompleted' AND task_id IS NOT NULL
     GROUP BY task_id ORDER BY task_id",
    "SELECT id, task_id, delta_rounds FROM progress_adjustments ORDER BY id",
];

/// The print also holds which blocks have ended by `now`: an ended block
/// stops holding back its task's rounds.
fn fingerprint(c: &Connection, today: NaiveDate, now: Millis) -> Result<u64, rusqlite::Error> {
    let mut h = DefaultHasher::new();
    today.hash(&mut h);
    let mut stmt = c.prepare("SELECT id FROM plan_blocks WHERE end_ms <= ?1 ORDER BY id")?;
    let ended = stmt.query_map([now], |r| r.get::<_, i64>(0))?;
    for id in ended {
        id?.hash(&mut h);
    }
    0xFEu8.hash(&mut h);
    for sql in FINGERPRINT_QUERIES {
        sql.hash(&mut h);
        let mut stmt = c.prepare(sql)?;
        let n = stmt.column_count();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            for i in 0..n {
                format!("{:?}", row.get::<_, rusqlite::types::Value>(i)?).hash(&mut h);
            }
            0xFFu8.hash(&mut h);
        }
    }
    let mut stmt =
        c.prepare("SELECT key, value FROM settings WHERE key IN (?1, ?2, ?3, ?4) ORDER BY key")?;
    let mut rows = stmt.query(params![
        plan_settings::AVAILABILITY_KEY,
        plan_settings::PREFS_KEY,
        plan_settings::PROTECTED_KEY,
        ACTIVE_KEY
    ])?;
    while let Some(row) = rows.next()? {
        row.get::<_, String>(0)?.hash(&mut h);
        row.get::<_, String>(1)?.hash(&mut h);
    }
    Ok(h.finish())
}

// ---- gathering the input -------------------------------------------------------

/// A confirmed block as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanBlock {
    pub id: i64,
    pub task_id: i64,
    pub start_ms: Millis,
    pub end_ms: Millis,
    pub rounds: u32,
}

pub fn blocks(db: &Db) -> Result<Vec<PlanBlock>, StorageError> {
    db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT id, task_id, start_ms, end_ms, rounds FROM plan_blocks ORDER BY start_ms, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(PlanBlock {
                id: r.get(0)?,
                task_id: r.get(1)?,
                start_ms: r.get(2)?,
                end_ms: r.get(3)?,
                rounds: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

/// The instant a task's blocks must end by: the given time, or the end of
/// the day (local midnight after it) when only a date is given.
pub fn deadline_ms(
    t: &Task,
    local: &impl Fn(chrono::NaiveDateTime) -> Option<Millis>,
) -> Option<Millis> {
    let date = NaiveDate::parse_from_str(t.deadline_date.as_deref()?, "%Y-%m-%d").ok()?;
    match t.deadline_time.as_deref() {
        Some(time) => {
            let time = NaiveTime::parse_from_str(time, "%H:%M").ok()?;
            let wall = date.and_time(time);
            (0..=12).find_map(|i| local(wall + Duration::minutes(15 * i)))
        }
        None => Some(local_midnight(date + Duration::days(1), local)),
    }
}

/// The focus and short break lengths for a task: its profile's, or the
/// active profile's when it has none.
fn timer_for(t: &Task, active: &TimerConfig, db: &Db) -> TimerConfig {
    t.profile_id
        .and_then(|id| profiles::get(db, id).ok())
        .map_or_else(|| active.clone(), |p| p.data.timer)
}

/// Open tasks with rounds left, as the planner sees them. Rounds left are
/// the estimate less the completed rounds (`progress`) and less the rounds
/// of blocks that have not ended by `now` (still to come or under way);
/// an ended block holds nothing back: what was done in it is counted as
/// completed, what was not is left to plan again. Never below 0.
pub fn engine_tasks(
    db: &Db,
    tasks: &[Task],
    planned: &[PlanBlock],
    progress: &BTreeMap<i64, Progress>,
    now: Millis,
    local: &impl Fn(chrono::NaiveDateTime) -> Option<Millis>,
) -> Vec<EngineTask> {
    let active = profile_commands::active(db)
        .map(|p| p.data.timer)
        .unwrap_or_default();
    let mut reserved: HashMap<i64, u32> = HashMap::new();
    for b in planned.iter().filter(|b| b.end_ms > now) {
        *reserved.entry(b.task_id).or_default() += b.rounds;
    }
    tasks
        .iter()
        .filter(|t| t.done_ms.is_none())
        .map(|t| {
            let timer = timer_for(t, &active, db);
            let completed = progress.get(&t.id).map_or(0, |p| p.completed);
            EngineTask {
                id: t.id,
                rounds_left: t
                    .rounds
                    .saturating_sub(completed)
                    .saturating_sub(reserved.get(&t.id).copied().unwrap_or(0)),
                priority: t.priority,
                deadline: deadline_ms(t, local),
                preferred: t.preferred,
                created_ms: t.created_ms,
                focus_ms: timer.focus_ms,
                short_break_ms: timer.short_break_ms,
            }
        })
        .collect()
}

/// Busy calendar events in the range: timed ones as they are, all-day ones
/// from local midnight to local midnight.
fn busy(db: &Db, from: NaiveDate, to: NaiveDate) -> Result<Vec<(Millis, Millis)>, StorageError> {
    Ok(calendar_store::events_between(db, from, to, local_instant)?
        .into_iter()
        .filter(|e| e.takes_time)
        .filter_map(
            |e| match (e.start_ms, e.end_ms, &e.start_date, &e.end_date) {
                (Some(a), Some(b), _, _) => Some((a, b)),
                (_, _, Some(s), Some(t)) => {
                    let s = NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
                    let t = NaiveDate::parse_from_str(t, "%Y-%m-%d").ok()?;
                    Some((
                        local_midnight(s, &local_instant),
                        local_midnight(t, &local_instant),
                    ))
                }
                _ => None,
            },
        )
        .collect())
}

/// Runs the planner on what is stored now.
pub fn propose(db: &Db, now: Millis, today: NaiveDate) -> Result<Proposal, StorageError> {
    let to = today + Duration::days(plan_engine::HORIZON_DAYS + 1);
    let availability = plan_settings::availability(db)?;
    let prefs = plan_settings::prefs(db)?;
    let protected = plan_settings::protected(db)?;
    let exceptions: BTreeMap<NaiveDate, _> = plan_settings::exceptions(db, today)?
        .into_iter()
        .filter_map(|e| {
            Some((
                NaiveDate::parse_from_str(&e.date, "%Y-%m-%d").ok()?,
                e.windows,
            ))
        })
        .collect();
    let holidays: BTreeSet<NaiveDate> = calendar_store::holidays_between(db, today, to)?;
    let busy = busy(db, today, to)?;
    let stored = blocks(db)?;
    let planned: Vec<Planned> = stored
        .iter()
        .map(|b| Planned {
            start: b.start_ms,
            end: b.end_ms,
            rounds: b.rounds,
        })
        .collect();
    let progress = plan_progress::progress_all(db)?;
    let tasks = engine_tasks(
        db,
        &plan_tasks::list(db)?,
        &stored,
        &progress,
        now,
        &local_instant,
    );
    Ok(plan_engine::plan(
        &Input {
            now,
            today,
            availability: &availability,
            exceptions: &exceptions,
            holidays: &holidays,
            busy: &busy,
            planned: &planned,
            prefs,
            protected: &protected,
            tasks: &tasks,
        },
        &local_instant,
    ))
}

// ---- the proposal waiting for an answer ------------------------------------------

struct Waiting {
    proposal: Proposal,
    fingerprint: u64,
    today: NaiveDate,
}

#[derive(Default)]
pub struct PendingProposal(Mutex<Option<Waiting>>);

impl PendingProposal {
    fn take(&self) -> Option<Waiting> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    fn put(&self, w: Waiting) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(w);
    }
}

/// Makes a proposal and keeps it until it is accepted or rejected.
pub fn make(
    db: &Db,
    pending: &PendingProposal,
    now: Millis,
    today: NaiveDate,
) -> Result<Proposal, PlanError> {
    // Reading the exceptions drops past ones; do it before taking the print.
    plan_settings::exceptions(db, today)?;
    let print = db.with(|c| Ok(fingerprint(c, today, now)?))?;
    let proposal = propose(db, now, today)?;
    // Something changed while planning: the next accept would refuse it.
    if db.with(|c| Ok(fingerprint(c, today, now)?))? != print {
        return Err(PlanError::Stale);
    }
    pending.put(Waiting {
        proposal: proposal.clone(),
        fingerprint: print,
        today,
    });
    Ok(proposal)
}

/// Accepts the chosen blocks (indexes into the proposal's blocks) in one
/// transaction, after checking nothing changed, not even the date. The
/// proposal is cleared whatever happens, so nothing stale stays waiting.
pub fn accept(
    db: &Db,
    pending: &PendingProposal,
    chosen: &[usize],
    now: Millis,
    today: NaiveDate,
) -> Result<usize, PlanError> {
    let waiting = pending.take().ok_or(PlanError::NoProposal)?;
    let unique: BTreeSet<usize> = chosen.iter().copied().collect();
    if unique.is_empty()
        || unique.len() != chosen.len()
        || unique.iter().any(|&i| i >= waiting.proposal.blocks.len())
    {
        return Err(PlanError::InvalidSelection);
    }
    if today != waiting.today {
        return Err(PlanError::Stale);
    }
    let picked: Vec<&Block> = unique
        .iter()
        .map(|&i| &waiting.proposal.blocks[i])
        .collect();
    db.with(|c| {
        let tx = c.transaction()?;
        if fingerprint(&tx, today, now)? != waiting.fingerprint
            || picked.iter().any(|b| b.start_ms < now)
        {
            return Ok(Err(PlanError::Stale));
        }
        for b in &picked {
            let reasons = serde_json::to_string(&b.reasons).expect("reasons serialize");
            tx.execute(
                "INSERT INTO plan_blocks (task_id, start_ms, end_ms, rounds, reasons, confirmed_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![b.task_id, b.start_ms, b.end_ms, b.rounds, reasons, now],
            )?;
        }
        tx.commit()?;
        Ok(Ok(picked.len()))
    })?
}

/// Drops the proposal. `false` if there was none.
pub fn reject(pending: &PendingProposal) -> bool {
    pending.take().is_some()
}

/// Deletes one confirmed block that has not ended by `now`: one still to
/// come or under way. Its rounds are then left to plan again; the task, its
/// progress and other blocks stay as they are. A waiting proposal goes
/// stale, as the plan is part of its fingerprint.
pub fn delete_block(db: &Db, id: i64, now: Millis) -> Result<(), PlanError> {
    db.with(|c| {
        let tx = c.transaction()?;
        let end: Option<Millis> = tx
            .query_row("SELECT end_ms FROM plan_blocks WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        let result = match end {
            None => Err(PlanError::UnknownBlock),
            Some(end) if end <= now => Err(PlanError::BlockEnded),
            Some(_) => {
                tx.execute("DELETE FROM plan_blocks WHERE id = ?1", [id])?;
                Ok(())
            }
        };
        tx.commit()?;
        Ok(result)
    })?
}

// ---- the confirmed plan in the week view ---------------------------------------

/// A confirmed block with its task, for showing.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedView {
    pub id: i64,
    pub task_id: i64,
    pub title: String,
    pub start_ms: Millis,
    pub end_ms: Millis,
    pub rounds: u32,
    pub task_done: bool,
    /// Why the planner put it there, as stored when it was confirmed.
    pub reasons: Vec<Reason>,
}

/// The stored reasons of a block. Text that does not read back gives none,
/// so one bad row never hides the rest of the week.
fn stored_reasons(text: &str) -> Vec<Reason> {
    serde_json::from_str(text).unwrap_or_default()
}

/// Confirmed blocks that overlap `from_ms`..`to_ms`, in time order.
pub fn blocks_between(
    db: &Db,
    from_ms: Millis,
    to_ms: Millis,
) -> Result<Vec<PlannedView>, StorageError> {
    db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT b.id, b.task_id, t.title, b.start_ms, b.end_ms, b.rounds, t.done_ms IS NOT NULL,
                    b.reasons
             FROM plan_blocks b JOIN tasks t ON t.id = b.task_id
             WHERE b.start_ms < ?2 AND b.end_ms > ?1
             ORDER BY b.start_ms, b.id",
        )?;
        let rows = stmt.query_map(params![from_ms, to_ms], |r| {
            Ok(PlannedView {
                id: r.get(0)?,
                task_id: r.get(1)?,
                title: r.get(2)?,
                start_ms: r.get(3)?,
                end_ms: r.get(4)?,
                rounds: r.get(5)?,
                task_done: r.get(6)?,
                reasons: stored_reasons(&r.get::<_, String>(7)?),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

// ---- commands ---------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskName {
    pub id: i64,
    pub title: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalView {
    /// Blocks in time order; accept by their index here.
    pub blocks: Vec<Block>,
    pub shortfalls: Vec<Shortfall>,
    /// Titles of the tasks the blocks, shortfalls and reasons name.
    pub tasks: Vec<TaskName>,
}

#[tauri::command]
pub fn plan_propose(
    db: State<Db>,
    pending: State<PendingProposal>,
) -> Result<ProposalView, PlanError> {
    let p = make(&db, &pending, now_ms(), Local::now().date_naive())?;
    let tasks = plan_tasks::list(&db)?
        .into_iter()
        .map(|t| TaskName {
            id: t.id,
            title: t.title,
        })
        .collect();
    Ok(ProposalView {
        blocks: p.blocks,
        shortfalls: p.shortfalls,
        tasks,
    })
}

#[tauri::command]
pub fn plan_accept(
    db: State<Db>,
    pending: State<PendingProposal>,
    chosen: Vec<usize>,
) -> Result<usize, PlanError> {
    accept(&db, &pending, &chosen, now_ms(), Local::now().date_naive())
}

#[tauri::command]
pub fn plan_reject(pending: State<PendingProposal>) -> bool {
    reject(&pending)
}

#[tauri::command]
pub fn plan_block_delete(db: State<Db>, id: i64) -> Result<(), PlanError> {
    delete_block(&db, id, now_ms())
}

/// The confirmed blocks of the local week starting on `start` (YYYY-MM-DD).
#[tauri::command]
pub fn plan_blocks_week(db: State<Db>, start: String) -> Result<Vec<PlannedView>, PlanError> {
    let from = NaiveDate::parse_from_str(&start, "%Y-%m-%d").map_err(|_| PlanError::InvalidDate)?;
    let (a, b) = (
        local_midnight(from, &local_instant),
        local_midnight(from + Duration::days(7), &local_instant),
    );
    Ok(blocks_between(&db, a, b)?)
}

#[cfg(test)]
#[path = "plan_proposals_tests.rs"]
mod tests;
