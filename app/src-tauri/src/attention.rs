//! What happens when time is up (focus or break ended, focus interrupted by
//! sleep, the time away is up, or focus paused for no input): bring the window
//! to the front and/or show a Windows notification.
//! Each is a user setting, both default on. Only clock-driven events trigger
//! them, never the user's own clicks.
//!
//! Windows blocks background apps from stealing focus, so the window is pinned
//! on top briefly (always allowed), focused if possible, the taskbar button is
//! flashed as a fallback, and then it is unpinned so it does not keep covering
//! other apps. Notifications are silent: the app plays its own chime.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager, UserAttentionType};
use tauri_plugin_notification::NotificationExt;

use crate::timer::{Event, Phase};

pub struct AlertPrefs {
    raise: AtomicBool,
    toast: AtomicBool,
}

impl Default for AlertPrefs {
    fn default() -> Self {
        Self {
            raise: AtomicBool::new(true),
            toast: AtomicBool::new(true),
        }
    }
}

/// Title and body for a clock-driven event; `None` for everything else.
/// Generic text only: no task names or personal data.
pub fn time_up_message(ev: &Event) -> Option<(&'static str, &'static str)> {
    match ev {
        Event::PhaseCompleted {
            phase: Phase::Focus,
            ..
        } => Some(("專注結束", "休息一下，起來走走吧。")),
        Event::PhaseCompleted { .. } => Some(("休息結束", "回來繼續吧。")),
        Event::FocusInterrupted { .. } => Some(("專注中斷", "電腦睡著了，這一輪不計入完成。")),
        Event::AwayTimeUp { .. } => Some(("離開時間到了", "回來後按「我回來了」，或再延長一下。")),
        Event::IdlePaused { .. } => Some((
            "你好像離開了",
            "專注先暫停了，沒在的時間已經補回來。回來後按「繼續專注」。",
        )),
        _ => None,
    }
}

pub fn on_events(app: &AppHandle, events: &[Event]) {
    // After catching up on several phases, only the latest one matters.
    let Some((title, body)) = events.iter().rev().find_map(time_up_message) else {
        return;
    };
    let prefs = app.state::<AlertPrefs>();
    if prefs.raise.load(Ordering::Relaxed) {
        bring_to_front(app);
    }
    if prefs.toast.load(Ordering::Relaxed) {
        let _ = app.notification().builder().title(title).body(body).show();
    }
}

pub(crate) fn bring_to_front(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_always_on_top(true);
    let _ = w.set_focus();
    let _ = w.request_user_attention(Some(UserAttentionType::Critical));
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        let _ = w.set_always_on_top(false);
    });
}

#[tauri::command]
pub fn set_alert_prefs(state: tauri::State<AlertPrefs>, raise: bool, toast: bool) {
    state.raise.store(raise, Ordering::Relaxed);
    state.toast.store(toast, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_clock_driven_events_alert() {
        let focus_done = Event::PhaseCompleted {
            phase: Phase::Focus,
            at: 0,
            length_ms: 1,
        };
        let break_done = Event::PhaseCompleted {
            phase: Phase::ShortBreak,
            at: 0,
            length_ms: 1,
        };
        assert_eq!(time_up_message(&focus_done).unwrap().0, "專注結束");
        assert_eq!(time_up_message(&break_done).unwrap().0, "休息結束");
        assert!(
            time_up_message(&Event::FocusInterrupted {
                at: 0,
                slept_ms: 1,
                focused_ms: 0,
            })
            .is_some()
        );
        assert!(time_up_message(&Event::Stopped { at: 0 }).is_none());
        let skipped = Event::BreakSkipped {
            phase: Phase::ShortBreak,
            at: 0,
            remaining_ms: 1,
        };
        assert!(time_up_message(&skipped).is_none());
        let started = Event::PhaseStarted {
            phase: Phase::Focus,
            at: 0,
            ends_at: 1,
        };
        assert!(time_up_message(&started).is_none());
    }

    #[test]
    fn away_time_up_alerts_but_the_user_s_own_clicks_do_not() {
        assert_eq!(
            time_up_message(&Event::AwayTimeUp { at: 0 }).map(|m| m.0),
            Some("離開時間到了")
        );
        let started = Event::AwayStarted {
            at: 0,
            until: 1,
            reason: crate::timer::AwayReason::Bathroom,
        };
        assert!(time_up_message(&started).is_none());
        assert!(time_up_message(&Event::AwayExtended { at: 0, until: 1 }).is_none());
        assert!(time_up_message(&Event::Returned { at: 0, away_ms: 1 }).is_none());
    }

    #[test]
    fn an_idle_pause_alerts_so_the_user_sees_it_on_return() {
        let paused = Event::IdlePaused {
            at: 0,
            idle_ms: 1,
            remaining_ms: 1,
        };
        assert_eq!(time_up_message(&paused).map(|m| m.0), Some("你好像離開了"));
    }
}
