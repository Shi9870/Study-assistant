//! The link to the browser extension (SPEC F4, "Native Messaging").
//!
//! Chrome starts this same exe with the extension's origin as its first
//! argument (`chrome-extension://<id>/`); it then runs as a relay
//! (`run_host`): no window, it only passes messages between Chrome
//! (stdin/stdout) and the running app (a named pipe). Chrome itself
//! checks that only our extension id may start the relay.
//!
//! The app answers on the pipe (`spawn_server`). Messages use Chrome's
//! framing on both sides: a 4-byte little-endian length, then UTF-8 JSON.
//! What may be asked, and the answers, are in `link.rs`.

use std::io::{self, Read, Write};

/// The host name registered with Chrome; also in the extension.
pub const HOST_NAME: &str = "dev.shi9870.studyassistant";
/// The extension's id, fixed by the `key` in its manifest.
pub const EXTENSION_ID: &str = "jcijflkamabmflejppadihfbikhmecie";
/// Chrome's limit for messages to the extension.
const MAX_FRAME: usize = 1024 * 1024;

/// Reads one frame; `None` at a clean end of stream.
pub fn read_frame(r: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    Ok(Some(buf))
}

pub fn write_frame(w: &mut impl Write, data: &[u8]) -> io::Result<()> {
    if data.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    w.write_all(&(data.len() as u32).to_le_bytes())?;
    w.write_all(data)?;
    w.flush()
}

/// The pipe for this Windows user.
pub(crate) fn pipe_name() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    format!(r"\\.\pipe\study-assistant-{user}")
}

/// True if this process was started by Chrome as the relay.
pub fn started_by_browser() -> bool {
    std::env::args()
        .nth(1)
        .is_some_and(|a| a.starts_with("chrome-extension://"))
}

/// The relay: passes each message from Chrome to the app and the answer
/// back, one at a time. Returns the exit code.
pub fn run_host() -> i32 {
    let mut pipe = None;
    // Few, short tries: the extension retries anyway, and while this runs the
    // exe file is in use (a rebuild in development would fail).
    for _ in 0..3 {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe_name())
        {
            Ok(f) => {
                pipe = Some(f);
                break;
            }
            // The app is not running (or is busy): try again shortly.
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
    let Some(mut pipe) = pipe else {
        return 1;
    };
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    loop {
        let Ok(Some(msg)) = read_frame(&mut stdin) else {
            return 0;
        };
        let answer = write_frame(&mut pipe, &msg).and_then(|()| read_frame(&mut pipe));
        match answer {
            Ok(Some(a)) => {
                if write_frame(&mut stdout, &a).is_err() {
                    return 0;
                }
            }
            _ => return 1,
        }
    }
}

#[cfg(windows)]
mod server {
    use std::fs::File;
    use std::os::windows::io::FromRawHandle;

    use tauri::{AppHandle, Manager};
    use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows::core::HSTRING;

    use super::{pipe_name, read_frame, write_frame};
    use crate::consent::{self, Capability};
    use crate::early_end::{EarlyEnd, EarlyEndError, Status};
    use crate::intercept::{self, UnlockFailure, UnlockTicket};
    use crate::link::{Backend, Session, SiteView};
    use crate::monitor::RuleInputs;
    use crate::open_hours::{Verdict, verdict};
    use crate::site_rules::SiteRule;
    use crate::storage::Db;
    use crate::timer::Millis;
    use crate::{AppTimer, now_ms, service_store, site_rules};

    /// One pipe instance, connected to a client. `None` if the pipe could
    /// not be made (for example another copy of the app already serves it).
    fn accept(first: bool) -> Option<File> {
        let mode = if first {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX
        };
        // SAFETY: plain Win32 call; the handle is checked before use and
        // then owned by the returned File.
        unsafe {
            let h = CreateNamedPipeW(
                &HSTRING::from(pipe_name()),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                0,
                None,
            );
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

    /// The running app, as the extension's link sees it.
    struct AppBackend<'a> {
        app: &'a AppHandle,
    }

    impl AppBackend<'_> {
        fn db(&self) -> tauri::State<'_, Db> {
            self.app.state::<Db>()
        }
    }

    impl Backend for AppBackend<'_> {
        fn rules(&mut self) -> Vec<SiteRule> {
            let db = self.db();
            let inputs = RuleInputs::read(self.app, &db, now_ms());
            let services = service_store::list(&db).unwrap_or_default();
            site_rules::compute(&services, &inputs.other_domains, &inputs.context())
        }

        fn info(&mut self, service_id: Option<i64>) -> Option<SiteView> {
            let db = self.db();
            let now = now_ms();
            let service = match service_id {
                Some(id) => Some(service_store::get(&db, id).ok()?),
                None => None,
            };
            let inputs = RuleInputs::read(self.app, &db, now);
            let ctx = inputs.context();
            // Other domains are blocked during focus only.
            let v = service.as_ref().map_or(
                Verdict {
                    focus: ctx.focus_active,
                    hours: false,
                },
                |s| verdict(s, &ctx),
            );
            let timer = self
                .app
                .state::<AppTimer>()
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .state();
            Some(SiteView {
                service_name: service.as_ref().map(|s| s.name.clone()),
                focus: v.focus,
                hours: v.hours,
                status: intercept::status(&db, timer, service.as_ref(), now),
            })
        }

        fn start_focus(&mut self) -> bool {
            crate::start_focus(self.app).is_ok()
        }

        fn unlock_begin(&mut self, service_id: i64) -> UnlockTicket {
            let waits = self.app.state::<intercept::UnlockWaits>();
            intercept::begin(&self.db(), &waits, service_id, now_ms())
        }

        fn unlock_finish(
            &mut self,
            service_id: i64,
            reason: &str,
        ) -> Result<Millis, UnlockFailure> {
            let waits = self.app.state::<intercept::UnlockWaits>();
            intercept::finish(&self.db(), &waits, service_id, reason, now_ms())
        }

        fn focus_end_begin(&mut self) -> Result<Status, EarlyEndError> {
            crate::end_focus_begin(self.app)
        }

        fn focus_end_status(&mut self) -> Option<Status> {
            self.app.state::<EarlyEnd>().status(now_ms())
        }

        fn focus_end_finish(&mut self, code: &str) -> Result<(), EarlyEndError> {
            crate::end_focus_finish(self.app, code).map(|_| ())
        }

        fn focus_end_cancel(&mut self) {
            self.app.state::<EarlyEnd>().clear();
        }
    }

    fn serve(app: AppHandle, mut conn: File) {
        let mut session = Session::default();
        while let Ok(Some(msg)) = read_frame(&mut conn) {
            let enabled =
                consent::granted(&app.state::<Db>(), Capability::BrowserExtension).unwrap_or(false);
            let answer = session.respond(&msg, enabled, &mut AppBackend { app: &app });
            let Ok(bytes) = serde_json::to_vec(&answer) else {
                return;
            };
            if write_frame(&mut conn, &bytes).is_err() {
                return;
            }
        }
    }

    /// Listens for relays, one thread per link.
    pub fn spawn(app: AppHandle) {
        std::thread::spawn(move || {
            let mut first = true;
            let mut failures = 0;
            loop {
                match accept(first) {
                    Some(conn) => {
                        first = false;
                        failures = 0;
                        let app = app.clone();
                        std::thread::spawn(move || serve(app, conn));
                    }
                    None if first => return, // another copy serves the pipe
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, br#"{"type":"rules"}"#).unwrap();
        write_frame(&mut buf, b"").unwrap();
        assert_eq!(&buf[..4], &16u32.to_le_bytes());
        let mut r = Cursor::new(buf);
        assert_eq!(read_frame(&mut r).unwrap().unwrap(), br#"{"type":"rules"}"#);
        assert_eq!(read_frame(&mut r).unwrap().unwrap(), b"");
        assert_eq!(read_frame(&mut r).unwrap(), None);
    }

    #[test]
    fn oversized_frames_are_refused() {
        let mut r = Cursor::new(((MAX_FRAME + 1) as u32).to_le_bytes().to_vec());
        assert!(read_frame(&mut r).is_err());
    }
}
