mod attention;
pub mod block_log;
mod blocking_prefs;
mod blocking_window;
mod browser_link;
mod calendar_rules;
mod calendar_store;
mod calendar_window;
mod consent;
mod discord;
pub mod domains;
mod early_end;
mod error_log;
mod focus_task;
mod holiday_eligibility;
mod hotkeys;
pub mod ics;
mod idle;
mod intercept;
mod keep_awake;
mod link;
mod loosening;
mod monitor;
pub mod native;
mod observe;
pub mod open_hours;
mod phone;
mod plan_engine;
mod plan_progress;
mod plan_proposals;
mod plan_settings;
mod plan_tasks;
pub mod processes;
mod profile_commands;
pub mod profiles;
pub mod programs;
mod secrets;
mod service_pending;
mod service_store;
pub mod services;
pub mod sessions;
mod settings_window;
mod site_rules;
mod sprite;
mod stats;
pub mod storage;
pub mod timer;
mod tray;

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use storage::{Db, StorageError};
use tauri::{AppHandle, Emitter, Manager, State};
use timer::{Event, Millis, Snapshot, Timer, TimerConfig, TimerError};

/// The single timer instance; every feature reads state from here (see SPEC state machine).
struct AppTimer(Mutex<Timer>);

pub(crate) fn now_ms() -> Millis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as Millis)
        .unwrap_or(0)
}

/// Writes the session rows of `events`, each focus row with the task its
/// round was started for. Called with the timer lock held, right after the
/// events were made, so rows are written in the order the events happened
/// (`publish` may run out of order). Returns the failure to report once
/// the lock is released.
fn log_sessions(app: &AppHandle, events: &[Event]) -> Option<StorageError> {
    focus_task::log_events(
        &app.state::<focus_task::FocusTask>(),
        &app.state::<Db>(),
        events,
    )
    .err()
}

/// Session rows that could not be written: the timer goes on, but the loss
/// is noted on stderr and in errors.log in the app's data folder.
fn report_log_failure(app: &AppHandle, events: &[Event], e: &StorageError) {
    let kinds: Vec<_> = sessions::records_from(events, &[])
        .iter()
        .map(|r| r.kind)
        .collect();
    let line = format!("{} session rows not written {kinds:?}: {e}\n", now_ms());
    eprint!("{line}");
    if let Ok(dir) = app.path().app_data_dir() {
        let _ = error_log::append(&dir, &line);
    }
}

/// Pushes the latest snapshot (and any events) to the UI. Session rows are
/// already written (`log_sessions`).
fn publish(app: &AppHandle, events: &[Event], snap: &Snapshot) {
    if !events.is_empty() {
        app.state::<early_end::EarlyEnd>().on_events(events);
        let _ = app.emit("timer:events", events);
        attention::on_events(app, events);
        if let Some(away) = &snap.away {
            for e in events {
                if let Event::AwayTimeUp { at } = e {
                    phone::on_time_up(app, *at, away);
                }
            }
        }
    }
    let _ = app.emit("timer:snapshot", snap);
    observe::publish(app, snap);
    tray::update(app, snap);
    app.state::<keep_awake::KeepAwake>()
        .update(snap.away.is_some());
}

/// Runs one timer action under the lock, then publishes the result.
pub(crate) fn act(
    app: &AppHandle,
    f: impl FnOnce(&mut Timer, Millis) -> Result<Vec<Event>, TimerError>,
) -> Result<Snapshot, TimerError> {
    let now = now_ms();
    let timer = app.state::<AppTimer>();
    let (events, snap, failed) = {
        let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
        let events = f(&mut t, now)?;
        let failed = log_sessions(app, &events);
        (events, t.snapshot(now), failed)
    };
    if let Some(e) = failed {
        report_log_failure(app, &events, &e);
    }
    publish(app, &events, &snap);
    Ok(snap)
}

#[tauri::command]
fn timer_snapshot(timer: State<AppTimer>) -> Snapshot {
    let t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    t.snapshot(now_ms())
}

/// Starts a focus round (timer idle or waiting for the next round).
pub(crate) fn start_focus(app: &AppHandle) -> Result<Snapshot, TimerError> {
    act(app, Timer::start)
}

#[tauri::command]
fn timer_start(app: AppHandle) -> Result<Snapshot, TimerError> {
    start_focus(&app)
}

#[tauri::command]
fn timer_pause(app: AppHandle) -> Result<Snapshot, TimerError> {
    act(&app, Timer::pause)
}

#[tauri::command]
fn timer_resume(app: AppHandle) -> Result<Snapshot, TimerError> {
    act(&app, Timer::resume)
}

#[tauri::command]
fn timer_skip_break(app: AppHandle) -> Result<Snapshot, TimerError> {
    act(&app, Timer::skip_break)
}

/// Ends a break or the wait for the next round. Focus is ended only
/// through `focus_end_finish`, behind the cooldown and code.
#[tauri::command]
fn timer_stop(app: AppHandle) -> Result<Snapshot, TimerError> {
    act(&app, |t, now| {
        if early_end::in_focus(t.state()) {
            Err(TimerError::InvalidTransition { action: "stop" })
        } else {
            t.stop(now)
        }
    })
}

/// "結束" during focus: starts (or reports) the cooldown. Shared by every
/// window and the browser's blocked page.
pub(crate) fn end_focus_begin(
    app: &AppHandle,
) -> Result<early_end::Status, early_end::EarlyEndError> {
    let state = app
        .state::<AppTimer>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .state();
    if !early_end::in_focus(state) {
        return Err(early_end::EarlyEndError::NotInFocus);
    }
    Ok(app.state::<early_end::EarlyEnd>().begin(now_ms()))
}

/// Ends the focus round once the cooldown is over and the code matches.
pub(crate) fn end_focus_finish(
    app: &AppHandle,
    code: &str,
) -> Result<Snapshot, early_end::EarlyEndError> {
    let early = app.state::<early_end::EarlyEnd>();
    early.check(code, now_ms())?;
    let ended = act(app, |t, now| {
        if early_end::in_focus(t.state()) {
            t.stop(now)
        } else {
            Err(TimerError::InvalidTransition { action: "stop" })
        }
    });
    early.clear();
    ended.map_err(|_| early_end::EarlyEndError::NotInFocus)
}

#[tauri::command]
fn focus_end_begin(app: AppHandle) -> Result<early_end::Status, early_end::EarlyEndError> {
    end_focus_begin(&app)
}

#[tauri::command]
fn focus_end_status(early: State<early_end::EarlyEnd>) -> Option<early_end::Status> {
    early.status(now_ms())
}

/// Cancelling drops the request; the next try waits the full cooldown.
#[tauri::command]
fn focus_end_cancel(early: State<early_end::EarlyEnd>) {
    early.clear();
}

#[tauri::command]
fn focus_end_finish(app: AppHandle, code: String) -> Result<Snapshot, early_end::EarlyEndError> {
    end_focus_finish(&app, &code)
}

const MINUTE_MS: Millis = 60_000;

/// "離開": bathroom, shower, meal or a custom length (minutes).
#[tauri::command]
fn away_start(
    app: AppHandle,
    reason: timer::AwayReason,
    minutes: u32,
) -> Result<Snapshot, TimerError> {
    act(&app, |t, now| {
        t.leave(now, reason, Millis::from(minutes) * MINUTE_MS)
    })
}

/// The timer's state as of its last tick (at most 0.2 s old). Does not tick:
/// events from a tick must go through `publish`.
pub(crate) fn timer_state(app: &AppHandle) -> timer::State {
    let t = app.state::<AppTimer>();
    let t = t.0.lock().unwrap_or_else(|e| e.into_inner());
    t.state()
}

/// No input since `idle_since` during focus (idle detection).
pub(crate) fn pause_idle(app: &AppHandle, idle_since: Millis) -> Result<Snapshot, TimerError> {
    act(app, |t, now| t.pause_idle(now, idle_since))
}

/// "我剛剛其實在": undo the idle pause; idle time counts from now again.
#[tauri::command]
fn idle_still_here(app: AppHandle) -> Result<Snapshot, TimerError> {
    let snap = act(&app, Timer::still_here)?;
    app.state::<idle::Watch>().dismiss(now_ms());
    Ok(snap)
}

/// The deadline of the time away, while away.
pub(crate) fn away_until(app: &AppHandle) -> Option<Millis> {
    let t = app.state::<AppTimer>();
    let t = t.0.lock().unwrap_or_else(|e| e.into_inner());
    t.snapshot(now_ms()).away.map(|a| a.until_ms)
}

/// "再 5 分鐘" (at most twice). Also from the phone.
pub(crate) fn extend_away(app: &AppHandle) -> Result<Snapshot, TimerError> {
    act(app, Timer::extend_away)
}

#[tauri::command]
fn away_extend(app: AppHandle) -> Result<Snapshot, TimerError> {
    extend_away(&app)
}

/// "我回來了". Also from the tray menu.
pub(crate) fn come_back(app: &AppHandle) -> Result<Snapshot, TimerError> {
    act(app, Timer::come_back)
}

#[tauri::command]
fn away_return(app: AppHandle) -> Result<Snapshot, TimerError> {
    come_back(&app)
}

/// The keep-awake setting, sent by the UI on start and on change.
#[tauri::command]
fn set_keep_awake(app: AppHandle, enabled: bool) {
    let away = app
        .state::<AppTimer>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .snapshot(now_ms())
        .away
        .is_some();
    app.state::<keep_awake::KeepAwake>()
        .set_enabled(enabled, away);
}

/// Set when the database could not be opened; the app then runs on an
/// in-memory database and the UI warns that changes will not be saved.
struct StorageStatus(Option<String>);

/// Focus sessions completed today (local date).
#[tauri::command]
fn focus_completed_today(db: State<Db>) -> u32 {
    sessions::focus_completed_on(&db, &sessions::local_date(now_ms())).unwrap_or(0)
}

#[tauri::command]
fn storage_status(status: State<StorageStatus>) -> Option<String> {
    status.0.clone()
}

fn open_db(app: &tauri::App) -> (Db, Option<String>) {
    let opened = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| Db::open(&dir.join("study-assistant.db")).map_err(|e| e.to_string()));
    match opened {
        Ok(db) => (db, None),
        Err(e) => (
            Db::open_in_memory().expect("in-memory database opens"),
            Some(e),
        ),
    }
}

/// Ticks the timer every 200 ms so phase changes land within 0.2 s, but only
/// pushes a snapshot to the UI when something visible changed (state or the
/// displayed second), keeping the countdown exact without flooding IPC.
fn spawn_tick_loop(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last_shown: Option<(Snapshot, Millis)> = None;
        loop {
            std::thread::sleep(Duration::from_millis(200));
            let timer = app.state::<AppTimer>();
            let now = now_ms();
            let (events, snap, failed) = {
                let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
                let events = t.tick(now);
                let failed = log_sessions(&app, &events);
                (events, t.snapshot(now), failed)
            };
            if let Some(e) = failed {
                report_log_failure(&app, &events, &e);
            }
            let second = snap.remaining_ms.map_or(-1, |ms| (ms + 999) / 1000);
            let shown = (
                Snapshot {
                    remaining_ms: None,
                    ..snap.clone()
                },
                second,
            );
            if !events.is_empty() || last_shown.as_ref() != Some(&shown) {
                publish(&app, &events, &snap);
                last_shown = Some(shown);
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        hotkeys::on_press(app, shortcut);
                    }
                })
                .build(),
        )
        .manage(attention::AlertPrefs::default())
        .manage(intercept::LastIntercept::default())
        .manage(intercept::UnlockWaits::default())
        .manage(intercept::Covering::default())
        .manage(early_end::EarlyEnd::default())
        .manage(plan_proposals::PendingProposal::default())
        .manage(keep_awake::KeepAwake::default())
        .manage(phone::LastFailure::default())
        .manage(idle::Watch::default())
        .manage(hotkeys::Failed::default())
        .manage(observe::Observers::default())
        .setup(|app| {
            let (db, error) = open_db(app);
            let _ = profiles::seed_builtins(&db);
            holiday_eligibility::sync_now(&db);
            let config = profile_commands::active(&db)
                .map(|p| p.data.timer)
                .unwrap_or_else(|_| TimerConfig::default());
            let timer = Timer::new(config)
                .or_else(|_| Timer::new(TimerConfig::default()))
                .expect("default timer config is valid");
            app.manage(AppTimer(Mutex::new(timer)));
            app.manage(hotkeys::Bindings::load(&db));
            app.manage(focus_task::FocusTask::load(&db));
            app.manage(db);
            app.manage(StorageStatus(error));
            tray::setup(app)?;
            spawn_tick_loop(app.handle().clone());
            monitor::spawn(app.handle().clone());
            idle::spawn(app.handle().clone());
            hotkeys::apply(app.handle(), hotkeys::enabled(&app.state::<Db>()));
            consent::sync_browser_link(app.handle(), &app.state::<Db>());
            native::spawn_server(app.handle().clone());
            observe::spawn_server(app.handle().clone());
            sprite::launch_at_start(app.handle());
            Ok(())
        })
        // Closing the window hides it to the tray; the timer keeps running.
        // Quit from the tray menu.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            timer_snapshot,
            timer_start,
            timer_pause,
            timer_resume,
            timer_skip_break,
            timer_stop,
            focus_end_begin,
            focus_end_status,
            focus_end_cancel,
            focus_end_finish,
            away_start,
            away_extend,
            away_return,
            set_keep_awake,
            storage_status,
            focus_completed_today,
            stats::stats_week,
            profile_commands::profiles_list,
            profile_commands::profile_select,
            profile_commands::profile_save,
            profile_commands::profile_delete,
            profile_commands::profile_ai_warning,
            service_store::services_list,
            service_store::service_save,
            service_store::service_delete,
            service_store::service_restore,
            service_store::service_cancel_pending,
            blocking_window::open_blocking_window,
            settings_window::open_settings_window,
            blocking_window::service_preview,
            programs::pick_program,
            calendar_store::calendar_list,
            calendar_store::calendar_import,
            calendar_store::calendar_delete,
            calendar_store::calendar_rename,
            calendar_window::open_calendar_window,
            calendar_store::calendar_week,
            calendar_store::calendar_own_add,
            calendar_store::calendar_own_update,
            calendar_store::calendar_own_delete,
            calendar_rules::calendar_rules_get,
            calendar_rules::calendar_rules_set,
            calendar_rules::calendar_rules_preview,
            plan_tasks::tasks_list,
            plan_tasks::task_add,
            plan_tasks::task_update,
            plan_tasks::task_set_done,
            plan_tasks::task_delete,
            plan_settings::plan_settings_get,
            plan_settings::plan_settings_set,
            plan_settings::plan_exception_set,
            plan_settings::plan_exception_delete,
            focus_task::focus_task_get,
            focus_task::focus_task_set,
            focus_task::focus_last_session,
            focus_task::focus_session_reassign,
            plan_progress::progress_list,
            plan_progress::progress_adjust,
            plan_progress::progress_history,
            plan_proposals::plan_propose,
            plan_proposals::plan_accept,
            plan_proposals::plan_reject,
            plan_proposals::plan_blocks_week,
            plan_proposals::plan_block_delete,
            programs::store_apps_list,
            consent::consent_get,
            consent::consent_set,
            phone::phone_status,
            phone::phone_set_token,
            phone::phone_clear_token,
            phone::phone_set_user,
            phone::phone_test,
            idle::idle_threshold_get,
            idle::idle_threshold_set,
            idle_still_here,
            hotkeys::hotkeys_status,
            hotkeys::hotkeys_set_enabled,
            hotkeys::hotkey_press,
            hotkeys::hotkeys_capture,
            hotkeys::hotkey_set,
            hotkeys::hotkeys_reset,
            blocking_prefs::blocking_prefs_get,
            blocking_prefs::blocking_prefs_save,
            blocking_prefs::blocking_prefs_cancel,
            intercept::intercept_current,
            intercept::intercept_hide,
            intercept::unlock_begin,
            intercept::unlock_finish,
            attention::set_alert_prefs,
            sprite::sprite_status,
            sprite::sprite_set,
            sprite::sprite_pick,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
