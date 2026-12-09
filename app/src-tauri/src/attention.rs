//! Brings the main window to the front when time is up (focus or break ended),
//! so the user sees it without the window having to stay always-on-top.
//!
//! Windows blocks background apps from stealing focus, so this pins the window
//! on top briefly (always allowed), tries to focus it, flashes the taskbar as a
//! fallback, then unpins so it does not keep covering other apps.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager, UserAttentionType};

use crate::timer::Event;

/// User setting "bring the window to the front when time is up" (default on).
pub struct BringToFront(pub AtomicBool);

impl Default for BringToFront {
    fn default() -> Self {
        Self(AtomicBool::new(true))
    }
}

/// True for transitions driven by the clock, not by the user's own clicks.
pub fn is_time_up(ev: &Event) -> bool {
    matches!(
        ev,
        Event::PhaseCompleted { .. } | Event::FocusInterrupted { .. }
    )
}

pub fn on_events(app: &AppHandle, events: &[Event]) {
    let enabled = app.state::<BringToFront>().0.load(Ordering::Relaxed);
    if enabled && events.iter().any(is_time_up) {
        bring_to_front(app);
    }
}

fn bring_to_front(app: &AppHandle) {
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
pub fn set_bring_to_front(state: tauri::State<BringToFront>, enabled: bool) {
    state.0.store(enabled, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::Phase;

    #[test]
    fn only_clock_driven_events_raise_the_window() {
        assert!(is_time_up(&Event::PhaseCompleted {
            phase: Phase::Focus,
            at: 0
        }));
        assert!(is_time_up(&Event::FocusInterrupted { at: 0, slept_ms: 1 }));
        assert!(!is_time_up(&Event::Stopped { at: 0 }));
        assert!(!is_time_up(&Event::BreakSkipped {
            phase: Phase::ShortBreak,
            at: 0,
            remaining_ms: 1
        }));
        assert!(!is_time_up(&Event::PhaseStarted {
            phase: Phase::Focus,
            at: 0,
            ends_at: 1
        }));
    }
}
