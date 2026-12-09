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
//! The extension asks for the rules every few seconds; the app answers
//! "unchanged" when nothing changed since its last answer on that link.
//! Without consent the app answers "disabled" and the extension blocks
//! nothing.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::site_rules::SiteRule;

/// The host name registered with Chrome; also in the extension.
pub const HOST_NAME: &str = "dev.shi9870.studyassistant";
/// The extension's id, fixed by the `key` in its manifest.
pub const EXTENSION_ID: &str = "jcijflkamabmflejppadihfbikhmecie";
pub const PROTOCOL: u32 = 1;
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

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Request {
    Hello { protocol: u32 },
    Rules,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Response {
    Hello {
        protocol: u32,
    },
    Rules {
        rules: Vec<SiteRule>,
    },
    Unchanged,
    /// No consent: block nothing.
    Disabled,
    Error {
        message: String,
    },
}

/// One extension link. Remembers what it last sent.
#[derive(Default)]
pub struct Session {
    last: Option<Vec<SiteRule>>,
}

impl Session {
    /// Answers one request. `enabled` is the user's consent; `current`
    /// computes the rules in force.
    pub fn respond(
        &mut self,
        raw: &[u8],
        enabled: bool,
        current: impl FnOnce() -> Vec<SiteRule>,
    ) -> Response {
        let Ok(req) = serde_json::from_slice::<Request>(raw) else {
            return Response::Error {
                message: "unknown request".into(),
            };
        };
        if !enabled {
            self.last = None;
            return Response::Disabled;
        }
        match req {
            Request::Hello { .. } => {
                self.last = None;
                Response::Hello { protocol: PROTOCOL }
            }
            Request::Rules => {
                let rules = current();
                if self.last.as_ref() == Some(&rules) {
                    Response::Unchanged
                } else {
                    self.last = Some(rules.clone());
                    Response::Rules { rules }
                }
            }
        }
    }
}

/// The pipe for this Windows user.
fn pipe_name() -> String {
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

    use super::{Session, pipe_name, read_frame, write_frame};
    use crate::consent::{self, Capability};
    use crate::monitor::RuleInputs;
    use crate::storage::Db;
    use crate::{now_ms, service_store, site_rules};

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

    fn serve(app: AppHandle, mut conn: File) {
        let mut session = Session::default();
        while let Ok(Some(msg)) = read_frame(&mut conn) {
            let db = app.state::<Db>();
            let enabled = consent::granted(&db, Capability::BrowserExtension).unwrap_or(false);
            let answer = session.respond(&msg, enabled, || {
                let now = now_ms();
                let inputs = RuleInputs::read(&app, &db, now);
                let services = service_store::list(&db).unwrap_or_default();
                site_rules::compute(&services, &inputs.other_domains, &inputs.context())
            });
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

    fn rule(d: &str) -> SiteRule {
        SiteRule {
            domain: d.into(),
            except: vec![],
            service_id: Some(1),
            focus: true,
            hours: false,
        }
    }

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

    #[test]
    fn rules_are_sent_once_until_they_change() {
        let mut s = Session::default();
        let ask = br#"{"type":"rules"}"#;
        assert_eq!(
            s.respond(ask, true, || vec![rule("youtube.com")]),
            Response::Rules {
                rules: vec![rule("youtube.com")]
            }
        );
        assert_eq!(
            s.respond(ask, true, || vec![rule("youtube.com")]),
            Response::Unchanged
        );
        assert_eq!(
            s.respond(ask, true, Vec::new),
            Response::Rules { rules: vec![] }
        );
        // A new hello means a fresh start: the rules are sent again.
        assert_eq!(
            s.respond(br#"{"type":"hello","protocol":1}"#, true, Vec::new),
            Response::Hello { protocol: PROTOCOL }
        );
        assert_eq!(
            s.respond(ask, true, Vec::new),
            Response::Rules { rules: vec![] }
        );
    }

    #[test]
    fn without_consent_nothing_is_blocked() {
        let mut s = Session::default();
        let ask = br#"{"type":"rules"}"#;
        s.respond(ask, true, || vec![rule("youtube.com")]);
        assert_eq!(
            s.respond(ask, false, || panic!("rules are not read without consent")),
            Response::Disabled
        );
        // Given again: the rules are sent afresh.
        assert!(matches!(
            s.respond(ask, true, || vec![rule("youtube.com")]),
            Response::Rules { .. }
        ));
    }

    #[test]
    fn unknown_messages_get_an_error() {
        let mut s = Session::default();
        assert!(matches!(
            s.respond(br#"{"type":"unlockEverything"}"#, true, Vec::new),
            Response::Error { .. }
        ));
        assert!(matches!(
            s.respond(b"not json", true, Vec::new),
            Response::Error { .. }
        ));
    }

    #[test]
    fn rules_serialize_for_the_extension() {
        let v = serde_json::to_value(Response::Rules {
            rules: vec![SiteRule {
                domain: "youtube.com".into(),
                except: vec!["music.youtube.com".into()],
                service_id: Some(3),
                focus: false,
                hours: true,
            }],
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type": "rules", "rules": [{
                "domain": "youtube.com", "except": ["music.youtube.com"],
                "serviceId": 3, "focus": false, "hours": true
            }]})
        );
    }
}
