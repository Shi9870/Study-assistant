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

/// The app's named pipes: every one is made here, so every one is open to
/// the user running the app and to nobody else.
#[cfg(windows)]
pub(crate) mod pipes {
    use std::fs::File;
    use std::os::windows::io::FromRawHandle;

    use windows::Win32::Foundation::{
        ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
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
    use windows::core::HSTRING;

    /// The access list: protected (nothing inherited), one entry, full
    /// access for "owner rights", the user who made the pipe. Without it
    /// Windows would also let every account on the computer read.
    pub const OWNER_ONLY: &str = "D:P(A;;GA;;;OW)";

    /// One instance of the pipe `name`, not yet connected. `first` makes it
    /// fail if the name is already taken, so no other program can serve it
    /// first. `None` if the pipe could not be made.
    pub fn create(name: &str, first: bool, out_size: u32, in_size: u32) -> Option<File> {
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
                &HSTRING::from(OWNER_ONLY),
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
                out_size,
                in_size,
                0,
                Some(&attrs),
            );
            let _ = LocalFree(Some(HLOCAL(sd.0)));
            if h == INVALID_HANDLE_VALUE || h.is_invalid() {
                return None;
            }
            Some(File::from_raw_handle(h.0 as _))
        }
    }

    /// Waits for a client on a pipe from `create`.
    pub fn wait_for_client(pipe: File) -> Option<File> {
        use std::os::windows::io::AsRawHandle;
        let h = HANDLE(pipe.as_raw_handle() as _);
        // SAFETY: `h` belongs to `pipe`, which outlives the call.
        match unsafe { ConnectNamedPipe(h, None) } {
            Ok(()) => Some(pipe),
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => Some(pipe),
            Err(_) => None,
        }
    }

    /// One instance of the pipe `name`, connected to a client.
    pub fn accept(name: &str, first: bool, out_size: u32, in_size: u32) -> Option<File> {
        wait_for_client(create(name, first, out_size, in_size)?)
    }

    #[cfg(test)]
    mod tests {
        use std::os::windows::io::AsRawHandle;

        use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
        use windows::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
            SE_KERNEL_OBJECT,
        };
        use windows::Win32::Security::{DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
        use windows::core::PWSTR;

        /// The access list Windows keeps for `pipe`, in SDDL.
        fn dacl(pipe: &std::fs::File) -> String {
            let h = HANDLE(pipe.as_raw_handle() as _);
            // SAFETY: plain Win32 calls on a handle we own; both buffers
            // are freed with LocalFree once read.
            unsafe {
                let mut sd = PSECURITY_DESCRIPTOR::default();
                GetSecurityInfo(
                    h,
                    SE_KERNEL_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    None,
                    None,
                    Some(&mut sd),
                )
                .ok()
                .expect("security info");
                let mut text = PWSTR::null();
                ConvertSecurityDescriptorToStringSecurityDescriptorW(
                    sd,
                    SDDL_REVISION_1,
                    DACL_SECURITY_INFORMATION,
                    &mut text,
                    None,
                )
                .expect("sddl");
                let out = text.to_string().unwrap();
                let _ = LocalFree(Some(HLOCAL(text.0 as _)));
                let _ = LocalFree(Some(HLOCAL(sd.0)));
                out
            }
        }

        #[test]
        fn pipes_are_open_to_their_owner_only() {
            let name = format!(
                r"\\.\pipe\study-assistant-test-owner-{}",
                std::process::id()
            );
            let pipe = super::create(&name, true, 1024, 1024).expect("pipe made");
            let dacl = dacl(&pipe);
            // Protected, and a single entry for "owner rights": no Everyone
            // (WD), no anonymous (AN), no other account.
            assert!(dacl.starts_with("D:P"), "{dacl}");
            assert_eq!(dacl.matches("(A;").count(), 1, "{dacl}");
            assert!(dacl.ends_with(";;;OW)"), "{dacl}");
            // And the same user can still open it.
            let client = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&name);
            assert!(client.is_ok());
        }
    }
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

    use tauri::{AppHandle, Manager};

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

    /// One pipe instance, connected to a client. Only the user running the
    /// app may open it. `None` if the pipe could not be made (for example
    /// another copy of the app already serves it).
    fn accept(first: bool) -> Option<File> {
        super::pipes::accept(&pipe_name(), first, 64 * 1024, 64 * 1024)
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
