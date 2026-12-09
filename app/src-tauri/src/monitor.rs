//! The program monitor: twice a second, looks for programs that started
//! since the last look and stops the ones a rule blocks right now.
//!
//! - Runs only while the user's consent is in force; withdrawing it stops
//!   the checks on the next tick.
//! - Acts only at launch. Programs already running when monitoring starts
//!   (or when consent is given) are left alone.
//! - Never touches system programs or this app, even if a rule somehow
//!   listed them.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::consent::{self, Capability};
use crate::open_hours::{self, Context, Verdict};
use crate::processes::{self, CloseResult, SignerCache};
use crate::services::{self, AppMatcher, Service};
use crate::storage::Db;
use crate::timer::{Millis, Phase, State as TimerState};
use crate::{AppTimer, block_log, now_ms, profile_commands, service_store, sessions};

const TICK: Duration = Duration::from_millis(500);
/// One notice per service within this window, however many of its
/// processes start (a launcher often spawns several).
const NOTICE_GAP_MS: Millis = 5_000;

/// Finds process ids that were not there on the previous look. The first
/// look only records what is already running.
#[derive(Default)]
pub struct LaunchWatcher {
    seen: HashSet<u32>,
    primed: bool,
}

impl LaunchWatcher {
    pub fn new_pids(&mut self, current: &[u32]) -> Vec<u32> {
        let now: HashSet<u32> = current.iter().copied().collect();
        let fresh = if self.primed {
            current
                .iter()
                .copied()
                .filter(|p| !self.seen.contains(p))
                .collect()
        } else {
            Vec::new()
        };
        self.seen = now;
        self.primed = true;
        fresh
    }

    /// Forget everything: the next look counts as the first.
    pub fn reset(&mut self) {
        self.seen.clear();
        self.primed = false;
    }
}

#[derive(Default)]
pub struct NoticeGate(HashMap<String, Millis>);

impl NoticeGate {
    pub fn allow(&mut self, key: &str, now: Millis) -> bool {
        match self.0.get(key) {
            Some(&last) if now - last < NOTICE_GAP_MS => false,
            _ => {
                self.0.insert(key.to_string(), now);
                true
            }
        }
    }
}

/// Sent to the UI when a launch was stopped (or could not be).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Intercepted {
    pub at: Millis,
    pub service_id: Option<i64>,
    pub service_name: String,
    pub focus: bool,
    pub hours: bool,
    /// Windows refused to close it (it runs as administrator).
    pub access_denied: bool,
}

fn focus_active(app: &AppHandle) -> bool {
    let timer = app.state::<AppTimer>();
    let t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    matches!(
        t.state(),
        TimerState::Running {
            phase: Phase::Focus,
            ..
        } | TimerState::Paused { .. }
    )
}

/// Everything the rules need at `now`, read fresh for each launch.
fn check(app: &AppHandle, db: &Db, service: &Service, now: Millis) -> Verdict {
    let ticked = profile_commands::active(db)
        .map(|p| p.data.blocked_services)
        .unwrap_or_default();
    let unlocks = block_log::active_unlocks(db, now).unwrap_or_default();
    let rounds = sessions::focus_completed_on(db, &sessions::local_date(now)).unwrap_or(0);
    open_hours::verdict(
        service,
        &Context {
            now: block_log::to_local(now),
            focus_active: focus_active(app),
            ticked: &ticked,
            unlocks: &unlocks,
            rounds_today: rounds,
            early_open: crate::blocking_prefs::current(db, block_log::to_local(now).date())
                .early_open,
        },
    )
}

fn notify(app: &AppHandle, i: &Intercepted) {
    let _ = app.emit("blocking:intercepted", i);
    let why = if i.focus {
        "專注中，這個程式已封鎖。"
    } else {
        "現在不在開放時段。"
    };
    let (title, body) = if i.access_denied {
        (
            format!("無法關閉「{}」", i.service_name),
            format!("{why}它以系統管理員權限執行，本程式無法關閉它。"),
        )
    } else {
        (format!("已關閉「{}」", i.service_name), why.to_string())
    };
    let _ = app.notification().builder().title(title).body(body).show();
}

fn handle_launch(
    app: &AppHandle,
    db: &Db,
    library: &[Service],
    proc: processes::Proc,
    signers: &mut SignerCache,
    gate: &mut NoticeGate,
    windows_dir: &str,
) {
    // Belt and braces: system programs and this app are never closed.
    let located = AppMatcher::Win32 {
        exe: proc.exe.clone(),
        path: proc.path.clone(),
        publisher: None,
    };
    if proc.pid == std::process::id() || services::is_protected(&located, windows_dir) {
        return;
    }
    let matched = processes::services_for(library, &proc, &mut |p| signers.get(p));
    let now = now_ms();
    for s in matched {
        let v = check(app, db, s, now);
        if !v.blocked() {
            continue;
        }
        let result = processes::close(proc.pid);
        if result == CloseResult::Gone {
            return;
        }
        let closed = result == CloseResult::Closed;
        let _ = block_log::record_interception(db, now, s.id, &s.name, &v, closed);
        if gate.allow(&s.name, now) {
            notify(
                app,
                &Intercepted {
                    at: now,
                    service_id: s.id,
                    service_name: s.name.clone(),
                    focus: v.focus,
                    hours: v.hours,
                    access_denied: !closed,
                },
            );
        }
        return;
    }
}

/// Starts the monitor thread. It idles until consent is given.
pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let windows_dir = service_store::windows_dir();
        let mut watcher = LaunchWatcher::default();
        let mut signers = SignerCache::default();
        let mut gate = NoticeGate::default();
        loop {
            std::thread::sleep(TICK);
            let db = app.state::<Db>();
            if !consent::granted(&db, Capability::ProcessMonitor).unwrap_or(false) {
                watcher.reset();
                continue;
            }
            let Ok(names) = processes::list_names() else {
                continue;
            };
            let pids: Vec<u32> = names.iter().map(|(pid, _)| *pid).collect();
            let fresh: HashSet<u32> = watcher.new_pids(&pids).into_iter().collect();
            if fresh.is_empty() {
                continue;
            }
            let library = service_store::list(&db).unwrap_or_default();
            let exes: HashSet<String> = library
                .iter()
                .flat_map(|s| &s.apps)
                .filter_map(|a| match a {
                    AppMatcher::Win32 { exe, .. } => Some(exe.to_lowercase()),
                    AppMatcher::Store { .. } => None,
                })
                .collect();
            let any_store = library
                .iter()
                .flat_map(|s| &s.apps)
                .any(|a| matches!(a, AppMatcher::Store { .. }));
            for (pid, exe) in names.into_iter().filter(|(pid, _)| fresh.contains(pid)) {
                // Only look closer at programs some rule could match.
                if !any_store && !exes.contains(&exe.to_lowercase()) {
                    continue;
                }
                let proc = processes::details(pid, exe);
                handle_launch(
                    &app,
                    &db,
                    &library,
                    proc,
                    &mut signers,
                    &mut gate,
                    &windows_dir,
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_running_before_the_first_look_are_left_alone() {
        let mut w = LaunchWatcher::default();
        assert!(w.new_pids(&[1, 2, 3]).is_empty());
        assert_eq!(w.new_pids(&[1, 2, 3, 4]), [4]);
        assert!(w.new_pids(&[1, 2, 3, 4]).is_empty());
        // A reused id counts as new once it has disappeared in between.
        assert!(w.new_pids(&[1, 2, 3]).is_empty());
        assert_eq!(w.new_pids(&[1, 2, 3, 4]), [4]);
    }

    #[test]
    fn after_a_reset_the_next_look_is_a_fresh_baseline() {
        let mut w = LaunchWatcher::default();
        w.new_pids(&[1]);
        w.reset();
        assert!(w.new_pids(&[1, 2]).is_empty());
        assert_eq!(w.new_pids(&[1, 2, 5]), [5]);
    }

    #[test]
    fn one_notice_per_service_within_the_gap() {
        let mut g = NoticeGate::default();
        assert!(g.allow("原神", 0));
        assert!(!g.allow("原神", 4_999));
        assert!(g.allow("Steam", 1_000));
        assert!(g.allow("原神", 5_000));
    }
}
