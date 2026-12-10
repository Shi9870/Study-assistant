//! The intercept window: shown when the monitor stops a program. It tells
//! the user why, offers "開始一輪專注", and for the open-hours rule offers
//! "仍要開啟" behind the configured unlock level.
//!
//! The unlock wait is timed here, not in the window, so it cannot be cut
//! short from the UI. An unlock lifts only the open-hours rule.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

use crate::blocking_prefs;
use crate::monitor::Intercepted;
use crate::open_hours::{self, UnlockError, UnlockLevel};
use crate::services::{OpenHours, Service};
use crate::storage::Db;
use crate::timer::{Millis, State as TimerState};
use crate::{AppTimer, block_log, calendar_store, early_end, now_ms, service_store, sessions};

const LABEL: &str = "intercept";

/// The latest interception, read by the window when it opens.
#[derive(Default)]
pub struct LastIntercept(Mutex<Option<Intercepted>>);

/// Unlock waits in progress: service id -> (started at, level at start).
#[derive(Default)]
pub struct UnlockWaits(Mutex<HashMap<i64, (Millis, UnlockLevel)>>);

/// The window covers the screen: a blocked program that could not be
/// closed is still running.
#[derive(Default)]
pub struct Covering(AtomicBool);

fn build(app: &AppHandle) -> Option<WebviewWindow> {
    WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("intercept.html".into()))
        .title("已攔截")
        .inner_size(460.0, 440.0)
        .resizable(false)
        .always_on_top(true)
        .center()
        .focused(true)
        .build()
        .ok()
}

fn raise(w: &WebviewWindow) {
    let _ = w.unminimize();
    let _ = w.show();
    let _ = w.set_focus();
}

/// Shows the window for `i` (reusing it if already open).
pub fn show(app: &AppHandle, i: &Intercepted) {
    *app.state::<LastIntercept>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(i.clone());
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = app.emit_to(LABEL, "intercept:show", ());
        raise(&w);
        return;
    }
    build(app);
}

/// Covers the screen while `on`, and brings the window back if it was
/// closed, minimized or left behind. Called on every monitor tick while a
/// program that could not be closed runs; leaving does nothing when not
/// covering.
pub fn set_cover(app: &AppHandle, on: bool) {
    let was = app.state::<Covering>().0.swap(on, Ordering::SeqCst);
    if !on {
        if was && let Some(w) = app.get_webview_window(LABEL) {
            let _ = w.set_fullscreen(false);
            let _ = w.center();
            let _ = app.emit_to(LABEL, "intercept:cover", false);
        }
        return;
    }
    let Some(w) = app.get_webview_window(LABEL).or_else(|| build(app)) else {
        return;
    };
    if !was {
        let _ = w.set_fullscreen(true);
        let _ = app.emit_to(LABEL, "intercept:cover", true);
    }
    let shown = w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(true);
    if !was || !shown || !w.is_focused().unwrap_or(false) {
        raise(&w);
    }
}

/// What the intercept window and the browser's blocked page show about a
/// service right now.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStatus {
    pub open_hours: Option<OpenHours>,
    /// When the service next opens by its hours (ms), if it ever does.
    pub next_open_ms: Option<Millis>,
    pub rounds_today: u32,
    pub unlock_level: UnlockLevel,
    /// "開始一輪專注" is possible (timer idle or waiting to start).
    pub can_start_focus: bool,
    /// A focus round is running or paused right now.
    pub in_focus: bool,
    /// Today follows the 假日 open hours (a weekend or a 假日 in the calendar).
    pub day_off: bool,
}

pub fn status(db: &Db, timer: TimerState, service: Option<&Service>, now: Millis) -> ServiceStatus {
    let hours = service.map(|s| s.hours.clone());
    let holidays = calendar_store::holidays_near(db, today(now));
    let next_open_ms = hours
        .as_ref()
        .and_then(|h| open_hours::next_open_start(h, &holidays, block_log::to_local(now)))
        .map(block_log::to_ms);
    ServiceStatus {
        open_hours: hours,
        next_open_ms,
        rounds_today: sessions::focus_completed_on(db, &sessions::local_date(now)).unwrap_or(0),
        unlock_level: blocking_prefs::current(db, today(now)).unlock_level,
        can_start_focus: matches!(timer, TimerState::Idle | TimerState::AwaitingStart),
        in_focus: early_end::in_focus(timer),
        day_off: open_hours::is_day_off(today(now), &holidays),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InterceptView {
    #[serde(flatten)]
    pub intercepted: Intercepted,
    #[serde(flatten)]
    pub status: ServiceStatus,
    /// The window covers the screen (see `set_cover`).
    pub covering: bool,
}

fn today(now: Millis) -> chrono::NaiveDate {
    block_log::to_local(now).date()
}

#[tauri::command]
pub fn intercept_current(
    db: State<Db>,
    timer: State<AppTimer>,
    last: State<LastIntercept>,
    covering: State<Covering>,
) -> Option<InterceptView> {
    let i = last.0.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let now = now_ms();
    let service: Option<Service> = i.service_id.and_then(|id| service_store::get(&db, id).ok());
    let state = timer.0.lock().unwrap_or_else(|e| e.into_inner()).state();
    Some(InterceptView {
        status: status(&db, state, service.as_ref(), now),
        intercepted: i,
        covering: covering.0.load(Ordering::SeqCst),
    })
}

/// Hides the window; it is reused for the next interception. Not while it
/// covers the screen.
#[tauri::command]
pub fn intercept_hide(window: WebviewWindow, covering: State<Covering>) {
    if !covering.0.load(Ordering::SeqCst) {
        let _ = window.hide();
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnlockTicket {
    pub level: UnlockLevel,
    pub wait_ms: Millis,
}

/// "仍要開啟" was pressed: starts the wait for this service.
#[tauri::command]
pub fn unlock_begin(db: State<Db>, waits: State<UnlockWaits>, service_id: i64) -> UnlockTicket {
    begin(&db, &waits, service_id, now_ms())
}

pub fn begin(db: &Db, waits: &UnlockWaits, service_id: i64, now: Millis) -> UnlockTicket {
    let level = blocking_prefs::current(db, today(now)).unlock_level;
    waits
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(service_id, (now, level));
    UnlockTicket {
        level,
        wait_ms: level.wait_ms(),
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UnlockFailure {
    NotStarted,
    TooSoon { remaining_ms: i64 },
    ReasonRequired,
    NotFound,
    Storage,
}

impl From<UnlockError> for UnlockFailure {
    fn from(e: UnlockError) -> Self {
        match e {
            UnlockError::TooSoon { remaining_ms } => Self::TooSoon { remaining_ms },
            UnlockError::ReasonRequired => Self::ReasonRequired,
        }
    }
}

/// Finishes an unlock once the wait is over (and a reason is given when the
/// level asks for one). Returns when the unlock ends.
#[tauri::command]
pub fn unlock_finish(
    db: State<Db>,
    waits: State<UnlockWaits>,
    service_id: i64,
    reason: String,
) -> Result<Millis, UnlockFailure> {
    finish(&db, &waits, service_id, &reason, now_ms())
}

pub fn finish(
    db: &Db,
    waits: &UnlockWaits,
    service_id: i64,
    reason: &str,
    now: Millis,
) -> Result<Millis, UnlockFailure> {
    let (started, level) = *waits
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&service_id)
        .ok_or(UnlockFailure::NotStarted)?;
    open_hours::unlock_ready(level, now - started, reason)?;
    let service = service_store::get(db, service_id).map_err(|_| UnlockFailure::NotFound)?;
    let until = block_log::to_ms(open_hours::unlock_until(
        &service.hours,
        &calendar_store::holidays_near(db, today(now)),
        block_log::to_local(now),
    ));
    let reason = level.needs_reason().then_some(reason);
    block_log::record_unlock(db, now, service_id, &service.name, level, reason, until)
        .map_err(|_| UnlockFailure::Storage)?;
    waits
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&service_id);
    Ok(until)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocking_prefs::BlockingPrefs;
    use crate::open_hours::{Context, EarlyOpen, NO_HOLIDAYS, verdict};

    fn at(h: u32, m: u32, s: u32) -> Millis {
        // 2025-01-03 is a Friday.
        block_log::to_ms(
            chrono::NaiveDate::from_ymd_opt(2025, 1, 3)
                .unwrap()
                .and_hms_opt(h, m, s)
                .unwrap(),
        )
    }

    fn setup(level: UnlockLevel) -> (Db, Service) {
        let db = Db::open_in_memory().unwrap();
        let prefs = BlockingPrefs {
            unlock_level: level,
            early_open: EarlyOpen::default(),
        };
        // Saving a stricter level applies at once.
        blocking_prefs::save(&db, prefs, today(at(10, 0, 0))).unwrap();
        let steam = service_store::list(&db)
            .unwrap()
            .into_iter()
            .find(|s| s.template_key.as_deref() == Some("steam"))
            .unwrap();
        (db, steam)
    }

    fn hours_blocked(db: &Db, s: &Service, now: Millis) -> bool {
        let unlocks = block_log::active_unlocks(db, now).unwrap();
        verdict(
            s,
            &Context {
                now: block_log::to_local(now),
                focus_active: false,
                ticked: &[],
                unlocks: &unlocks,
                rounds_today: 0,
                early_open: EarlyOpen::default(),
                holidays: &NO_HOLIDAYS,
            },
        )
        .hours
    }

    #[test]
    fn finishing_needs_a_started_wait() {
        let (db, steam) = setup(UnlockLevel::Lenient);
        let waits = UnlockWaits::default();
        let r = finish(&db, &waits, steam.id.unwrap(), "", at(10, 0, 0));
        assert_eq!(r, Err(UnlockFailure::NotStarted));
    }

    #[test]
    fn lenient_unlock_after_ten_seconds_holds_until_the_evening() {
        let (db, steam) = setup(UnlockLevel::Lenient);
        let id = steam.id.unwrap();
        let waits = UnlockWaits::default();
        assert!(hours_blocked(&db, &steam, at(10, 0, 0)));
        let ticket = begin(&db, &waits, id, at(10, 0, 0));
        assert_eq!(ticket.wait_ms, 10_000);
        assert!(matches!(
            finish(&db, &waits, id, "", at(10, 0, 9)),
            Err(UnlockFailure::TooSoon { .. })
        ));
        let until = finish(&db, &waits, id, "", at(10, 0, 10)).unwrap();
        assert_eq!(until, at(18, 0, 0));
        // Not intercepted again until it opens anyway.
        assert!(!hours_blocked(&db, &steam, at(10, 1, 0)));
        assert!(!hours_blocked(&db, &steam, at(17, 59, 0)));
        // The wait is used up: a second finish needs a new start.
        assert_eq!(
            finish(&db, &waits, id, "", at(10, 5, 0)),
            Err(UnlockFailure::NotStarted)
        );
    }

    #[test]
    fn strict_unlock_needs_five_minutes_and_a_reason() {
        let (db, steam) = setup(UnlockLevel::Strict);
        let id = steam.id.unwrap();
        let waits = UnlockWaits::default();
        assert_eq!(
            begin(&db, &waits, id, at(10, 0, 0)).level,
            UnlockLevel::Strict
        );
        assert!(matches!(
            finish(&db, &waits, id, "朋友約", at(10, 4, 59)),
            Err(UnlockFailure::TooSoon { .. })
        ));
        assert_eq!(
            finish(&db, &waits, id, " ", at(10, 5, 0)),
            Err(UnlockFailure::ReasonRequired)
        );
        assert!(finish(&db, &waits, id, "朋友約", at(10, 5, 0)).is_ok());
        assert!(!hours_blocked(&db, &steam, at(10, 6, 0)));
    }

    #[test]
    fn the_level_is_fixed_when_the_wait_starts() {
        let (db, steam) = setup(UnlockLevel::Standard);
        let id = steam.id.unwrap();
        let waits = UnlockWaits::default();
        begin(&db, &waits, id, at(10, 0, 0));
        // Tightening the level mid-wait does not change this wait.
        let strict = BlockingPrefs {
            unlock_level: UnlockLevel::Strict,
            early_open: EarlyOpen::default(),
        };
        blocking_prefs::save(&db, strict, today(at(10, 0, 0))).unwrap();
        assert!(finish(&db, &waits, id, "", at(10, 1, 0)).is_ok());
    }

    #[test]
    fn the_view_serializes_without_clashing_keys() {
        let view = InterceptView {
            intercepted: Intercepted {
                at: 1,
                service_id: Some(2),
                service_name: "Steam".into(),
                focus: false,
                hours: true,
                access_denied: false,
            },
            status: ServiceStatus {
                open_hours: Some(OpenHours::default()),
                next_open_ms: None,
                rounds_today: 0,
                unlock_level: UnlockLevel::Lenient,
                can_start_focus: true,
                in_focus: false,
                day_off: false,
            },
            covering: false,
        };
        let v = serde_json::to_value(&view).unwrap();
        assert_eq!(v["hours"], serde_json::json!(true));
        assert!(v["openHours"]["weekday"].is_object());
        assert_eq!(v["serviceName"], "Steam");
        assert_eq!(v["canStartFocus"], serde_json::json!(true));
        assert_eq!(v["covering"], serde_json::json!(false));
    }
}
