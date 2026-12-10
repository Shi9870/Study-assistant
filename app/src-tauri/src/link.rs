//! What the browser extension may ask the app, and the answers (SPEC F4).
//!
//! The extension polls for the site rules. Its blocked page can also ask
//! about a service and act on it the same ways the intercept window can:
//! start a focus round, "仍要開啟" behind the unlock level, or end the focus
//! round early behind the cooldown and code. Every wait is timed by the app.
//!
//! Requests have a fixed shape; anything else gets an error. Without the
//! user's consent every request gets "disabled".

use serde::{Deserialize, Serialize};

use crate::early_end::{EarlyEndError, Status};
use crate::intercept::{ServiceStatus, UnlockFailure, UnlockTicket};
use crate::site_rules::SiteRule;
use crate::timer::Millis;

pub const PROTOCOL: u32 = 1;
/// Longer reasons are refused (the page allows 200 characters).
const MAX_REASON: usize = 500;
const MAX_CODE: usize = 64;

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Request {
    Hello {
        protocol: u32,
    },
    Rules {},
    /// About a service (`None`: the profile's other domains).
    Info {
        service_id: Option<i64>,
    },
    StartFocus {},
    UnlockBegin {
        service_id: i64,
    },
    UnlockFinish {
        service_id: i64,
        reason: String,
    },
    FocusEndBegin {},
    FocusEndStatus {},
    FocusEndFinish {
        code: String,
    },
    FocusEndCancel {},
}

/// The blocked page's view of a service, read fresh.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteView {
    /// `None` for the profile's other domains.
    pub service_name: Option<String>,
    /// Blocked right now because a focus round runs.
    pub focus: bool,
    /// Blocked right now because it is outside the open hours.
    pub hours: bool,
    #[serde(flatten)]
    pub status: ServiceStatus,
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
    /// No consent: block nothing, do nothing.
    Disabled,
    Info(SiteView),
    UnlockTicket(UnlockTicket),
    Unlocked {
        until_ms: Millis,
    },
    UnlockFailed {
        failure: UnlockFailure,
    },
    FocusEnd {
        status: Option<Status>,
    },
    FocusEndFailed {
        failure: EarlyEndError,
    },
    Ok,
    Error {
        message: String,
    },
}

/// The app side of every request. The real one acts on the running app;
/// tests use a fake.
pub trait Backend {
    fn rules(&mut self) -> Vec<SiteRule>;
    fn info(&mut self, service_id: Option<i64>) -> Option<SiteView>;
    fn start_focus(&mut self) -> bool;
    fn unlock_begin(&mut self, service_id: i64) -> UnlockTicket;
    fn unlock_finish(&mut self, service_id: i64, reason: &str) -> Result<Millis, UnlockFailure>;
    fn focus_end_begin(&mut self) -> Result<Status, EarlyEndError>;
    fn focus_end_status(&mut self) -> Option<Status>;
    fn focus_end_finish(&mut self, code: &str) -> Result<(), EarlyEndError>;
    fn focus_end_cancel(&mut self);
}

fn error(message: &str) -> Response {
    Response::Error {
        message: message.into(),
    }
}

/// One extension link. Remembers the rules it last sent.
#[derive(Default)]
pub struct Session {
    last: Option<Vec<SiteRule>>,
}

impl Session {
    /// Answers one raw request. `enabled` is the user's consent.
    pub fn respond(&mut self, raw: &[u8], enabled: bool, app: &mut impl Backend) -> Response {
        let Ok(req) = serde_json::from_slice::<Request>(raw) else {
            return error("unknown request");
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
            Request::Rules {} => {
                let rules = app.rules();
                if self.last.as_ref() == Some(&rules) {
                    Response::Unchanged
                } else {
                    self.last = Some(rules.clone());
                    Response::Rules { rules }
                }
            }
            Request::Info { service_id } => match app.info(service_id) {
                Some(view) => Response::Info(view),
                None => error("no such service"),
            },
            Request::StartFocus {} => {
                if app.start_focus() {
                    Response::Ok
                } else {
                    error("a round is already running")
                }
            }
            Request::UnlockBegin { service_id } => {
                Response::UnlockTicket(app.unlock_begin(service_id))
            }
            Request::UnlockFinish { service_id, reason } => {
                if reason.chars().count() > MAX_REASON {
                    return error("reason too long");
                }
                match app.unlock_finish(service_id, &reason) {
                    Ok(until_ms) => Response::Unlocked { until_ms },
                    Err(failure) => Response::UnlockFailed { failure },
                }
            }
            Request::FocusEndBegin {} => match app.focus_end_begin() {
                Ok(s) => Response::FocusEnd { status: Some(s) },
                Err(failure) => Response::FocusEndFailed { failure },
            },
            Request::FocusEndStatus {} => Response::FocusEnd {
                status: app.focus_end_status(),
            },
            Request::FocusEndFinish { code } => {
                if code.len() > MAX_CODE {
                    return Response::FocusEndFailed {
                        failure: EarlyEndError::WrongCode,
                    };
                }
                match app.focus_end_finish(&code) {
                    Ok(()) => Response::Ok,
                    Err(failure) => Response::FocusEndFailed { failure },
                }
            }
            Request::FocusEndCancel {} => {
                app.focus_end_cancel();
                Response::Ok
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::open_hours::UnlockLevel;

    fn rule(d: &str) -> SiteRule {
        SiteRule {
            domain: d.into(),
            except: vec![],
            service_id: Some(1),
            focus: true,
            hours: false,
        }
    }

    /// Records what was asked; answers from fixed values.
    #[derive(Default)]
    struct Fake {
        rules: Vec<SiteRule>,
        asked: Vec<String>,
        focus_running: bool,
    }

    impl Backend for Fake {
        fn rules(&mut self) -> Vec<SiteRule> {
            self.asked.push("rules".into());
            self.rules.clone()
        }
        fn info(&mut self, service_id: Option<i64>) -> Option<SiteView> {
            self.asked.push(format!("info {service_id:?}"));
            (service_id != Some(404)).then(|| SiteView {
                service_name: service_id.map(|_| "YouTube".into()),
                focus: false,
                hours: true,
                status: ServiceStatus {
                    open_hours: None,
                    next_open_ms: Some(5),
                    rounds_today: 2,
                    unlock_level: UnlockLevel::Lenient,
                    can_start_focus: true,
                    in_focus: false,
                    day_off: false,
                },
            })
        }
        fn start_focus(&mut self) -> bool {
            self.asked.push("start".into());
            !std::mem::replace(&mut self.focus_running, true)
        }
        fn unlock_begin(&mut self, service_id: i64) -> UnlockTicket {
            self.asked.push(format!("unlock {service_id}"));
            UnlockTicket {
                level: UnlockLevel::Lenient,
                wait_ms: 10_000,
            }
        }
        fn unlock_finish(
            &mut self,
            service_id: i64,
            reason: &str,
        ) -> Result<Millis, UnlockFailure> {
            self.asked.push(format!("finish {service_id} {reason}"));
            if reason == "early" {
                Err(UnlockFailure::TooSoon { remaining_ms: 3 })
            } else {
                Ok(99)
            }
        }
        fn focus_end_begin(&mut self) -> Result<Status, EarlyEndError> {
            self.asked.push("end begin".into());
            Ok(Status {
                remaining_ms: 300_000,
                code: None,
            })
        }
        fn focus_end_status(&mut self) -> Option<Status> {
            self.asked.push("end status".into());
            None
        }
        fn focus_end_finish(&mut self, code: &str) -> Result<(), EarlyEndError> {
            self.asked.push(format!("end {code}"));
            if code == "RIGHT" {
                Ok(())
            } else {
                Err(EarlyEndError::WrongCode)
            }
        }
        fn focus_end_cancel(&mut self) {
            self.asked.push("end cancel".into());
        }
    }

    fn ask(s: &mut Session, app: &mut Fake, json: &str) -> serde_json::Value {
        serde_json::to_value(s.respond(json.as_bytes(), true, app)).unwrap()
    }

    #[test]
    fn rules_are_sent_once_until_they_change() {
        let mut s = Session::default();
        let mut app = Fake {
            rules: vec![rule("youtube.com")],
            ..Fake::default()
        };
        let ask = br#"{"type":"rules"}"#;
        assert_eq!(
            s.respond(ask, true, &mut app),
            Response::Rules {
                rules: vec![rule("youtube.com")]
            }
        );
        assert_eq!(s.respond(ask, true, &mut app), Response::Unchanged);
        app.rules.clear();
        assert_eq!(
            s.respond(ask, true, &mut app),
            Response::Rules { rules: vec![] }
        );
        // A new hello means a fresh start: the rules are sent again.
        assert_eq!(
            s.respond(br#"{"type":"hello","protocol":1}"#, true, &mut app),
            Response::Hello { protocol: PROTOCOL }
        );
        assert_eq!(
            s.respond(ask, true, &mut app),
            Response::Rules { rules: vec![] }
        );
    }

    #[test]
    fn without_consent_nothing_is_read_or_done() {
        let mut s = Session::default();
        let mut app = Fake::default();
        for req in [
            r#"{"type":"rules"}"#,
            r#"{"type":"info","serviceId":1}"#,
            r#"{"type":"startFocus"}"#,
            r#"{"type":"unlockBegin","serviceId":1}"#,
            r#"{"type":"focusEndFinish","code":"RIGHT"}"#,
        ] {
            assert_eq!(
                s.respond(req.as_bytes(), false, &mut app),
                Response::Disabled
            );
        }
        assert!(app.asked.is_empty());
    }

    #[test]
    fn malformed_requests_get_an_error_and_do_nothing() {
        let mut s = Session::default();
        let mut app = Fake::default();
        for req in [
            r#"{"type":"unlockEverything"}"#,
            "not json",
            r#"{"type":"unlockBegin"}"#,
            r#"{"type":"unlockBegin","serviceId":"1"}"#,
            r#"{"type":"startFocus","force":true}"#,
        ] {
            assert!(
                matches!(
                    s.respond(req.as_bytes(), true, &mut app),
                    Response::Error { .. }
                ),
                "{req}"
            );
        }
        let long = "x".repeat(MAX_REASON + 1);
        let req = format!(r#"{{"type":"unlockFinish","serviceId":1,"reason":"{long}"}}"#);
        assert!(matches!(
            s.respond(req.as_bytes(), true, &mut app),
            Response::Error { .. }
        ));
        assert!(app.asked.is_empty());
    }

    #[test]
    fn info_for_a_service_and_for_other_domains() {
        let mut s = Session::default();
        let mut app = Fake::default();
        let v = ask(&mut s, &mut app, r#"{"type":"info","serviceId":7}"#);
        assert_eq!(v["type"], "info");
        assert_eq!(v["serviceName"], "YouTube");
        assert_eq!(v["hours"], true);
        assert_eq!(v["roundsToday"], 2);
        assert_eq!(v["unlockLevel"], "lenient");
        let v = ask(&mut s, &mut app, r#"{"type":"info","serviceId":null}"#);
        assert_eq!(v["serviceName"], serde_json::Value::Null);
        let v = ask(&mut s, &mut app, r#"{"type":"info","serviceId":404}"#);
        assert_eq!(v["type"], "error");
    }

    #[test]
    fn unlock_flow_reaches_the_app() {
        let mut s = Session::default();
        let mut app = Fake::default();
        let v = ask(&mut s, &mut app, r#"{"type":"unlockBegin","serviceId":3}"#);
        assert_eq!(v["type"], "unlockTicket");
        assert_eq!(v["waitMs"], 10_000);
        let v = ask(
            &mut s,
            &mut app,
            r#"{"type":"unlockFinish","serviceId":3,"reason":"early"}"#,
        );
        assert_eq!(v["type"], "unlockFailed");
        assert_eq!(v["failure"]["type"], "tooSoon");
        let v = ask(
            &mut s,
            &mut app,
            r#"{"type":"unlockFinish","serviceId":3,"reason":""}"#,
        );
        assert_eq!(v, serde_json::json!({"type": "unlocked", "untilMs": 99}));
        assert_eq!(app.asked, ["unlock 3", "finish 3 early", "finish 3 "]);
    }

    #[test]
    fn focus_end_flow_reaches_the_app() {
        let mut s = Session::default();
        let mut app = Fake::default();
        let v = ask(&mut s, &mut app, r#"{"type":"focusEndBegin"}"#);
        assert_eq!(v["type"], "focusEnd");
        assert_eq!(v["status"]["remainingMs"], 300_000);
        let v = ask(&mut s, &mut app, r#"{"type":"focusEndStatus"}"#);
        assert_eq!(v["status"], serde_json::Value::Null);
        let v = ask(
            &mut s,
            &mut app,
            r#"{"type":"focusEndFinish","code":"WRONG"}"#,
        );
        assert_eq!(v["failure"]["type"], "wrongCode");
        let v = ask(
            &mut s,
            &mut app,
            r#"{"type":"focusEndFinish","code":"RIGHT"}"#,
        );
        assert_eq!(v["type"], "ok");
        ask(&mut s, &mut app, r#"{"type":"focusEndCancel"}"#);
        let long = "X".repeat(MAX_CODE + 1);
        let v = ask(
            &mut s,
            &mut app,
            &format!(r#"{{"type":"focusEndFinish","code":"{long}"}}"#),
        );
        assert_eq!(v["failure"]["type"], "wrongCode");
        assert_eq!(
            app.asked,
            [
                "end begin",
                "end status",
                "end WRONG",
                "end RIGHT",
                "end cancel"
            ]
        );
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

    #[test]
    fn starting_focus_twice_is_refused() {
        let mut s = Session::default();
        let mut app = Fake::default();
        assert_eq!(
            ask(&mut s, &mut app, r#"{"type":"startFocus"}"#)["type"],
            "ok"
        );
        assert_eq!(
            ask(&mut s, &mut app, r#"{"type":"startFocus"}"#)["type"],
            "error"
        );
    }
}
