//! The read-only state channel for plugins such as a desktop sprite.
//!
//! A plugin connects to its own pipe (`\\.\pipe\study-assistant-<user>-observe`),
//! not the browser extension's: that one can start focus, unlock and end a
//! round, and a plugin needs none of it. Only the current Windows user can
//! open this pipe, and only from this computer.
//!
//! The plugin sends one `hello`; after that the channel goes one way: the
//! app sends the timer's state whenever it changes, and reads nothing more.
//! There is no request that does anything. What is sent is the least a
//! plugin needs to show the right animation: the state, the time left and
//! why the user is away. No task, calendar, blocking or setting is sent.
//!
//! Without the user's consent (`Capability::PluginObserve`) the answer is
//! `disabled` and the pipe closes; withdrawing consent closes every link.
//!
//! The timer never waits for a plugin: each link has a one-message mailbox
//! that always holds the latest state, and its own thread writes it out.

use std::io::{self, Read};
use std::sync::{Arc, Condvar, Mutex};

use serde::{Deserialize, Serialize};

use crate::timer::{AwayReason, Millis, Phase, Snapshot};

pub const PROTOCOL: u32 = 1;
/// The hello is a few bytes; anything bigger is refused.
const MAX_REQUEST: usize = 4 * 1024;
/// Plugins linked at once; more get `busy`.
pub const MAX_LINKS: usize = 4;

// ---- what is sent -------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ObservedState {
    Idle,
    Focus,
    ShortBreak,
    LongBreak,
    /// A focus round on hold.
    Paused,
    /// A break has ended; the next focus waits for the user.
    AwaitingStart,
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservedAway {
    pub reason: AwayReason,
    pub time_up: bool,
}

/// The timer as a plugin sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Observed {
    pub state: ObservedState,
    pub remaining_ms: Option<Millis>,
    pub total_ms: Millis,
    pub away: Option<ObservedAway>,
    /// Paused because there was no input for a while.
    pub idle_paused: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Message {
    Hello {
        protocol: u32,
    },
    State(Observed),
    /// No consent, or it was withdrawn: the link closes.
    Disabled {},
    /// The plugin speaks another protocol version.
    Unsupported {
        protocol: u32,
    },
    /// Too many plugins are linked.
    Busy {},
    /// Not a hello.
    Error {},
    /// The user turned the desktop plugin off: a plugin this app started
    /// quits, any other stops following. The link closes; linking again later
    /// is allowed.
    Quit {},
}

impl Message {
    pub fn bytes(&self) -> Arc<[u8]> {
        serde_json::to_vec(self)
            .expect("plain messages serialize")
            .into()
    }
}

/// The plugin's view of a snapshot: only what it needs.
pub fn observe(s: &Snapshot) -> Observed {
    let state = match (s.state, s.phase) {
        ("running", Some(Phase::Focus)) => ObservedState::Focus,
        ("running", Some(Phase::ShortBreak)) => ObservedState::ShortBreak,
        ("running", Some(Phase::LongBreak)) => ObservedState::LongBreak,
        ("paused", _) => ObservedState::Paused,
        ("awaitingStart", _) => ObservedState::AwaitingStart,
        ("away", _) => ObservedState::Away,
        _ => ObservedState::Idle,
    };
    Observed {
        state,
        remaining_ms: s.remaining_ms,
        total_ms: s.total_ms,
        away: s.away.as_ref().map(|a| ObservedAway {
            reason: a.reason,
            time_up: a.time_up,
        }),
        idle_paused: s.idle_paused,
    }
}

// ---- the hello ----------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    Hello { protocol: u32 },
}

/// The answer to the first message, and whether the link goes on.
pub fn answer_hello(raw: &[u8], enabled: bool) -> (Message, bool) {
    if !enabled {
        return (Message::Disabled {}, false);
    }
    match serde_json::from_slice::<Request>(raw) {
        Ok(Request::Hello { protocol }) if protocol == PROTOCOL => {
            (Message::Hello { protocol: PROTOCOL }, true)
        }
        Ok(Request::Hello { .. }) => (Message::Unsupported { protocol: PROTOCOL }, false),
        Err(_) => (Message::Error {}, false),
    }
}

/// Reads the hello: one frame (4-byte little-endian length, then JSON) of
/// at most `MAX_REQUEST` bytes.
pub fn read_hello(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_REQUEST {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "hello too large",
        ));
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

// ---- links --------------------------------------------------------------------

#[derive(Default)]
struct Slot {
    latest: Option<Arc<[u8]>>,
    closed: bool,
}

/// One link's mailbox: a newer message replaces one not yet written.
#[derive(Default)]
pub struct Mailbox {
    slot: Mutex<Slot>,
    ready: Condvar,
}

impl Mailbox {
    fn lock(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn put(&self, msg: Arc<[u8]>) {
        let mut s = self.lock();
        if !s.closed {
            s.latest = Some(msg);
            self.ready.notify_one();
        }
    }

    /// Puts a last message, then closes.
    fn finish(&self, last: Arc<[u8]>) {
        let mut s = self.lock();
        if !s.closed {
            s.latest = Some(last);
            s.closed = true;
            self.ready.notify_one();
        }
    }

    /// The link ended on the plugin's side.
    pub fn close(&self) {
        let mut s = self.lock();
        s.closed = true;
        s.latest = None;
        self.ready.notify_one();
    }

    fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// A message is waiting to be written.
    #[cfg(test)]
    fn waiting(&self) -> bool {
        self.lock().latest.is_some()
    }

    /// Waits for the next message; `None` once closed and empty.
    pub fn next(&self) -> Option<Arc<[u8]>> {
        let mut s = self.lock();
        loop {
            if let Some(m) = s.latest.take() {
                return Some(m);
            }
            if s.closed {
                return None;
            }
            s = self.ready.wait(s).unwrap_or_else(|e| e.into_inner());
        }
    }
}

#[derive(Default)]
struct Links {
    boxes: Vec<Arc<Mailbox>>,
    /// The last state published, so a new link starts from it.
    last: Option<Observed>,
}

/// Every plugin linked now. Managed by the app; the timer publishes to it.
#[derive(Default)]
pub struct Observers(Mutex<Links>);

impl Observers {
    fn lock(&self) -> std::sync::MutexGuard<'_, Links> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new link, starting from the latest state (`current` if nothing was
    /// published yet). `None` when `MAX_LINKS` are linked.
    pub fn link(&self, current: Observed) -> Option<Arc<Mailbox>> {
        let mut l = self.lock();
        l.boxes.retain(|b| !b.is_closed());
        if l.boxes.len() >= MAX_LINKS {
            return None;
        }
        let mailbox = Arc::new(Mailbox::default());
        mailbox.put(Message::State(l.last.unwrap_or(current)).bytes());
        l.boxes.push(mailbox.clone());
        Some(mailbox)
    }

    /// Hands the timer's state to every link. Only copies into mailboxes,
    /// never writes to a pipe. `enabled` is asked only when someone is
    /// linked; without consent every link gets `disabled` and closes.
    pub fn publish(&self, snap: &Snapshot, enabled: impl FnOnce() -> bool) {
        let observed = observe(snap);
        let mut l = self.lock();
        let changed = l.last != Some(observed);
        l.last = Some(observed);
        l.boxes.retain(|b| !b.is_closed());
        if !changed || l.boxes.is_empty() {
            return;
        }
        if !enabled() {
            Self::finish_all(&mut l);
            return;
        }
        let msg = Message::State(observed).bytes();
        for b in &l.boxes {
            b.put(msg.clone());
        }
    }

    /// Consent was withdrawn: every link gets `disabled` and closes.
    pub fn close_all(&self) {
        Self::finish_all(&mut self.lock());
    }

    /// The user turned the desktop plugin off: every link gets `quit` and
    /// closes. A state not yet written is dropped for it.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "the 桌面小精靈 switch calls it in a later commit")
    )]
    pub fn quit_all(&self) {
        Self::finish_with(&mut self.lock(), Message::Quit {});
    }

    fn finish_all(l: &mut Links) {
        Self::finish_with(l, Message::Disabled {});
    }

    fn finish_with(l: &mut Links, last: Message) {
        let last = last.bytes();
        for b in l.boxes.drain(..) {
            b.finish(last.clone());
        }
    }

    #[cfg(test)]
    pub fn linked(&self) -> usize {
        let mut l = self.lock();
        l.boxes.retain(|b| !b.is_closed());
        l.boxes.len()
    }
}

// ---- the pipe -----------------------------------------------------------------

/// The pipe for this Windows user.
pub fn pipe_name() -> String {
    format!("{}-observe", crate::native::pipe_name())
}

#[cfg(windows)]
mod server {
    use std::fs::File;
    use std::os::windows::io::FromRawHandle;
    use std::sync::Arc;

    use tauri::{AppHandle, Manager};
    use windows::Win32::Foundation::{
        ERROR_PIPE_CONNECTED, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::core::{HSTRING, w};

    use super::{Mailbox, Message, Observed, Observers, answer_hello, observe, read_hello};
    use crate::consent::{self, Capability};
    use crate::native::write_frame;
    use crate::storage::Db;
    use crate::{AppTimer, now_ms};

    /// One pipe instance, connected to a client. Only the pipe's owner (the
    /// user running the app) may open it: the protected access list allows
    /// "owner rights" and nobody else. `None` if the pipe could not be made
    /// (for example another program already holds the name).
    pub fn accept(name: &str, first: bool) -> Option<File> {
        let mode = if first {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX
        };
        // SAFETY: plain Win32 calls. The security descriptor lives until
        // LocalFree after CreateNamedPipeW; the pipe handle is checked
        // before use and then owned by the returned File.
        unsafe {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;OW)"),
                SDDL_REVISION_1,
                &mut sd,
                None,
            )
            .ok()?;
            let attrs = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0,
                bInheritHandle: false.into(),
            };
            let h = CreateNamedPipeW(
                &HSTRING::from(name),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                16 * 1024,
                4 * 1024,
                0,
                Some(&attrs),
            );
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            if h == INVALID_HANDLE_VALUE || h.is_invalid() {
                return None;
            }
            let file = File::from_raw_handle(h.0 as _);
            match ConnectNamedPipe(h, None) {
                Ok(()) => Some(file),
                Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Some(file),
                Err(_) => None,
            }
        }
    }

    /// One link: the hello, then the state each time it changes.
    pub fn serve(
        mut conn: File,
        enabled: impl Fn() -> bool,
        observers: &Observers,
        current: impl FnOnce() -> Observed,
    ) {
        let Ok(raw) = read_hello(&mut conn) else {
            return;
        };
        let (answer, go_on) = answer_hello(&raw, enabled());
        let mailbox: Option<Arc<Mailbox>> = if go_on {
            observers.link(current())
        } else {
            None
        };
        let answer = match (go_on, &mailbox) {
            (true, None) => Message::Busy {},
            _ => answer,
        };
        if write_frame(&mut conn, &answer.bytes()).is_err() {
            if let Some(m) = &mailbox {
                m.close();
            }
            return;
        }
        let Some(mailbox) = mailbox else {
            hang_up(conn);
            return;
        };
        while let Some(msg) = mailbox.next() {
            if write_frame(&mut conn, &msg).is_err() {
                mailbox.close();
                return;
            }
        }
        hang_up(conn);
    }

    /// Closing a pipe drops what the plugin has not read yet: wait until it
    /// has the last message (or is gone), then close.
    fn hang_up(conn: File) {
        let _ = conn.sync_all();
    }

    /// Listens for plugins, one thread per link.
    pub fn spawn(app: AppHandle) {
        std::thread::spawn(move || {
            let name = super::pipe_name();
            let mut first = true;
            let mut failures = 0;
            loop {
                match accept(&name, first) {
                    Some(conn) => {
                        first = false;
                        failures = 0;
                        let app = app.clone();
                        std::thread::spawn(move || {
                            let enabled = || {
                                consent::granted(&app.state::<Db>(), Capability::PluginObserve)
                                    .unwrap_or(false)
                            };
                            let current = || {
                                let t = app.state::<AppTimer>();
                                let t = t.0.lock().unwrap_or_else(|e| e.into_inner());
                                observe(&t.snapshot(now_ms()))
                            };
                            serve(conn, enabled, &app.state::<Observers>(), current);
                        });
                    }
                    None if first => return, // another program holds the name
                    None => {
                        failures += 1;
                        if failures > 20 {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    }
                }
            }
        });
    }
}

#[cfg(windows)]
pub use server::spawn as spawn_server;

/// Hands a snapshot to the linked plugins; consent is read only when one is
/// linked.
pub fn publish(app: &tauri::AppHandle, snap: &Snapshot) {
    use tauri::Manager;
    app.state::<Observers>().publish(snap, || {
        crate::consent::granted(
            &app.state::<crate::storage::Db>(),
            crate::consent::Capability::PluginObserve,
        )
        .unwrap_or(false)
    });
}

#[cfg(test)]
#[path = "observe_tests.rs"]
mod tests;
