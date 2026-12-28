//! Open-hours rules (SPEC "開放時段規則"): pure decisions, no clock, no I/O.
//! Callers pass the local time in, so every rule is testable.
//!
//! A service is blocked when either rule says so:
//! - focus: a focus session is on and the active profile ticks the service;
//! - hours: it is outside the service's open hours and there is no unlock.
//!
//! An unlock lifts only the hours rule, and lasts until the service's next
//! open window starts.

use std::collections::BTreeSet;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike, Weekday};
use serde::{Deserialize, Serialize};

use crate::services::{DayRule, OpenHours, Service, Window};

/// Saturday and Sunday.
pub fn is_weekend(d: NaiveDate) -> bool {
    matches!(d.weekday(), Weekday::Sat | Weekday::Sun)
}

/// Days off on top of Saturday and Sunday: the all-day 假日 events in the
/// calendar. Callers load the days the rules look at (yesterday to a week
/// ahead).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holidays(BTreeSet<NaiveDate>);

/// No holidays: weekends only.
pub static NO_HOLIDAYS: Holidays = Holidays(BTreeSet::new());

impl Holidays {
    pub fn new(days: impl IntoIterator<Item = NaiveDate>) -> Self {
        Self(days.into_iter().collect())
    }
}

/// A day that follows the 假日 open hours: a weekend or a holiday.
pub fn is_day_off(d: NaiveDate, holidays: &Holidays) -> bool {
    is_weekend(d) || holidays.0.contains(&d)
}

fn rule_for<'a>(hours: &'a OpenHours, holidays: &Holidays, d: NaiveDate) -> &'a DayRule {
    if is_day_off(d, holidays) {
        &hours.weekend
    } else {
        &hours.weekday
    }
}

fn crosses_midnight(w: &Window) -> bool {
    w.end_min <= w.start_min
}

fn minute_of_day(t: NaiveDateTime) -> u16 {
    (t.hour() * 60 + t.minute()) as u16
}

fn at_minute(d: NaiveDate, min: u16) -> NaiveDateTime {
    d.and_time(NaiveTime::MIN) + Duration::minutes(min.into())
}

/// Open by the hours alone. A window that crosses midnight belongs to the
/// day it starts on, so Friday 18:00–02:00 covers early Saturday.
pub fn is_open(hours: &OpenHours, holidays: &Holidays, t: NaiveDateTime) -> bool {
    let m = minute_of_day(t);
    let today = match rule_for(hours, holidays, t.date()) {
        DayRule::Unrestricted => return true,
        DayRule::Windows(ws) => ws.iter().any(|w| {
            if crosses_midnight(w) {
                m >= w.start_min
            } else {
                (w.start_min..w.end_min).contains(&m)
            }
        }),
    };
    let spill = t
        .date()
        .pred_opt()
        .is_some_and(|y| match rule_for(hours, holidays, y) {
            DayRule::Unrestricted => false,
            DayRule::Windows(ws) => ws.iter().any(|w| crosses_midnight(w) && m < w.end_min),
        });
    today || spill
}

/// When the next open window starts after `t`, looking a week ahead.
/// `None` if the service never opens (every day closed).
pub fn next_open_start(
    hours: &OpenHours,
    holidays: &Holidays,
    t: NaiveDateTime,
) -> Option<NaiveDateTime> {
    (0..=7).find_map(|i| {
        let d = t.date() + Duration::days(i);
        let starts: Vec<u16> = match rule_for(hours, holidays, d) {
            DayRule::Unrestricted => vec![0],
            DayRule::Windows(ws) => ws.iter().map(|w| w.start_min).collect(),
        };
        starts
            .into_iter()
            .map(|m| at_minute(d, m))
            .filter(|s| *s > t)
            .min()
    })
}

/// Optional: on days off, open early once enough focus rounds are done today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlyOpen {
    pub enabled: bool,
    pub rounds: u32,
}

impl Default for EarlyOpen {
    fn default() -> Self {
        Self {
            enabled: false,
            rounds: 4,
        }
    }
}

// ---- unlocks -------------------------------------------------------------

/// How much friction "仍要開啟" asks for. Default lenient.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnlockLevel {
    /// A 10-second countdown before "繼續" can be pressed.
    #[default]
    Lenient,
    /// A 1-minute wait.
    Standard,
    /// A 5-minute wait plus a typed reason.
    Strict,
}

impl UnlockLevel {
    pub fn wait_ms(self) -> i64 {
        match self {
            Self::Lenient => 10_000,
            Self::Standard => 60_000,
            Self::Strict => 5 * 60_000,
        }
    }

    pub fn needs_reason(self) -> bool {
        self == Self::Strict
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UnlockError {
    TooSoon { remaining_ms: i64 },
    ReasonRequired,
}

/// Whether "仍要開啟" may go through, `elapsed_ms` after the intercept
/// screen offered it.
pub fn unlock_ready(level: UnlockLevel, elapsed_ms: i64, reason: &str) -> Result<(), UnlockError> {
    let remaining_ms = level.wait_ms() - elapsed_ms;
    if remaining_ms > 0 {
        return Err(UnlockError::TooSoon { remaining_ms });
    }
    if level.needs_reason() && reason.trim().is_empty() {
        return Err(UnlockError::ReasonRequired);
    }
    Ok(())
}

/// An unlock in force from `at` until `valid_until`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unlock {
    pub service_id: i64,
    pub at: NaiveDateTime,
    pub valid_until: NaiveDateTime,
}

/// An unlock lasts until the next open window starts; if the service never
/// opens, until the end of the day.
pub fn unlock_until(hours: &OpenHours, holidays: &Holidays, at: NaiveDateTime) -> NaiveDateTime {
    next_open_start(hours, holidays, at)
        .unwrap_or_else(|| at_minute(at.date() + Duration::days(1), 0))
}

pub fn is_unlocked(unlocks: &[Unlock], service_id: i64, t: NaiveDateTime) -> bool {
    unlocks
        .iter()
        .any(|u| u.service_id == service_id && u.at <= t && t < u.valid_until)
}

// ---- the combined decision -------------------------------------------------

pub struct Context<'a> {
    pub now: NaiveDateTime,
    /// A focus phase is running or paused.
    pub focus_active: bool,
    /// Services the active profile ticks.
    pub ticked: &'a [i64],
    pub unlocks: &'a [Unlock],
    pub rounds_today: u32,
    pub early_open: EarlyOpen,
    pub holidays: &'a Holidays,
}

/// Which rules block a service right now. Both can be true at once.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub focus: bool,
    pub hours: bool,
}

impl Verdict {
    pub fn blocked(&self) -> bool {
        self.focus || self.hours
    }
}

fn open_now(hours: &OpenHours, ctx: &Context) -> bool {
    let early = ctx.early_open.enabled
        && is_day_off(ctx.now.date(), ctx.holidays)
        && ctx.rounds_today >= ctx.early_open.rounds;
    early || is_open(hours, ctx.holidays, ctx.now)
}

pub fn verdict(service: &Service, ctx: &Context) -> Verdict {
    let id = service.id;
    Verdict {
        focus: ctx.focus_active && id.is_some_and(|id| ctx.ticked.contains(&id)),
        hours: !open_now(&service.hours, ctx)
            && !id.is_some_and(|id| is_unlocked(ctx.unlocks, id, ctx.now)),
    }
}

#[cfg(test)]
#[path = "open_hours_tests.rs"]
mod tests;
