pub mod timer;

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager, State};
use timer::{Event, Millis, Snapshot, Timer, TimerConfig, TimerError};

/// The single timer instance; every feature reads state from here (see SPEC state machine).
struct AppTimer(Mutex<Timer>);

fn now_ms() -> Millis {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as Millis)
        .unwrap_or(0)
}

/// Pushes the latest snapshot (and any events) to the UI.
fn publish(app: &AppHandle, events: &[Event], snap: &Snapshot) {
    if !events.is_empty() {
        let _ = app.emit("timer:events", events);
    }
    let _ = app.emit("timer:snapshot", snap);
}

/// Runs one timer action under the lock, then publishes the result.
fn act(
    app: &AppHandle,
    timer: &State<AppTimer>,
    f: impl FnOnce(&mut Timer, Millis) -> Result<Vec<Event>, TimerError>,
) -> Result<Snapshot, TimerError> {
    let now = now_ms();
    let (events, snap) = {
        let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
        let events = f(&mut t, now)?;
        (events, t.snapshot(now))
    };
    publish(app, &events, &snap);
    Ok(snap)
}

#[tauri::command]
fn timer_snapshot(timer: State<AppTimer>) -> Snapshot {
    let t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    t.snapshot(now_ms())
}

#[tauri::command]
fn timer_start(app: AppHandle, timer: State<AppTimer>) -> Result<Snapshot, TimerError> {
    act(&app, &timer, Timer::start)
}

#[tauri::command]
fn timer_pause(app: AppHandle, timer: State<AppTimer>) -> Result<Snapshot, TimerError> {
    act(&app, &timer, Timer::pause)
}

#[tauri::command]
fn timer_resume(app: AppHandle, timer: State<AppTimer>) -> Result<Snapshot, TimerError> {
    act(&app, &timer, Timer::resume)
}

#[tauri::command]
fn timer_skip_break(app: AppHandle, timer: State<AppTimer>) -> Result<Snapshot, TimerError> {
    act(&app, &timer, Timer::skip_break)
}

#[tauri::command]
fn timer_stop(app: AppHandle, timer: State<AppTimer>) -> Result<Snapshot, TimerError> {
    act(&app, &timer, Timer::stop)
}

#[tauri::command]
fn timer_get_config(timer: State<AppTimer>) -> TimerConfig {
    let t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    t.config().clone()
}

/// Not persisted yet (storage comes with F2 profiles).
#[tauri::command]
fn timer_set_config(timer: State<AppTimer>, config: TimerConfig) -> Result<(), TimerError> {
    let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    t.set_config(config)
}

/// Ticks the timer once a second on a background thread.
fn spawn_tick_loop(app: AppHandle) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let timer = app.state::<AppTimer>();
            let now = now_ms();
            let (events, snap) = {
                let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
                (t.tick(now), t.snapshot(now))
            };
            publish(&app, &events, &snap);
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let timer = Timer::new(TimerConfig::default()).expect("default timer config is valid");
    tauri::Builder::default()
        .manage(AppTimer(Mutex::new(timer)))
        .setup(|app| {
            spawn_tick_loop(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            timer_snapshot,
            timer_start,
            timer_pause,
            timer_resume,
            timer_skip_break,
            timer_stop,
            timer_get_config,
            timer_set_config,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
