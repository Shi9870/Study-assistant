//! System tray icon (F1): tooltip shows the phase and remaining time; left click
//! opens the window; menu has "show", "I'm back" (only while away) and "quit".
//! Closing the window hides it to the tray so the timer keeps running; quitting
//! is done from the tray menu.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Wry};

use crate::timer::{Phase, Snapshot};

const TRAY_ID: &str = "main";

/// The "I'm back" menu item, enabled only while away. `enabled` remembers what
/// was last set so the menu is touched only when it changes.
struct BackItem {
    item: MenuItem<Wry>,
    enabled: AtomicBool,
}

pub fn setup(app: &App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "顯示視窗", true, None::<&str>)?;
    let back = MenuItem::with_id(app, "back", "我回來了", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "結束程式", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &back, &quit])?;
    app.manage(BackItem {
        item: back,
        enabled: AtomicBool::new(false),
    });

    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Study Assistant")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "back" => {
                let _ = crate::come_back(app);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn update(app: &AppHandle, snap: &Snapshot) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip(snap)));
    }
    if let Some(back) = app.try_state::<BackItem>() {
        let away = snap.away.is_some();
        if back.enabled.swap(away, Ordering::Relaxed) != away {
            let _ = back.item.set_enabled(away);
        }
    }
}

fn mmss(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}

pub fn tooltip(s: &Snapshot) -> String {
    let left = s.remaining_ms.map(mmss).unwrap_or_default();
    match (s.state, s.phase) {
        ("running", Some(Phase::Focus)) => format!("專注中 · 剩 {left}"),
        ("running", Some(Phase::ShortBreak)) => format!("短休息 · 剩 {left}"),
        ("running", Some(Phase::LongBreak)) => format!("長休息 · 剩 {left}"),
        ("paused", _) => format!("已暫停 · 剩 {left}"),
        ("awaitingStart", _) => "休息結束 · 按「開始專注」繼續".into(),
        ("away", _) => match &s.away {
            Some(a) if a.overtime_ms > 0 => {
                format!("離開時間到了 · 已超過 {}", mmss(a.overtime_ms))
            }
            _ => format!("離開中 · 剩 {left}"),
        },
        _ => "Study Assistant · 準備開始".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(state: &'static str, phase: Option<Phase>, remaining_ms: Option<i64>) -> Snapshot {
        Snapshot {
            state,
            phase,
            remaining_ms,
            total_ms: 3_000_000,
            cycle_position: 0,
            long_break_every: 4,
            away: None,
        }
    }

    #[test]
    fn tooltip_shows_phase_and_remaining_time() {
        let s = snap("running", Some(Phase::Focus), Some(1_394_001));
        assert_eq!(tooltip(&s), "專注中 · 剩 23:15");
        let s = snap("running", Some(Phase::LongBreak), Some(60_000));
        assert_eq!(tooltip(&s), "長休息 · 剩 01:00");
        let s = snap("paused", Some(Phase::Focus), Some(5_000));
        assert_eq!(tooltip(&s), "已暫停 · 剩 00:05");
        assert_eq!(
            tooltip(&snap("idle", None, None)),
            "Study Assistant · 準備開始"
        );
    }

    #[test]
    fn tooltip_shows_time_away_and_overtime() {
        use crate::timer::{AwayReason, AwayReturn, AwaySnapshot};
        let away = |overtime_ms| Snapshot {
            away: Some(AwaySnapshot {
                reason: AwayReason::Bathroom,
                until_ms: 0,
                overtime_ms,
                back: AwayReturn::Idle,
            }),
            ..snap(
                "away",
                None,
                Some(if overtime_ms > 0 { 0 } else { 125_000 }),
            )
        };
        assert_eq!(tooltip(&away(0)), "離開中 · 剩 02:05");
        assert_eq!(tooltip(&away(61_000)), "離開時間到了 · 已超過 01:01");
    }
}
