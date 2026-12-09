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
}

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
    PhaseCompleted {
        phase: Phase,
        at: Millis,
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
    },
    AwaitingStart {
        at: Millis,
    },
    Stopped {
        at: Millis,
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
}

pub struct Timer {
    cfg: TimerConfig,
    state: State,
    completed_focus: u32,
    last_tick: Option<Millis>,
    /// Length the current phase started with.
    phase_total: Millis,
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
                ..
            },
        ) = (slept, self.state)
        {
            self.state = State::Idle;
            ev.push(Event::FocusInterrupted { at: now, slept_ms });
            return ev;
        }

        // Catch up on every phase that ended, using real elapsed time.
        while let State::Running { phase, ends_at } = self.state {
            if now < ends_at {
                break;
            }
            ev.push(Event::PhaseCompleted { phase, at: ends_at });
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
                let ends_at = now + remaining;
                self.state = State::Running {
                    phase: Phase::Focus,
                    ends_at,
                };
                ev.push(Event::Resumed { at: now, ends_at });
                Ok(ev)
            }
            _ => Err(TimerError::InvalidTransition { action: "resume" }),
        }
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

    /// Back to Idle from any state. Ending focus early is reported for stats.
    /// (The friction before ending focus early, F3/F6, is enforced by the caller.)
    pub fn stop(&mut self, now: Millis) -> Res {
        let mut ev = self.tick(now);
        let remaining = match self.state {
            State::Idle => return Err(TimerError::InvalidTransition { action: "stop" }),
            State::Running {
                phase: Phase::Focus,
                ends_at,
            } => Some(ends_at - now),
            State::Paused { remaining } => Some(remaining),
            _ => None,
        };
        if let Some(remaining_ms) = remaining {
            ev.push(Event::FocusEndedEarly {
                at: now,
                remaining_ms,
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
        };
        let total_ms = match self.state {
            State::Running { .. } | State::Paused { .. } => self.phase_total,
            State::Idle | State::AwaitingStart => self.cfg.focus_ms,
        };
        Snapshot {
            state,
            phase,
            remaining_ms,
            total_ms,
            cycle_position: self.completed_focus % self.cfg.long_break_every,
            long_break_every: self.cfg.long_break_every,
        }
    }

    fn begin(&mut self, phase: Phase, at: Millis, ev: &mut Vec<Event>) {
        self.phase_total = self.cfg.duration(phase);
        let ends_at = at + self.phase_total;
        self.state = State::Running { phase, ends_at };
        ev.push(Event::PhaseStarted { phase, at, ends_at });
    }
}

#[cfg(test)]
#[path = "timer_tests.rs"]
mod tests;
