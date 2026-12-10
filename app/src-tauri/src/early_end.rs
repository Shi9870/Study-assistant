//! Ending a focus round early. It takes a 5-minute cooldown, then typing a
//! random code shown only once the cooldown is over. `Timer::stop` then
//! logs the round as ended early.
//!
//! The cooldown is timed here, so no window can shorten it. Every way of
//! ending focus (the main window's 結束, the intercept window) goes
//! through this; `timer_stop` refuses while focus runs.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Mutex;

use serde::Serialize;

use crate::timer::{Away, AwayReturn, Event, Millis, Phase, State};

pub const COOLDOWN_MS: Millis = 5 * 60_000;
const CODE_LEN: usize = 10;
/// No 0/O, 1/I/L: easy to read and type.
const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

/// A focus round is on: running, paused (only focus can be paused), or
/// held while the user is away. Blocking and the early-end friction apply
/// in all three.
pub fn in_focus(state: State) -> bool {
    matches!(
        state,
        State::Running {
            phase: Phase::Focus,
            ..
        } | State::Paused { .. }
            | State::Away(Away {
                back: AwayReturn::Focus { .. },
                ..
            })
    )
}

/// A code for the user to type. Not a secret, only friction, so std's
/// randomly keyed hasher is random enough.
pub fn random_code() -> String {
    let keys = RandomState::new();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    (0..CODE_LEN)
        .map(|i| {
            let mut h = keys.build_hasher();
            h.write_usize(i);
            h.write_u128(nanos);
            ALPHABET[(h.finish() % ALPHABET.len() as u64) as usize] as char
        })
        .collect()
}

struct Request {
    started: Millis,
    code: String,
}

#[derive(Default)]
pub struct EarlyEnd(Mutex<Option<Request>>);

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub remaining_ms: Millis,
    /// Shown only once the cooldown is over.
    pub code: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum EarlyEndError {
    NotInFocus,
    NotStarted,
    TooSoon { remaining_ms: Millis },
    WrongCode,
}

fn status_of(r: &Request, now: Millis) -> Status {
    let remaining_ms = (r.started + COOLDOWN_MS - now).max(0);
    Status {
        remaining_ms,
        code: (remaining_ms == 0).then(|| r.code.clone()),
    }
}

impl EarlyEnd {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Request>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts the cooldown, or reports the one already running.
    pub fn begin(&self, now: Millis) -> Status {
        let mut slot = self.lock();
        let r = slot.get_or_insert_with(|| Request {
            started: now,
            code: random_code(),
        });
        status_of(r, now)
    }

    pub fn status(&self, now: Millis) -> Option<Status> {
        self.lock().as_ref().map(|r| status_of(r, now))
    }

    /// The cooldown is over and `code` matches (case and spaces at the ends
    /// are ignored).
    pub fn check(&self, code: &str, now: Millis) -> Result<(), EarlyEndError> {
        let slot = self.lock();
        let r = slot.as_ref().ok_or(EarlyEndError::NotStarted)?;
        let s = status_of(r, now);
        if s.remaining_ms > 0 {
            return Err(EarlyEndError::TooSoon {
                remaining_ms: s.remaining_ms,
            });
        }
        if !code.trim().eq_ignore_ascii_case(&r.code) {
            return Err(EarlyEndError::WrongCode);
        }
        Ok(())
    }

    pub fn clear(&self) {
        *self.lock() = None;
    }

    /// A request belongs to one round: once focus ends any other way, it
    /// is dropped.
    pub fn on_events(&self, events: &[Event]) {
        let ended = events.iter().any(|e| {
            matches!(
                e,
                Event::Stopped { .. }
                    | Event::FocusInterrupted { .. }
                    | Event::PhaseCompleted {
                        phase: Phase::Focus,
                        ..
                    }
            )
        });
        if ended {
            self.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_use_the_alphabet_and_differ() {
        let a = random_code();
        let b = random_code();
        assert_eq!(a.len(), CODE_LEN);
        assert!(a.bytes().all(|c| ALPHABET.contains(&c)));
        assert_ne!(a, b);
    }

    #[test]
    fn the_code_appears_only_after_the_cooldown() {
        let e = EarlyEnd::default();
        let s = e.begin(1_000);
        assert_eq!(s.remaining_ms, COOLDOWN_MS);
        assert_eq!(s.code, None);
        // Pressing again does not restart the cooldown.
        assert_eq!(e.begin(61_000).remaining_ms, COOLDOWN_MS - 60_000);
        let done = e.status(1_000 + COOLDOWN_MS).unwrap();
        assert_eq!(done.remaining_ms, 0);
        assert_eq!(done.code.unwrap().len(), CODE_LEN);
    }

    #[test]
    fn checking_needs_the_wait_and_the_code() {
        let e = EarlyEnd::default();
        assert_eq!(e.check("x", 0), Err(EarlyEndError::NotStarted));
        e.begin(0);
        assert_eq!(
            e.check("x", COOLDOWN_MS - 1),
            Err(EarlyEndError::TooSoon { remaining_ms: 1 })
        );
        assert_eq!(e.check("x", COOLDOWN_MS), Err(EarlyEndError::WrongCode));
        let code = e.status(COOLDOWN_MS).unwrap().code.unwrap();
        let typed = format!("  {}  ", code.to_lowercase());
        assert_eq!(e.check(&typed, COOLDOWN_MS), Ok(()));
    }

    #[test]
    fn a_request_ends_with_its_round() {
        let e = EarlyEnd::default();
        e.begin(0);
        e.on_events(&[Event::PhaseCompleted {
            phase: Phase::ShortBreak,
            at: 1,
            length_ms: 1,
        }]);
        assert!(e.status(1).is_some());
        e.on_events(&[Event::PhaseCompleted {
            phase: Phase::Focus,
            at: 2,
            length_ms: 1,
        }]);
        assert!(e.status(2).is_none());
    }

    #[test]
    fn focus_means_running_focus_or_paused() {
        assert!(in_focus(State::Running {
            phase: Phase::Focus,
            ends_at: 1
        }));
        assert!(in_focus(State::Paused { remaining: 1 }));
        assert!(!in_focus(State::Running {
            phase: Phase::LongBreak,
            ends_at: 1
        }));
        assert!(!in_focus(State::Idle));
    }

    #[test]
    fn a_round_held_while_away_still_counts_as_focus() {
        let away = |back| {
            State::Away(Away {
                reason: crate::timer::AwayReason::Bathroom,
                since: 0,
                until: 1,
                back,
                announced: false,
                extended: 0,
                shown_from: 0,
            })
        };
        assert!(in_focus(away(AwayReturn::Focus { remaining: 1 })));
        assert!(!in_focus(away(AwayReturn::Idle)));
        assert!(!in_focus(away(AwayReturn::AwaitingStart)));
    }
}
