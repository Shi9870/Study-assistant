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

use crate::consent::{self, Capability};
use crate::open_hours::{self, Context, EarlyOpen, Holidays, Unlock, Verdict};
use crate::processes::{self, CloseResult, SignerCache};
use crate::services::{self, AppMatcher, Service};
use crate::storage::Db;
use crate::timer::Millis;
use crate::{
    AppTimer, block_log, early_end, intercept, now_ms, profile_commands, service_store, sessions,
};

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

/// Blocked programs Windows would not let us close (pid -> service id).
/// While any of them runs and is still blocked, the intercept window
/// covers the screen.
#[derive(Default)]
pub struct Holdouts(HashMap<u32, i64>);

impl Holdouts {
    pub fn add(&mut self, pid: u32, service_id: i64) {
        self.0.insert(pid, service_id);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Drops programs that exited or are no longer blocked (an unlock, the
    /// round ended, open hours began). True if any remain.
    pub fn refresh(&mut self, alive: &HashSet<u32>, mut blocked: impl FnMut(i64) -> bool) -> bool {
        let mut verdicts: HashMap<i64, bool> = HashMap::new();
        self.0.retain(|pid, id| {
            alive.contains(pid) && *verdicts.entry(*id).or_insert_with(|| blocked(*id))
        });
        !self.0.is_empty()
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

/// Everything the blocking rules need at one moment, shared by program
/// and site blocking so both always agree.
pub struct RuleInputs {
    now: Millis,
    focus_active: bool,
    ticked: Vec<i64>,
    pub other_domains: Vec<String>,
    unlocks: Vec<Unlock>,
    rounds_today: u32,
    early_open: EarlyOpen,
    holidays: Holidays,
}

impl RuleInputs {
    pub fn read(app: &AppHandle, db: &Db, now: Millis) -> Self {
        let profile = profile_commands::active(db).map(|p| p.data).ok();
        let state = app
            .state::<AppTimer>()
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .state();
        Self {
            now,
            focus_active: early_end::in_focus(state),
            ticked: profile
                .as_ref()
                .map(|p| p.blocked_services.clone())
                .unwrap_or_default(),
            other_domains: profile.map(|p| p.other_domains).unwrap_or_default(),
            unlocks: block_log::active_unlocks(db, now).unwrap_or_default(),
            rounds_today: sessions::focus_completed_on(db, &sessions::local_date(now)).unwrap_or(0),
            early_open: crate::blocking_prefs::current(db, block_log::to_local(now).date())
                .early_open,
            holidays: crate::calendar_store::holidays_near(db, block_log::to_local(now).date()),
        }
    }

    pub fn context(&self) -> Context<'_> {
        Context {
            now: block_log::to_local(self.now),
            focus_active: self.focus_active,
            ticked: &self.ticked,
            unlocks: &self.unlocks,
            rounds_today: self.rounds_today,
            early_open: self.early_open,
            holidays: &self.holidays,
        }
    }
}

/// Everything the rules need at `now`, read fresh for each launch.
fn check(app: &AppHandle, db: &Db, service: &Service, now: Millis) -> Verdict {
    open_hours::verdict(service, &RuleInputs::read(app, db, now).context())
}

/// Tells the UI, and shows the intercept window, which explains why and
/// offers the ways forward.
fn notify(app: &AppHandle, i: &Intercepted) {
    let _ = app.emit("blocking:intercepted", i);
    intercept::show(app, i);
}

/// What the monitor remembers between looks.
#[derive(Default)]
struct Seen {
    signers: SignerCache,
    gate: NoticeGate,
    holdouts: Holdouts,
}

fn handle_launch(
    app: &AppHandle,
    db: &Db,
    library: &[Service],
    proc: processes::Proc,
    seen: &mut Seen,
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
    let matched = processes::services_for(library, &proc, &mut |p| seen.signers.get(p));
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
        if let (false, Some(id)) = (closed, s.id) {
            seen.holdouts.add(proc.pid, id);
        }
        let _ = block_log::record_interception(db, now, s.id, &s.name, &v, closed);
        if seen.gate.allow(&s.name, now) {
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
        let mut seen = Seen::default();
        loop {
            std::thread::sleep(TICK);
            let db = app.state::<Db>();
            if !consent::granted(&db, Capability::ProcessMonitor).unwrap_or(false) {
                watcher.reset();
                seen.holdouts.clear();
                intercept::set_cover(&app, false);
                continue;
            }
            let Ok(names) = processes::list_names() else {
                continue;
            };
            let pids: Vec<u32> = names.iter().map(|(pid, _)| *pid).collect();
            if !seen.holdouts.is_empty() {
                let alive: HashSet<u32> = pids.iter().copied().collect();
                let now = now_ms();
                let covering = seen.holdouts.refresh(&alive, |id| {
                    service_store::get(&db, id)
                        .map(|s| check(&app, &db, &s, now).blocked())
                        .unwrap_or(false)
                });
                intercept::set_cover(&app, covering);
            }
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
                handle_launch(&app, &db, &library, proc, &mut seen, &windows_dir);
            }
            if !seen.holdouts.is_empty() {
                intercept::set_cover(&app, true);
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
    fn holdouts_last_while_running_and_blocked() {
        let mut h = Holdouts::default();
        h.add(10, 1);
        h.add(11, 1);
        h.add(20, 2);
        let mut asked = Vec::new();
        let alive: HashSet<u32> = [10, 11, 20].into();
        assert!(h.refresh(&alive, |id| {
            asked.push(id);
            true
        }));
        // One verdict per service, however many of its processes remain.
        asked.sort();
        assert_eq!(asked, [1, 2]);
        // Service 2 got unlocked; one process of service 1 exited.
        let alive: HashSet<u32> = [11, 20].into();
        assert!(h.refresh(&alive, |id| id == 1));
        // The last one exits.
        assert!(!h.refresh(&HashSet::new(), |_| true));
        assert!(h.is_empty());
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
