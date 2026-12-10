//! Idle detection (SPEC F1, F17), off until the user agrees. Reads only the
//! time of the last keyboard or mouse input (GetLastInputInfo), never what
//! was typed or where the mouse went.
//!
//! - Running focus with no input for the set time: pause it and give the idle
//!   time back (the timer does the arithmetic). "我剛剛其實在" undoes it,
//!   and the next pause then needs another full stretch without input.
//! - Away, and input more than a minute after leaving: bring the window to
//!   the front ("歡迎回來"), once per time away. The user still presses
//!   「我回來了」 themselves.

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager, State as TauriState};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

use crate::consent::{self, Capability};
use crate::storage::Db;
use crate::timer::{Millis, Phase, State};

const THRESHOLD_KEY: &str = "idle.threshold_min";
pub const DEFAULT_MINUTES: u32 = 5;
pub const MAX_MINUTES: u32 = 60;
/// Input this soon after leaving is the click on 「離開一下」 itself.
const WELCOME_AFTER_MS: Millis = 60_000;
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// How long since the last keyboard or mouse input, in this session.
fn last_input_age_ms() -> Option<Millis> {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a valid, correctly sized LASTINPUTINFO.
    if !unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        return None;
    }
    // Both are milliseconds since boot that wrap every ~49.7 days.
    // SAFETY: a plain call.
    let now = unsafe { GetTickCount() };
    Some(Millis::from(now.wrapping_sub(info.dwTime)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Pause the running focus round, idle since this moment.
    Pause { idle_since: Millis },
    /// Raise the window for the user who just came back.
    Welcome { away_since: Millis },
}

/// What the watcher remembers between checks.
#[derive(Default)]
pub struct Watch {
    /// The last 「我剛剛其實在」: idle time is counted from here at the earliest.
    dismissed_at: AtomicI64,
    /// The time away (by its start) already welcomed.
    welcomed: AtomicI64,
}

impl Watch {
    pub fn dismiss(&self, now: Millis) {
        self.dismissed_at.store(now, Ordering::Relaxed);
    }
}

/// The rules, given the timer state and the last input time.
pub fn decide(
    state: State,
    now: Millis,
    last_input: Millis,
    threshold_ms: Millis,
    dismissed_at: Millis,
    welcomed: Millis,
) -> Option<Action> {
    match state {
        State::Running {
            phase: Phase::Focus,
            ..
        } => {
            let quiet_since = last_input.max(dismissed_at);
            (now - quiet_since >= threshold_ms).then_some(Action::Pause {
                idle_since: quiet_since,
            })
        }
        State::Away(a) if a.since != welcomed && last_input >= a.since + WELCOME_AFTER_MS => {
            Some(Action::Welcome {
                away_since: a.since,
            })
        }
        _ => None,
    }
}

pub fn threshold_minutes(db: &Db) -> u32 {
    db.get_setting(THRESHOLD_KEY)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|m| (1..=MAX_MINUTES).contains(m))
        .unwrap_or(DEFAULT_MINUTES)
}

fn check(app: &AppHandle) {
    let db = app.state::<Db>();
    if !consent::granted(&db, Capability::IdleDetection).unwrap_or(false) {
        return;
    }
    let Some(age) = last_input_age_ms() else {
        return;
    };
    let now = crate::now_ms();
    let watch = app.state::<Watch>();
    let action = decide(
        crate::timer_state(app),
        now,
        now - age,
        Millis::from(threshold_minutes(&db)) * 60_000,
        watch.dismissed_at.load(Ordering::Relaxed),
        watch.welcomed.load(Ordering::Relaxed),
    );
    match action {
        Some(Action::Pause { idle_since }) => {
            let _ = crate::pause_idle(app, idle_since);
        }
        Some(Action::Welcome { away_since }) => {
            watch.welcomed.store(away_since, Ordering::Relaxed);
            crate::attention::bring_to_front(app);
            let _ = app.emit("away:welcome", ());
        }
        None => {}
    }
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(CHECK_EVERY);
            check(&app);
        }
    });
}

#[tauri::command]
pub fn idle_threshold_get(db: TauriState<Db>) -> u32 {
    threshold_minutes(&db)
}

#[tauri::command]
pub fn idle_threshold_set(db: TauriState<Db>, minutes: u32) -> Result<(), String> {
    if !(1..=MAX_MINUTES).contains(&minutes) {
        return Err("out of range".into());
    }
    db.set_setting(THRESHOLD_KEY, &minutes.to_string())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::{Away, AwayReason, AwayReturn};

    const MIN: Millis = 60_000;
    const T0: Millis = 1_800_000_000_000;
    const FOCUS: State = State::Running {
        phase: Phase::Focus,
        ends_at: T0 + 50 * MIN,
    };

    fn away(since: Millis) -> State {
        State::Away(Away {
            reason: AwayReason::Bathroom,
            since,
            until: since + 10 * MIN,
            back: AwayReturn::Idle,
            announced: false,
            extended: 0,
            shown_from: since,
        })
    }

    #[test]
    fn focus_pauses_after_the_set_time_without_input() {
        let at = |idle| decide(FOCUS, T0 + idle, T0, 5 * MIN, 0, 0);
        assert_eq!(at(5 * MIN - 1000), None);
        assert_eq!(at(5 * MIN), Some(Action::Pause { idle_since: T0 }));
    }

    #[test]
    fn still_here_needs_another_full_stretch() {
        // Dismissed at 6 minutes without touching anything since T0.
        let dismissed = T0 + 6 * MIN;
        assert_eq!(
            decide(FOCUS, T0 + 10 * MIN, T0, 5 * MIN, dismissed, 0),
            None
        );
        assert_eq!(
            decide(FOCUS, T0 + 11 * MIN, T0, 5 * MIN, dismissed, 0),
            Some(Action::Pause {
                idle_since: dismissed
            })
        );
    }

    #[test]
    fn breaks_pauses_and_idle_are_left_alone() {
        let brk = State::Running {
            phase: Phase::ShortBreak,
            ends_at: T0 + 10 * MIN,
        };
        for state in [
            brk,
            State::Idle,
            State::AwaitingStart,
            State::Paused { remaining: MIN },
        ] {
            assert_eq!(decide(state, T0 + 60 * MIN, T0, 5 * MIN, 0, 0), None);
        }
    }

    #[test]
    fn coming_back_is_noticed_once_and_not_in_the_first_minute() {
        let since = T0;
        // The click on 離開一下 itself.
        assert_eq!(
            decide(away(since), T0 + 30_000, T0 + 20_000, 5 * MIN, 0, 0),
            None
        );
        assert_eq!(
            decide(away(since), T0 + 8 * MIN, T0 + 8 * MIN, 5 * MIN, 0, 0),
            Some(Action::Welcome { away_since: since })
        );
        // Already welcomed for this time away.
        assert_eq!(
            decide(away(since), T0 + 9 * MIN, T0 + 9 * MIN, 5 * MIN, 0, since),
            None
        );
    }

    #[test]
    fn the_threshold_setting_falls_back_to_five_minutes() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(threshold_minutes(&db), 5);
        db.set_setting(THRESHOLD_KEY, "12").unwrap();
        assert_eq!(threshold_minutes(&db), 12);
        db.set_setting(THRESHOLD_KEY, "0").unwrap();
        assert_eq!(threshold_minutes(&db), 5);
        db.set_setting(THRESHOLD_KEY, "junk").unwrap();
        assert_eq!(threshold_minutes(&db), 5);
    }
}
