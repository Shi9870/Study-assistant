//! While the user is away (SPEC F17), keep the computer from going to sleep
//! on its own, so the timer and the "time up" notice still happen. It does
//! not stop the user from putting it to sleep, and does not keep the screen
//! on. A user setting, default on.
//!
//! Windows ties this request to the thread that makes it, so one dedicated
//! thread holds it; it is always released when the away state ends.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};

pub struct KeepAwake {
    /// The user's setting.
    enabled: AtomicBool,
    /// What the holder thread was last told.
    held: AtomicBool,
    tx: Mutex<Sender<bool>>,
}

impl Default for KeepAwake {
    fn default() -> Self {
        let (tx, rx) = channel::<bool>();
        std::thread::spawn(move || {
            for hold in rx {
                system::request(hold);
            }
            system::request(false);
        });
        Self {
            enabled: AtomicBool::new(true),
            held: AtomicBool::new(false),
            tx: Mutex::new(tx),
        }
    }
}

impl KeepAwake {
    /// Whether to hold, given the setting and whether the user is away.
    pub fn wanted(enabled: bool, away: bool) -> bool {
        enabled && away
    }

    /// Called with every timer snapshot; tells the holder only on change.
    pub fn update(&self, away: bool) {
        let want = Self::wanted(self.enabled.load(Ordering::Relaxed), away);
        if self.held.swap(want, Ordering::Relaxed) != want {
            let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(want);
        }
    }

    pub fn set_enabled(&self, enabled: bool, away: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
        self.update(away);
    }
}

#[cfg(windows)]
mod system {
    use windows::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };

    pub fn request(hold: bool) {
        let flags = if hold {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        // SAFETY: plain Win32 call with valid flags.
        unsafe {
            SetThreadExecutionState(flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_only_while_away_and_enabled() {
        assert!(KeepAwake::wanted(true, true));
        assert!(!KeepAwake::wanted(true, false));
        assert!(!KeepAwake::wanted(false, true));
    }

    #[test]
    fn the_holder_is_told_only_on_change() {
        let k = KeepAwake::default();
        k.update(true);
        assert!(k.held.load(Ordering::Relaxed));
        k.set_enabled(false, true);
        assert!(!k.held.load(Ordering::Relaxed));
        k.set_enabled(true, false);
        assert!(!k.held.load(Ordering::Relaxed));
        k.update(true);
        assert!(k.held.load(Ordering::Relaxed));
        k.update(false);
        assert!(!k.held.load(Ordering::Relaxed));
    }
}
