//! The rule-based planner (SPEC 每日計畫與排程, 排程規則). Pure: everything
//! comes in as data, including how local wall-clock times map to instants,
//! so the same input always gives the same proposal and every rule can be
//! tested. It only proposes new blocks; it never changes confirmed ones.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Duration, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::open_hours::is_weekend;
use crate::plan_settings::{Availability, Prefs, Protected, ProtectedDays};
use crate::plan_tasks::{Preferred, Priority};
use crate::services::Window;
use crate::timer::Millis;

pub const HORIZON_DAYS: i64 = 14;
const MINUTE: Millis = 60_000;
const STEP: Millis = 5 * MINUTE;

/// A task as the planner sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EngineTask {
    pub id: i64,
    /// Estimated rounds minus rounds already planned.
    pub rounds_left: u32,
    pub priority: Priority,
    /// The instant a block must end by.
    pub deadline: Option<Millis>,
    pub preferred: Option<Preferred>,
    pub created_ms: Millis,
    /// The lengths from the task's focus profile.
    pub focus_ms: Millis,
    pub short_break_ms: Millis,
}

impl EngineTask {
    /// n rounds of focus with n-1 short breaks between them.
    fn block_ms(&self, rounds: u32) -> Millis {
        let n = Millis::from(rounds);
        n * self.focus_ms + (n - 1).max(0) * self.short_break_ms
    }

    /// The fewest rounds a block may have with `left` rounds to go: enough
    /// to last `min_block`. If no block the limits allow lasts that long,
    /// the longest they allow; so work left that is shorter than the
    /// minimum is still planned, as one block.
    fn least_rounds(&self, left: u32, block_max: u32, min_block: Millis) -> u32 {
        let most = left.min(block_max);
        (1..=most)
            .find(|&k| self.block_ms(k) >= min_block)
            .unwrap_or(most)
    }

    /// The rounds of the next block: what is left cut into as few blocks as
    /// the limit allows, all about as long (5 rounds at most 4 a block: 3
    /// then 2, not 4 then 1). If such a block would be shorter than
    /// `min_block`, as long as the limit allows instead.
    fn target_rounds(&self, left: u32, block_max: u32, min_block: Millis) -> u32 {
        let even = left.div_ceil(left.div_ceil(block_max));
        if self.block_ms(even) >= min_block {
            even
        } else {
            left.min(block_max)
        }
    }
}

/// A block already in the plan: it takes room and counts against the limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planned {
    pub start: Millis,
    pub end: Millis,
    pub rounds: u32,
}

pub struct Input<'a> {
    pub now: Millis,
    /// The user's local date at `now`.
    pub today: NaiveDate,
    pub availability: &'a Availability,
    pub exceptions: &'a BTreeMap<NaiveDate, Vec<Window>>,
    /// Calendar holidays (in effect at once, not the blocking eligibility).
    pub holidays: &'a BTreeSet<NaiveDate>,
    /// Calendar events that take time.
    pub busy: &'a [(Millis, Millis)],
    pub planned: &'a [Planned],
    pub prefs: Prefs,
    /// Time kept for other things, such as lunch.
    pub protected: &'a [Protected],
    pub tasks: &'a [EngineTask],
}

/// Why a block is where it is. The window turns these into words. Stored
/// with a confirmed block and read back for its details.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Reason {
    Priority {
        priority: Priority,
    },
    Deadline {
        deadline_ms: Millis,
    },
    /// It starts in the task's preferred time.
    Preferred {
        preferred: Preferred,
    },
    /// The preferred time had no room, so it went elsewhere.
    PreferredFull {
        preferred: Preferred,
    },
    /// Moved ahead of these tasks (later or no deadline) to meet its own.
    AheadForDeadline {
        passed: Vec<i64>,
    },
    /// Later than it could have been, to keep this protected time: the
    /// rule as it was when planned.
    Protected {
        name: String,
        start_min: u16,
        end_min: u16,
        keep_min: u16,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub task_id: i64,
    pub start_ms: Millis,
    pub end_ms: Millis,
    pub rounds: u32,
    pub reasons: Vec<Reason>,
}

/// Rounds that did not fit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortfall {
    pub task_id: i64,
    pub placed: u32,
    pub missing: u32,
    /// Its deadline cut it short; otherwise the 14 days did.
    pub by_deadline: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    /// In time order.
    pub blocks: Vec<Block>,
    pub shortfalls: Vec<Shortfall>,
}

// ---- intervals ------------------------------------------------------------

type Span = (Millis, Millis);

/// Sorted, with overlapping and touching spans joined.
fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|(a, b)| b > a);
    spans.sort_unstable();
    let mut out: Vec<Span> = Vec::new();
    for (a, b) in spans {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn subtract(free: &[Span], (x, y): Span) -> Vec<Span> {
    let mut out = Vec::new();
    for &(a, b) in free {
        if y <= a || b <= x {
            out.push((a, b));
            continue;
        }
        if a < x {
            out.push((a, x));
        }
        if y < b {
            out.push((y, b));
        }
    }
    out
}

fn overlap(spans: &[Span], others: &[Span]) -> Millis {
    spans
        .iter()
        .flat_map(|&(a, b)| {
            others
                .iter()
                .map(move |&(x, y)| (y.min(b) - x.max(a)).max(0))
        })
        .sum()
}

/// The instant of a local wall-clock time; one that does not exist (a
/// daylight-saving jump) moves to the first that does.
fn instant(
    local: &impl Fn(NaiveDateTime) -> Option<Millis>,
    wall: NaiveDateTime,
) -> Option<Millis> {
    (0..=12).find_map(|i| local(wall + Duration::minutes(15 * i)))
}

fn wall(d: NaiveDate, minutes: u16) -> NaiveDateTime {
    d.and_hms_opt(0, 0, 0).unwrap_or_default() + Duration::minutes(minutes.into())
}

fn longest(spans: &[Span]) -> Millis {
    spans.iter().map(|(a, b)| b - a).max().unwrap_or(0)
}

// ---- days -----------------------------------------------------------------

/// One protected time on one day.
#[derive(Clone, Debug)]
struct Guard {
    /// Its rule in `Input::protected`.
    rule: usize,
    /// The range, from the day's start point on.
    span: Span,
    keep: Millis,
    /// What is not kept: events with their buffers and planned blocks
    /// (their gaps are kept time).
    taken: Vec<Span>,
}

impl Guard {
    /// Whether a new block at `(s, e)` still leaves the kept minutes in one
    /// piece. A block outside the range always does; one inside a range
    /// that is already too short never does, as it only takes more.
    fn allows(&self, (s, e): Span) -> bool {
        if e <= self.span.0 || self.span.1 <= s {
            return true;
        }
        let free = self
            .taken
            .iter()
            .chain([&(s, e)])
            .fold(vec![self.span], |free, &t| subtract(&free, t));
        longest(&free) >= self.keep
    }
}

#[derive(Clone, Debug)]
struct Day {
    /// Room left for new blocks, gaps and event buffers kept.
    free: Vec<Span>,
    /// New minutes allowed (in ms) and new rounds allowed.
    ms_left: Millis,
    rounds_left: u32,
    /// Morning, afternoon and evening of this day.
    preferred: [Span; 3],
    guards: Vec<Guard>,
}

impl Day {
    fn allows(&self, block: Span) -> bool {
        self.guards.iter().all(|g| g.allows(block))
    }
}

fn is_day_off(input: &Input, d: NaiveDate) -> bool {
    is_weekend(d) || input.holidays.contains(&d)
}

fn windows_of<'a>(input: &'a Input, d: NaiveDate) -> &'a [Window] {
    if let Some(ws) = input.exceptions.get(&d) {
        ws
    } else if is_day_off(input, d) {
        &input.availability.day_off
    } else {
        &input.availability.weekday
    }
}

fn days(input: &Input, local: &impl Fn(NaiveDateTime) -> Option<Millis>) -> Vec<Day> {
    let gap = Millis::from(input.prefs.gap_min) * MINUTE;
    let buffer = Millis::from(input.prefs.event_buffer_min) * MINUTE;
    let start = (input.now + STEP - 1).div_euclid(STEP) * STEP;
    let occupied = merge(
        input
            .busy
            .iter()
            .copied()
            .chain(input.planned.iter().map(|p| (p.start, p.end)))
            .collect(),
    );
    // Events keep the buffer around them; planned blocks keep the gap.
    let blocked = merge(
        input
            .busy
            .iter()
            .map(|&(a, b)| (a - buffer, b + buffer))
            .chain(input.planned.iter().map(|p| (p.start - gap, p.end + gap)))
            .collect(),
    );
    // Not kept for a protected time: an event's buffer is for getting
    // there, but the gap after a study block can be lunch.
    let not_kept = merge(
        input
            .busy
            .iter()
            .map(|&(a, b)| (a - buffer, b + buffer))
            .chain(input.planned.iter().map(|p| (p.start, p.end)))
            .collect(),
    );
    (0..HORIZON_DAYS)
        .map(|i| {
            let d = input.today + Duration::days(i);
            let whole: Vec<Span> = windows_of(input, d)
                .iter()
                .filter_map(|w| {
                    let end_day = if w.end_min <= w.start_min {
                        d + Duration::days(1)
                    } else {
                        d
                    };
                    let a = instant(local, wall(d, w.start_min))?;
                    let b = instant(local, wall(end_day, w.end_min))?;
                    (b > a).then_some((a, b))
                })
                .collect();
            let windows: Vec<Span> = merge(
                whole
                    .iter()
                    .map(|&(a, b)| (a.max(start), b))
                    .filter(|(a, b)| b > a)
                    .collect(),
            );
            let available: Millis = windows.iter().map(|(a, b)| b - a).sum();
            let taken = overlap(&windows, &occupied);
            let min_free = Millis::from(input.prefs.min_free_min) * MINUTE;
            let planned_rounds: u32 = input
                .planned
                .iter()
                .filter(|p| whole.iter().any(|&(a, b)| a <= p.start && p.start < b))
                .map(|p| p.rounds)
                .sum();
            let free = blocked
                .iter()
                .fold(windows.clone(), |free, &span| subtract(&free, span));
            let at = |h: u16| instant(local, wall(d, h * 60)).unwrap_or_default();
            let day_off = is_day_off(input, d);
            let guards = input
                .protected
                .iter()
                .enumerate()
                .filter(|(_, p)| match p.days {
                    ProtectedDays::Every => true,
                    ProtectedDays::Weekday => !day_off,
                    ProtectedDays::DayOff => day_off,
                })
                .filter_map(|(rule, p)| {
                    let a = instant(local, wall(d, p.start_min))?.max(start);
                    let b = instant(local, wall(d, p.end_min))?;
                    (b > a).then_some((rule, p, (a, b)))
                })
                .map(|(rule, p, span)| Guard {
                    rule,
                    span,
                    keep: Millis::from(p.keep_min) * MINUTE,
                    taken: not_kept
                        .iter()
                        .copied()
                        .filter(|&(x, y)| x < span.1 && span.0 < y)
                        .collect(),
                })
                .collect();
            Day {
                free,
                ms_left: (available - taken - min_free).max(0),
                rounds_left: input.prefs.daily_max_rounds.saturating_sub(planned_rounds),
                preferred: [(at(0), at(12)), (at(12), at(18)), (at(18), at(24))],
                guards,
            }
        })
        .collect()
}

fn preferred_span(day: &Day, p: Preferred) -> Span {
    match p {
        Preferred::Morning => day.preferred[0],
        Preferred::Afternoon => day.preferred[1],
        Preferred::Evening => day.preferred[2],
    }
}

// ---- placing ----------------------------------------------------------------

/// The earliest start in `day` (inside `within`, if given) where a block
/// of `least` to `most` rounds fits, with as many rounds as fit there. With
/// `guarded`, the block must also leave every protected time its minutes:
/// starts after the first free moment are tried on whole five minutes.
fn find(
    day: &Day,
    t: &EngineTask,
    most: u32,
    least: u32,
    within: Option<Span>,
    guarded: bool,
) -> Option<(Millis, u32)> {
    let most = most.min(day.rounds_left);
    if least > most {
        return None;
    }
    let fits = |s: Millis, k: u32, b: Millis| {
        let end = s + t.block_ms(k);
        end <= b && t.block_ms(k) <= day.ms_left && t.deadline.is_none_or(|dl| end <= dl)
    };
    day.free.iter().find_map(|&(a, b)| {
        let first = within.map_or(a, |(from, _)| a.max(from));
        let to = within.map_or(b, |(_, to)| to);
        let next = (first.div_euclid(STEP) + 1) * STEP;
        std::iter::once(first)
            .chain((next..).step_by(STEP as usize))
            // A later start only ends later: once the shortest block no
            // longer fits, nothing after it does.
            .take_while(|&s| s < b && s < to && fits(s, least, b))
            .find_map(|s| {
                (least..=most)
                    .rev()
                    .find(|&k| fits(s, k, b) && (!guarded || day.allows((s, s + t.block_ms(k)))))
                    .map(|k| (s, k))
            })
    })
}

/// Where the next block goes: a whole block first, in the preferred time
/// and then at any time; only then a shorter one, the same way round.
fn place(
    day: &Day,
    t: &EngineTask,
    target: u32,
    least: u32,
    pref: Option<Span>,
    guarded: bool,
) -> Option<(Millis, u32)> {
    pref.and_then(|span| find(day, t, target, target, Some(span), guarded))
        .or_else(|| find(day, t, target, target, None, guarded))
        .or_else(|| pref.and_then(|span| find(day, t, target, least, Some(span), guarded)))
        .or_else(|| find(day, t, target, least, None, guarded))
}

struct Run {
    blocks: Vec<Block>,
    /// Rounds placed per task index.
    placed: Vec<u32>,
}

fn run(input: &Input, base: &[Day], order: &[usize], moved: &BTreeMap<usize, Vec<i64>>) -> Run {
    let mut days = base.to_vec();
    let gap = Millis::from(input.prefs.gap_min) * MINUTE;
    let block_max = input.prefs.block_max_rounds;
    let min_block = Millis::from(input.prefs.min_block_min) * MINUTE;
    let mut blocks = Vec::new();
    let mut placed = vec![0; input.tasks.len()];
    for &i in order {
        let t = &input.tasks[i];
        let mut left = t.rounds_left;
        // Protected times that moved this task's next block.
        let mut pushed: BTreeSet<usize> = BTreeSet::new();
        for day in days.iter_mut() {
            while left > 0 && day.rounds_left > 0 {
                let least = t.least_rounds(left, block_max, min_block);
                let target = t.target_rounds(left, block_max, min_block);
                let pref = t.preferred.map(|p| preferred_span(day, p));
                let found = place(day, t, target, least, pref, true);
                // Where it would go without the protected times: if that
                // differs, those it would break moved it.
                let unguarded = if day.guards.is_empty() {
                    found
                } else {
                    place(day, t, target, least, pref, false)
                };
                if found != unguarded
                    && let Some((s, k)) = unguarded
                {
                    let block = (s, s + t.block_ms(k));
                    pushed.extend(
                        day.guards
                            .iter()
                            .filter(|g| !g.allows(block))
                            .map(|g| g.rule),
                    );
                }
                let Some((start, k)) = found else {
                    break;
                };
                let in_pref = pref.is_some_and(|(from, to)| from <= start && start < to);
                let end = start + t.block_ms(k);
                day.free = subtract(&day.free, (start - gap, end + gap));
                for g in &mut day.guards {
                    g.taken.push((start, end));
                }
                day.ms_left -= t.block_ms(k);
                day.rounds_left -= k;
                left -= k;
                placed[i] += k;
                let mut reasons = vec![Reason::Priority {
                    priority: t.priority,
                }];
                if let Some(deadline_ms) = t.deadline {
                    reasons.push(Reason::Deadline { deadline_ms });
                }
                if let Some(p) = t.preferred {
                    reasons.push(if in_pref {
                        Reason::Preferred { preferred: p }
                    } else {
                        Reason::PreferredFull { preferred: p }
                    });
                }
                for rule in std::mem::take(&mut pushed) {
                    let p = &input.protected[rule];
                    reasons.push(Reason::Protected {
                        name: p.name.clone(),
                        start_min: p.start_min,
                        end_min: p.end_min,
                        keep_min: p.keep_min,
                    });
                }
                if let Some(passed) = moved.get(&i) {
                    reasons.push(Reason::AheadForDeadline {
                        passed: passed.clone(),
                    });
                }
                blocks.push(Block {
                    task_id: t.id,
                    start_ms: start,
                    end_ms: end,
                    rounds: k,
                    reasons,
                });
            }
            if left == 0 {
                break;
            }
        }
    }
    blocks.sort_by_key(|b| (b.start_ms, b.task_id));
    Run { blocks, placed }
}

/// Priority, then the earlier deadline (none last), then the older task,
/// then the id.
fn initial_order(tasks: &[EngineTask]) -> Vec<usize> {
    let rank = |p: Priority| match p {
        Priority::High => 0,
        Priority::Medium => 1,
        Priority::Low => 2,
    };
    let mut order: Vec<usize> = (0..tasks.len()).collect();
    order.sort_by_key(|&i| {
        let t = &tasks[i];
        (
            rank(t.priority),
            t.deadline.is_none(),
            t.deadline,
            t.created_ms,
            t.id,
        )
    });
    order
}

/// Plans the tasks' remaining rounds into the next 14 days.
pub fn plan(input: &Input, local: &impl Fn(NaiveDateTime) -> Option<Millis>) -> Proposal {
    let base = days(input, local);
    let tasks = input.tasks;
    let missing = |r: &Run, i: usize| tasks[i].rounds_left - r.placed[i];
    let mut order: Vec<usize> = initial_order(tasks)
        .into_iter()
        .filter(|&i| tasks[i].rounds_left > 0)
        .collect();
    let mut moved: BTreeMap<usize, Vec<i64>> = BTreeMap::new();
    let mut result = run(input, &base, &order, &moved);

    // Meeting deadlines: each task with a deadline that falls short may move
    // once, ahead of the first task with a later (or no) deadline, if that
    // places more of it and breaks no deadline that was met.
    let mut tried = BTreeSet::new();
    while let Some(pos) = order.iter().position(|&i| {
        !tried.contains(&i) && tasks[i].deadline.is_some() && missing(&result, i) > 0
    }) {
        let i = order[pos];
        tried.insert(i);
        let later = |j: usize| match (tasks[j].deadline, tasks[i].deadline) {
            (None, _) => true,
            (Some(dj), Some(di)) => dj > di,
            (Some(_), None) => false,
        };
        let Some(first) = order[..pos].iter().position(|&j| later(j)) else {
            continue;
        };
        let mut new_order = order.clone();
        new_order.remove(pos);
        new_order.insert(first, i);
        let passed: Vec<i64> = order[first..pos]
            .iter()
            .filter(|&&j| later(j))
            .map(|&j| tasks[j].id)
            .collect();
        let mut new_moved = moved.clone();
        new_moved.insert(i, passed);
        let new = run(input, &base, &new_order, &new_moved);
        let kept = order.iter().all(|&j| {
            tasks[j].deadline.is_none() || missing(&result, j) > 0 || missing(&new, j) == 0
        });
        if new.placed[i] > result.placed[i] && kept {
            order = new_order;
            moved = new_moved;
            result = new;
        }
    }

    let horizon_end =
        instant(local, wall(input.today + Duration::days(HORIZON_DAYS), 0)).unwrap_or(Millis::MAX);
    let shortfalls = order
        .iter()
        .filter(|&&i| missing(&result, i) > 0)
        .map(|&i| Shortfall {
            task_id: tasks[i].id,
            placed: result.placed[i],
            missing: missing(&result, i),
            by_deadline: tasks[i].deadline.is_some_and(|dl| dl <= horizon_end),
        })
        .collect();
    Proposal {
        blocks: result.blocks,
        shortfalls,
    }
}

#[cfg(test)]
#[path = "plan_engine_tests.rs"]
mod tests;
