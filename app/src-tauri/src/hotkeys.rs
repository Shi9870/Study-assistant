//! Hotkeys (SPEC F13), kept to two so they are quick to remember:
//!
//! - Ctrl+Alt+F "下一步": start focus, pause or resume it, or come back from
//!   stepping away. Nothing during a break, so a stray press cannot skip it.
//! - Ctrl+Alt+A "離開一下": the bathroom, 10 minutes, without a menu.
//!
//! They work from any program; in the main window, F and A alone do the same
//! (handled by the UI). One switch turns both on or off (default on). A key
//! another program already holds is reported in the settings.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager, State as TauriState};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};
use tauri_plugin_notification::NotificationExt;

use crate::storage::Db;
use crate::timer::{AwayReason, Millis, Phase, Snapshot, State, Timer, TimerError};

const ENABLED_KEY: &str = "hotkeys.enabled";
/// "離開一下" from a hotkey: the bathroom, 10 minutes.
const AWAY_MINUTES: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Hotkey {
    Next,
    Away,
}

impl Hotkey {
    const ALL: [Hotkey; 2] = [Hotkey::Next, Hotkey::Away];

    fn shortcut(self) -> Shortcut {
        let key = match self {
            Self::Next => Code::KeyF,
            Self::Away => Code::KeyA,
        };
        Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), key)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Next => "Ctrl+Alt+F",
            Self::Away => "Ctrl+Alt+A",
        }
    }

    fn from_shortcut(s: &Shortcut) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.shortcut() == *s)
    }
}

/// What "下一步" does in each state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Start,
    Pause,
    Resume,
    ComeBack,
}

pub fn next_step(state: State) -> Option<Step> {
    match state {
        State::Idle | State::AwaitingStart => Some(Step::Start),
        State::Running {
            phase: Phase::Focus,
            ..
        } => Some(Step::Pause),
        State::Paused { .. } => Some(Step::Resume),
        State::Away(_) => Some(Step::ComeBack),
        State::Running { .. } => None,
    }
}

/// The notification after a press, so it is clear from another program
/// whether it did anything.
fn message(key: Hotkey, step: Option<Step>, ok: bool) -> &'static str {
    match (key, step, ok) {
        (Hotkey::Next, Some(Step::Start), true) => "已開始專注",
        (Hotkey::Next, Some(Step::Pause), true) => "已暫停",
        (Hotkey::Next, Some(Step::Resume), true) => "繼續專注",
        (Hotkey::Next, Some(Step::ComeBack), true) => "歡迎回來",
        (Hotkey::Next, None, _) => "休息中，快捷鍵不動作",
        (Hotkey::Away, _, true) => "離開一下：上廁所 10 分鐘",
        (Hotkey::Away, _, false) => "現在不能離開一下",
        (Hotkey::Next, _, false) => "現在不能這樣操作",
    }
}

/// Does what the key means right now.
fn act(app: &AppHandle, key: Hotkey) -> (Option<Step>, Result<Snapshot, TimerError>) {
    match key {
        Hotkey::Next => {
            let step = next_step(crate::timer_state(app));
            let result = match step {
                Some(Step::Start) => crate::start_focus(app),
                Some(Step::Pause) => crate::act(app, Timer::pause),
                Some(Step::Resume) => crate::act(app, Timer::resume),
                Some(Step::ComeBack) => crate::come_back(app),
                None => Err(TimerError::InvalidTransition { action: "next" }),
            };
            (step, result)
        }
        Hotkey::Away => (
            None,
            crate::act(app, |t, now| {
                t.leave(
                    now,
                    AwayReason::Bathroom,
                    Millis::from(AWAY_MINUTES) * 60_000,
                )
            }),
        ),
    }
}

/// A global press: act, then say what happened.
pub fn on_press(app: &AppHandle, shortcut: &Shortcut) {
    let Some(key) = Hotkey::from_shortcut(shortcut) else {
        return;
    };
    let (step, result) = act(app, key);
    let _ = app
        .notification()
        .builder()
        .title(message(key, step, result.is_ok()))
        .show();
}

/// Keys that could not be registered (held by another program).
#[derive(Default)]
pub struct Failed(Mutex<Vec<Hotkey>>);

pub fn enabled(db: &Db) -> bool {
    db.get_setting(ENABLED_KEY).ok().flatten().as_deref() != Some("false")
}

/// Registers both keys, or removes them.
pub fn apply(app: &AppHandle, on: bool) {
    let gs = app.global_shortcut();
    let mut failed = Vec::new();
    for key in Hotkey::ALL {
        let s = key.shortcut();
        if on {
            if !gs.is_registered(s) && gs.register(s).is_err() {
                failed.push(key);
            }
        } else if gs.is_registered(s) {
            let _ = gs.unregister(s);
        }
    }
    *app.state::<Failed>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = failed;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyStatus {
    key: Hotkey,
    label: &'static str,
    /// Another program already uses it.
    taken: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    enabled: bool,
    keys: Vec<KeyStatus>,
}

fn status(db: &Db, failed: &Failed) -> Status {
    let failed = failed.0.lock().unwrap_or_else(|e| e.into_inner());
    Status {
        enabled: enabled(db),
        keys: Hotkey::ALL
            .into_iter()
            .map(|key| KeyStatus {
                key,
                label: key.label(),
                taken: failed.contains(&key),
            })
            .collect(),
    }
}

#[tauri::command]
pub fn hotkeys_status(db: TauriState<Db>, failed: TauriState<Failed>) -> Status {
    status(&db, &failed)
}

#[tauri::command]
pub fn hotkeys_set_enabled(
    app: AppHandle,
    db: TauriState<Db>,
    failed: TauriState<Failed>,
    enabled: bool,
) -> Result<Status, String> {
    db.set_setting(ENABLED_KEY, if enabled { "true" } else { "false" })
        .map_err(|e| e.to_string())?;
    apply(&app, enabled);
    Ok(status(&db, &failed))
}

/// F or A pressed in the main window: the same as the global key, without a
/// notification (the window shows the change). Off with the switch.
#[tauri::command]
pub fn hotkey_press(
    app: AppHandle,
    db: TauriState<Db>,
    key: Hotkey,
) -> Result<Snapshot, TimerError> {
    if !enabled(&db) {
        return Err(TimerError::InvalidTransition { action: "hotkey" });
    }
    act(&app, key).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::{Away, AwayReturn};

    #[test]
    fn next_does_the_natural_thing_in_each_state() {
        assert_eq!(next_step(State::Idle), Some(Step::Start));
        assert_eq!(next_step(State::AwaitingStart), Some(Step::Start));
        let focus = State::Running {
            phase: Phase::Focus,
            ends_at: 1,
        };
        assert_eq!(next_step(focus), Some(Step::Pause));
        assert_eq!(
            next_step(State::Paused { remaining: 1 }),
            Some(Step::Resume)
        );
        let away = State::Away(Away {
            reason: AwayReason::Bathroom,
            since: 0,
            until: 1,
            back: AwayReturn::Idle,
            announced: false,
            extended: 0,
            shown_from: 0,
        });
        assert_eq!(next_step(away), Some(Step::ComeBack));
    }

    #[test]
    fn next_never_touches_a_break() {
        for phase in [Phase::ShortBreak, Phase::LongBreak] {
            assert_eq!(next_step(State::Running { phase, ends_at: 1 }), None);
        }
        assert_eq!(message(Hotkey::Next, None, false), "休息中，快捷鍵不動作");
    }

    #[test]
    fn the_keys_are_ctrl_alt_f_and_a() {
        assert_eq!(
            Hotkey::Next.shortcut(),
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyF)
        );
        assert_eq!(
            Hotkey::from_shortcut(&Hotkey::Away.shortcut()),
            Some(Hotkey::Away)
        );
        let other = Shortcut::new(Some(Modifiers::CONTROL), Code::KeyF);
        assert_eq!(Hotkey::from_shortcut(&other), None);
    }

    #[test]
    fn hotkeys_are_on_unless_turned_off() {
        let db = Db::open_in_memory().unwrap();
        assert!(enabled(&db));
        db.set_setting(ENABLED_KEY, "false").unwrap();
        assert!(!enabled(&db));
        db.set_setting(ENABLED_KEY, "true").unwrap();
        assert!(enabled(&db));
    }
}
