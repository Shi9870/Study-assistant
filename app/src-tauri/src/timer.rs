//! F1 timer core: a pure state machine with no I/O and no clock of its own.
//!
//! Every operation takes `now` (wall-clock milliseconds) from the caller, so the
//! runtime drives it with a 1 s tick and tests drive it with fake times. Wall-clock
//! time is used (not a monotonic clock) because the spec requires recomputing state
//! from real elapsed time after the computer sleeps.
//!
//! Rules from docs/SPEC.md:
//! - After a break, the next focus waits for the user's "Start" unless
//!   `auto_start_focus` is on.
//! - A gap between ticks longer than `SLEEP_GAP_MS` means the machine slept.
//!   A running focus that spans such a gap is "interrupted": back to Idle, not completed.
//! - Ending focus early and skipping breaks are reported as events so they can be logged.
//! - Stepping away (F17) holds a focus round with its time left, and it runs
//!   again on coming back. Not allowed during a break. The long-break count is
//!   left alone. A held round still counts as focus for blocking and for the
//!   early-end friction.

use serde::{Deserialize, Serialize};

/// Wall-clock time in milliseconds since the Unix epoch.
pub type Millis = i64;

/// A gap between ticks longer than this is treated as the computer having slept.
pub const SLEEP_GAP_MS: Millis = 2 * 60 * 1000;

const MINUTE: Millis = 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Focus,
    ShortBreak,
    LongBreak,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimerConfig {
    pub focus_ms: Millis,
    pub short_break_ms: Millis,
    pub long_break_ms: Millis,
    /// A long break replaces the short break after every N completed focus sessions.
    pub long_break_every: u32,
    pub auto_start_focus: bool,
}

impl Default for TimerConfig {
    fn default() -> Self {
        Self {
            focus_ms: 50 * MINUTE,
            short_break_ms: 10 * MINUTE,
            long_break_ms: 30 * MINUTE,
            long_break_every: 4,
            auto_start_focus: false,
        }
    }
}

impl TimerConfig {
    pub fn validate(&self) -> Result<(), TimerError> {
        let ok = self.focus_ms > 0
            && self.short_break_ms > 0
            && self.long_break_ms > 0
            && self.long_break_every >= 1;
        if ok {
            Ok(())
        } else {
            Err(TimerError::InvalidConfig)
        }
    }

    fn duration(&self, phase: Phase) -> Millis {
        match phase {
            Phase::Focus => self.focus_ms,
            Phase::ShortBreak => self.short_break_ms,
            Phase::LongBreak => self.long_break_ms,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Running {
        phase: Phase,
        ends_at: Millis,
    },
    /// Only focus can be paused (spec state machine: Focus <-> Paused).
    Paused {
        remaining: Millis,
    },
    /// A break has ended; the "back to work" overlay is showing.
    AwaitingStart,
    /// The user stepped away (SPEC F17). The focus round, if any, is held
    /// paused; blocking stays as it was.
    Away(Away),
}

/// Why the user stepped away; only changes the label.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AwayReason {
    Bathroom,
    Shower,
    Meal,
    Other,
}

/// Where "我回來了" leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AwayReturn {
    Idle,
    /// The focus round left, held with this much time left; it runs again on
    /// coming back.
    Focus {
        remaining: Millis,
    },
    /// The wait for the next round ("休息結束").
    AwaitingStart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Away {
    pub reason: AwayReason,
    pub since: Millis,
    pub until: Millis,
    pub back: AwayReturn,
    /// "時間到" was already announced for the current `until`.
    pub announced: bool,
    /// Times "再 5 分鐘" was used.
    pub extended: u8,
    /// Where the ring starts full: when the user left, or the last "再 5 分鐘".
    pub shown_from: Millis,
}

/// The longest one may step away at once.
pub const AWAY_MAX_MS: Millis = 180 * MINUTE;
/// "再 5 分鐘", at most twice per time away.
pub const AWAY_EXTEND_MS: Millis = 5 * MINUTE;
pub const AWAY_MAX_EXTENSIONS: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    PhaseStarted {
        phase: Phase,
        at: Millis,
        ends_at: Millis,
    },
    /// `length_ms` is the full length of the phase (for focus: the time focused).
    PhaseCompleted {
        phase: Phase,
        at: Millis,
        length_ms: Millis,
    },
    Paused {
        at: Millis,
        remaining_ms: Millis,
    },
    Resumed {
        at: Millis,
        ends_at: Millis,
    },
    /// User ended focus early (logged for stats).
    FocusEndedEarly {
        at: Millis,
        remaining_ms: Millis,
        /// Time actually focused in this round before it ended.
        focused_ms: Millis,
    },
    /// User skipped the rest of a break (logged for stats).
    BreakSkipped {
        phase: Phase,
        at: Millis,
        remaining_ms: Millis,
    },
    /// The computer slept during focus; the session does not count as completed.
    FocusInterrupted {
        at: Millis,
        slept_ms: Millis,
        /// Time focused in this round before the computer slept.
        focused_ms: Millis,
    },
    AwaitingStart {
        at: Millis,
    },
    Stopped {
        at: Millis,
    },
    AwayStarted {
        at: Millis,
        until: Millis,
        reason: AwayReason,
    },
    AwayExtended {
        at: Millis,
        until: Millis,
    },
    /// The time away is up (announced once per `until`).
    AwayTimeUp {
        at: Millis,
    },
    /// No keyboard or mouse input for a while during focus: paused, with the
    /// time since the last input given back.
    IdlePaused {
        at: Millis,
        idle_ms: Millis,
        remaining_ms: Millis,
    },
    /// "我回來了".
    Returned {
        at: Millis,
        away_ms: Millis,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TimerError {
    InvalidConfig,
    InvalidTransition { action: &'static str },
}

impl std::fmt::Display for TimerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig => write!(f, "invalid timer configuration"),
            Self::InvalidTransition { action } => write!(f, "cannot {action} in the current state"),
        }
    }
}

impl std::error::Error for TimerError {}

/// What the UI and tray need to render.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub state: &'static str,
    pub phase: Option<Phase>,
    pub remaining_ms: Option<Millis>,
    /// Full length of the current phase (as started, unaffected by later setting
    /// changes); when idle or awaiting start, the length the next focus will have.
    pub total_ms: Millis,
    /// Completed focus sessions in the current long-break cycle.
    pub cycle_position: u32,
    pub long_break_every: u32,
    /// Set while away.
    pub away: Option<AwaySnapshot>,
    /// Paused because there was no input for a while ("還在嗎？").
    pub idle_paused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwaySnapshot {
    pub reason: AwayReason,
    pub until_ms: Millis,
    /// The time away is up (the clock stays at 0 until the user is back).
    pub time_up: bool,
    pub extensions_left: u8,
    pub back: AwayReturn,
}

pub struct Timer {
    cfg: TimerConfig,
    state: State,
    completed_focus: u32,
    last_tick: Option<Millis>,
    /// Length the current phase started with.
    phase_total: Millis,
    /// When focus last started running (began, resumed or came back). Time
    /// given back for being idle never reaches before it.
    running_since: Millis,
    /// Set by an idle pause: the deadline before it, so "我剛剛其實在" can
    /// undo it. Cleared by any other change to a paused round.
    idle_undo: Option<Millis>,
}

type Res = Result<Vec<Event>, TimerError>;

impl Timer {
    pub fn new(cfg: TimerConfig) -> Result<Self, TimerError> {
        cfg.validate()?;
        Ok(Self {
            state: State::Idle,
            completed_focus: 0,
            last_tick: None,
            phase_total: cfg.focus_ms,
            running_since: 0,
            idle_undo: None,
            cfg,
        })
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn config(&self) -> &TimerConfig {
        &self.cfg
    }

    /// Takes effect from the next phase that starts.
    pub fn set_config(&mut self, cfg: TimerConfig) -> Result<(), TimerError> {
        cfg.validate()?;
        self.cfg = cfg;
        Ok(())
    }

    /// Advances time. Call about once a second; also called by every command.
    pub fn tick(&mut self, now: Millis) -> Vec<Event> {
        let mut ev = Vec::new();
        let slept = self
            .last_tick
            .map(|t| now - t)
            .filter(|gap| *gap > SLEEP_GAP_MS);
        self.last_tick = Some(now);

        if let (
            Some(slept_ms),
            State::Running {
                phase: Phase::Focus,
                ends_at,
            },
        ) = (slept, self.state)
        {
            self.state = State::Idle;
            // Left at the last tick before the sleep.
            let left = ends_at - (now - slept_ms);
            ev.push(Event::FocusInterrupted {
                at: now,
                slept_ms,
                focused_ms: self.focused(left),
            });
            return ev;
        }

        if let State::Away(a) = &mut self.state
            && !a.announced
            && now >= a.until
        {
            a.announced = true;
            ev.push(Event::AwayTimeUp { at: now });
        }

        // Catch up on every phase that ended, using real elapsed time.
        while let State::Running { phase, ends_at } = self.state {
            if now < ends_at {
                break;
            }
            ev.push(Event::PhaseCompleted {
                phase,
                at: ends_at,
                length_ms: self.phase_total,
            });
            match phase {
                Phase::Focus => {
                    self.completed_focus += 1;
                    let next = if self
                        .completed_focus
                        .is_multiple_of(self.cfg.long_break_every)
                    {
                        Phase::LongBreak
                    } else {
                        Phase::ShortBreak
                    };
                    self.begin(next, ends_at, &mut ev);
                }
                Phase::ShortBreak | Phase::LongBreak => {
                    // Never auto-start focus for someone whose computer was asleep.
                    if self.cfg.auto_start_focus && slept.is_none() {
                        self.begin(Phase::Focus, ends_at, &mut ev);
                    } else {
                        self.state = State::AwaitingStart;
                        ev.push(Event::AwaitingStart { at: ends_at });
                    }
                }
            }
        }
        ev
    }

    /// Start focus from Idle or from the post-break prompt.
    pub fn start(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        match self.state {
            State::Idle | State::AwaitingStart => {
                self.begin(Phase::Focus, now, &mut ev);
                Ok(ev)
            }
            _ => Err(TimerError::InvalidTransition { action: "start" }),
        }
    }

    pub fn pause(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        self.idle_undo = None;
        match self.state {
            State::Running {
                phase: Phase::Focus,
                ends_at,
            } => {
                let remaining = ends_at - now;
                self.state = State::Paused { remaining };
                ev.push(Event::Paused {
                    at: now,
                    remaining_ms: remaining,
                });
                Ok(ev)
            }
            _ => Err(TimerError::InvalidTransition { action: "pause" }),
        }
    }

    pub fn resume(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        match self.state {
            State::Paused { remaining } => {
                self.idle_undo = None;
                self.run_focus(now, now + remaining, &mut ev);
                Ok(ev)
            }
            _ => Err(TimerError::InvalidTransition { action: "resume" }),
        }
    }

    /// No input since `idle_since` during a running focus round: pause it and
    /// give back the time since then (but never from before the round last
    /// started running).
    pub fn pause_idle(&mut self, now: Millis, idle_since: Millis) -> Res {
        let mut ev = self.tick(now);
        let State::Running {
            phase: Phase::Focus,
            ends_at,
        } = self.state
        else {
            return Err(TimerError::InvalidTransition { action: "pause" });
        };
        let from = idle_since.clamp(self.running_since, now);
        let remaining = ends_at - from;
        self.state = State::Paused { remaining };
        self.idle_undo = Some(ends_at);
        ev.push(Event::IdlePaused {
            at: now,
            idle_ms: now - from,
            remaining_ms: remaining,
        });
        Ok(ev)
    }

    /// "我剛剛其實在": undo the idle pause as if it never happened.
    pub fn still_here(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        match (self.state, self.idle_undo) {
            (State::Paused { .. }, Some(ends_at)) => {
                self.idle_undo = None;
                let since = self.running_since;
                self.run_focus(now, ends_at, &mut ev);
                // It never stopped, as far as giving back idle time goes.
                self.running_since = since;
                Ok(ev)
            }
            _ => Err(TimerError::InvalidTransition {
                action: "undo the idle pause",
            }),
        }
    }

    /// Whether the round is paused because the user seemed to be idle.
    pub fn idle_paused(&self) -> bool {
        matches!(self.state, State::Paused { .. }) && self.idle_undo.is_some()
    }

    fn run_focus(&mut self, now: Millis, ends_at: Millis, ev: &mut Vec<Event>) {
        self.state = State::Running {
            phase: Phase::Focus,
            ends_at,
        };
        self.running_since = now;
        ev.push(Event::Resumed { at: now, ends_at });
    }

    /// Skip the rest of a break and go to the "back to work" prompt.
    pub fn skip_break(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        match self.state {
            State::Running {
                phase: phase @ (Phase::ShortBreak | Phase::LongBreak),
                ends_at,
            } => {
                ev.push(Event::BreakSkipped {
                    phase,
                    at: now,
                    remaining_ms: ends_at - now,
                });
                self.state = State::AwaitingStart;
                ev.push(Event::AwaitingStart { at: now });
                Ok(ev)
            }
            _ => Err(TimerError::InvalidTransition {
                action: "skip the break",
            }),
        }
    }

    /// Step away for `ms` when idle, in focus (running or paused) or waiting
    /// for the next round. A focus round is held with its time left. Not
    /// during a break: the break is already time away, with its own clock.
    /// The long-break count is not touched.
    pub fn leave(&mut self, now: Millis, reason: AwayReason, ms: Millis) -> Res {
        let refused = Err(TimerError::InvalidTransition {
            action: "step away",
        });
        if !(1..=AWAY_MAX_MS).contains(&ms) {
            return refused;
        }
        let mut ev = self.tick(now);
        self.idle_undo = None;
        let back = match self.state {
            State::Idle => AwayReturn::Idle,
            State::Running {
                phase: Phase::Focus,
                ends_at,
            } => AwayReturn::Focus {
                remaining: ends_at - now,
            },
            State::Paused { remaining } => AwayReturn::Focus { remaining },
            State::AwaitingStart => AwayReturn::AwaitingStart,
            State::Running { .. } | State::Away(_) => return refused,
        };
        let until = now + ms;
        self.state = State::Away(Away {
            reason,
            since: now,
            until,
            back,
            announced: false,
            extended: 0,
            shown_from: now,
        });
        ev.push(Event::AwayStarted {
            at: now,
            until,
            reason,
        });
        Ok(ev)
    }

    /// "再 5 分鐘", at most `AWAY_MAX_EXTENSIONS` times per time away; counted
    /// from now if the time is already up.
    pub fn extend_away(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        let State::Away(a) = &mut self.state else {
            return Err(TimerError::InvalidTransition { action: "extend" });
        };
        if a.extended >= AWAY_MAX_EXTENSIONS {
            return Err(TimerError::InvalidTransition { action: "extend" });
        }
        a.extended += 1;
        a.shown_from = now;
        a.until = a.until.max(now) + AWAY_EXTEND_MS;
        a.announced = false;
        ev.push(Event::AwayExtended {
            at: now,
            until: a.until,
        });
        Ok(ev)
    }

    /// "我回來了": a held focus round runs again from where it was.
    pub fn come_back(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        let State::Away(a) = self.state else {
            return Err(TimerError::InvalidTransition {
                action: "come back",
            });
        };
        ev.push(Event::Returned {
            at: now,
            away_ms: now - a.since,
        });
        match a.back {
            AwayReturn::Idle => self.state = State::Idle,
            AwayReturn::AwaitingStart => self.state = State::AwaitingStart,
            AwayReturn::Focus { remaining } => self.run_focus(now, now + remaining, &mut ev),
        }
        Ok(ev)
    }

    /// Back to Idle from any state. Ending focus early is reported for stats.
    /// (The friction before ending focus early, F3/F6, is enforced by the caller.)
    pub fn stop(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        self.idle_undo = None;
        let remaining = match self.state {
            State::Idle => return Err(TimerError::InvalidTransition { action: "stop" }),
            State::Running {
                phase: Phase::Focus,
                ends_at,
            } => Some(ends_at - now),
            State::Paused { remaining } => Some(remaining),
            State::Away(Away {
                back: AwayReturn::Focus { remaining },
                ..
            }) => Some(remaining),
            _ => None,
        };
        if let Some(remaining_ms) = remaining {
            ev.push(Event::FocusEndedEarly {
                at: now,
                remaining_ms,
                focused_ms: self.focused(remaining_ms),
            });
        }
        self.state = State::Idle;
        ev.push(Event::Stopped { at: now });
        Ok(ev)
    }

    pub fn snapshot(&self, now: Millis) -> Snapshot {
        let (state, phase, remaining_ms) = match self.state {
            State::Idle => ("idle", None, None),
            State::Running { phase, ends_at } => {
                ("running", Some(phase), Some((ends_at - now).max(0)))
            }
            State::Paused { remaining } => ("paused", Some(Phase::Focus), Some(remaining)),
            State::AwaitingStart => ("awaitingStart", None, None),
            State::Away(a) => ("away", None, Some((a.until - now).max(0))),
        };
        let total_ms = match self.state {
            State::Running { .. } | State::Paused { .. } => self.phase_total,
            State::Idle | State::AwaitingStart => self.cfg.focus_ms,
            State::Away(a) => a.until - a.shown_from,
        };
        let away = match self.state {
            State::Away(a) => Some(AwaySnapshot {
                reason: a.reason,
                until_ms: a.until,
                time_up: now >= a.until,
                extensions_left: AWAY_MAX_EXTENSIONS.saturating_sub(a.extended),
                back: a.back,
            }),
            _ => None,
        };
        Snapshot {
            state,
            phase,
            remaining_ms,
            total_ms,
            cycle_position: self.completed_focus % self.cfg.long_break_every,
            long_break_every: self.cfg.long_break_every,
            away,
            idle_paused: self.idle_paused(),
        }
    }

    /// Time focused in the current focus round, given what is left of it.
    /// Time given back after an idle pause is part of what is left, so it
    /// is not counted.
    fn focused(&self, left: Millis) -> Millis {
        (self.phase_total - left).clamp(0, self.phase_total)
    }

    fn begin(&mut self, phase: Phase, at: Millis, ev: &mut Vec<Event>) {
        self.phase_total = self.cfg.duration(phase);
        let ends_at = at + self.phase_total;
        self.state = State::Running { phase, ends_at };
        if phase == Phase::Focus {
            self.running_since = at;
        }
        ev.push(Event::PhaseStarted { phase, at, ends_at });
    }
}

#[cfg(test)]
#[path = "timer_tests.rs"]
mod tests;
