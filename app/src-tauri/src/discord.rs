//! The few Discord REST calls the phone reminder needs (SPEC F17): open a DM
//! with the user, send a message, add the ⏩ reaction, and see whether the
//! user tapped it. Plain HTTPS requests from this computer; no Gateway
//! connection and nothing listening for incoming connections.
//!
//! The bot token is only ever put in the Authorization header. It is never
//! part of an error or a URL.

use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

const API: &str = "https://discord.com/api/v10";
/// ⏩, URL-encoded as Discord requires.
const EXTEND_EMOJI: &str = "%E2%8F%A9";
/// Discord asks for this form; it names no one.
const USER_AGENT: &str = "DiscordBot (local-app, 1.0)";

pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// One HTTP request to the Discord API; `path` starts with "/".
pub trait Http {
    fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Reply, Failure>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Put,
}

/// What went wrong, in terms the settings screen can explain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Failure {
    /// Could not reach Discord (offline, DNS, TLS, timeout).
    Network,
    /// The bot token was refused.
    BadToken,
    /// No such user, or the ID is malformed.
    BadUser,
    /// The bot may not DM the user: no shared server, or DMs turned off.
    CannotDm,
    /// Too many requests; try again after this long.
    RateLimited { retry_ms: u64 },
    /// Anything else: the HTTP status and Discord's error code, if any.
    Other { status: u16, code: Option<u64> },
}

/// Maps a reply that was not a success.
pub fn failure(status: u16, body: &str) -> Failure {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let code = parsed.get("code").and_then(Value::as_u64);
    match (status, code) {
        (401, _) => Failure::BadToken,
        (429, _) => Failure::RateLimited {
            retry_ms: parsed
                .get("retry_after")
                .and_then(Value::as_f64)
                .map_or(5_000, |s| (s * 1000.0).ceil() as u64),
        },
        // Unknown User, Invalid Recipient, malformed ID.
        (_, Some(10013 | 50033 | 50035)) => Failure::BadUser,
        (_, Some(50007)) => Failure::CannotDm,
        _ => Failure::Other { status, code },
    }
}

fn ok_json(reply: Reply) -> Result<Value, Failure> {
    if (200..300).contains(&reply.status) {
        Ok(serde_json::from_str(&reply.body).unwrap_or(Value::Null))
    } else {
        Err(failure(reply.status, &reply.body))
    }
}

fn id_of(v: &Value) -> Result<String, Failure> {
    v.get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or(Failure::Other {
            status: 200,
            code: None,
        })
}

/// A Discord user ID: a snowflake, 17 to 20 digits.
pub fn valid_user_id(id: &str) -> bool {
    (17..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

/// The DM channel with the user (Discord returns the existing one if any).
pub fn open_dm(http: &impl Http, user_id: &str) -> Result<String, Failure> {
    if !valid_user_id(user_id) {
        return Err(Failure::BadUser);
    }
    let reply = http.call(
        Method::Post,
        "/users/@me/channels",
        Some(&json!({ "recipient_id": user_id })),
    )?;
    id_of(&ok_json(reply)?)
}

/// Sends plain text that can mention no one; returns the message ID.
pub fn send(http: &impl Http, channel: &str, text: &str) -> Result<String, Failure> {
    let body = json!({ "content": text, "allowed_mentions": { "parse": [] } });
    let reply = http.call(
        Method::Post,
        &format!("/channels/{channel}/messages"),
        Some(&body),
    )?;
    id_of(&ok_json(reply)?)
}

/// The bot adds ⏩ itself, so the user only has to tap it.
pub fn add_extend_reaction(http: &impl Http, channel: &str, message: &str) -> Result<(), Failure> {
    let path = format!("/channels/{channel}/messages/{message}/reactions/{EXTEND_EMOJI}/@me");
    ok_json(http.call(Method::Put, &path, None)?).map(|_| ())
}

/// Whether `user_id` has tapped ⏩ on the message.
pub fn tapped_extend(
    http: &impl Http,
    channel: &str,
    message: &str,
    user_id: &str,
) -> Result<bool, Failure> {
    let path = format!("/channels/{channel}/messages/{message}/reactions/{EXTEND_EMOJI}?limit=100");
    let users = ok_json(http.call(Method::Get, &path, None)?)?;
    Ok(users.as_array().is_some_and(|list| {
        list.iter()
            .any(|u| u.get("id").and_then(Value::as_str) == Some(user_id))
    }))
}

/// The real client: HTTPS through Windows' own TLS and certificate store.
pub struct Client {
    agent: ureq::Agent,
    auth: String,
}

impl Client {
    pub fn new(token: &str) -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let config = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            // Never follow a redirect: the token must only ever go to discord.com.
            .max_redirects(0)
            .https_only(true)
            .timeout_global(Some(Duration::from_secs(15)))
            .user_agent(USER_AGENT)
            .build();
        Self {
            agent: ureq::Agent::new_with_config(config),
            auth: format!("Bot {token}"),
        }
    }
}

impl Http for Client {
    fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Reply, Failure> {
        let url = format!("{API}{path}");
        let auth = self.auth.as_str();
        let result = match (method, body) {
            (Method::Get, _) => self.agent.get(&url).header("Authorization", auth).call(),
            (Method::Post, Some(b)) => self
                .agent
                .post(&url)
                .header("Authorization", auth)
                .content_type("application/json")
                .send(b.to_string()),
            (Method::Post, None) => self
                .agent
                .post(&url)
                .header("Authorization", auth)
                .send_empty(),
            (Method::Put, _) => self
                .agent
                .put(&url)
                .header("Authorization", auth)
                .send_empty(),
        };
        let mut response = result.map_err(|_| Failure::Network)?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_string()
            .unwrap_or_default();
        Ok(Reply { status, body })
    }
}

/// A reply from a fake Discord, for tests here and elsewhere.
#[cfg(test)]
pub mod fake {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct Fake {
        /// Calls seen, as "METHOD path body".
        pub seen: RefCell<Vec<String>>,
        /// Replies in order; a missing one is a network failure.
        pub replies: RefCell<Vec<(u16, String)>>,
    }

    impl Fake {
        pub fn replying(replies: &[(u16, &str)]) -> Self {
            Self {
                seen: RefCell::default(),
                replies: RefCell::new(replies.iter().map(|(s, b)| (*s, b.to_string())).collect()),
            }
        }
    }

    impl Http for Fake {
        fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Reply, Failure> {
            let body = body.map(Value::to_string).unwrap_or_default();
            self.seen
                .borrow_mut()
                .push(format!("{method:?} {path} {body}"));
            let mut replies = self.replies.borrow_mut();
            if replies.is_empty() {
                return Err(Failure::Network);
            }
            let (status, body) = replies.remove(0);
            Ok(Reply { status, body })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    const USER: &str = "123456789012345678";

    #[test]
    fn user_ids_are_snowflakes() {
        assert!(valid_user_id(USER));
        assert!(!valid_user_id("1234"));
        assert!(!valid_user_id("12345678901234567a"));
        assert!(!valid_user_id(""));
    }

    #[test]
    fn opens_a_dm_and_sends_text_that_mentions_no_one() {
        let http = Fake::replying(&[(200, r#"{"id":"900"}"#), (200, r#"{"id":"901"}"#)]);
        let channel = open_dm(&http, USER).unwrap();
        assert_eq!(channel, "900");
        assert_eq!(send(&http, &channel, "@everyone 回來").unwrap(), "901");
        let seen = http.seen.borrow();
        assert_eq!(
            seen[0],
            format!(r#"Post /users/@me/channels {{"recipient_id":"{USER}"}}"#)
        );
        assert!(seen[1].starts_with("Post /channels/900/messages "));
        assert!(seen[1].contains(r#""allowed_mentions":{"parse":[]}"#));
    }

    #[test]
    fn a_bad_user_id_is_refused_without_calling_discord() {
        let http = Fake::default();
        assert_eq!(open_dm(&http, "abc"), Err(Failure::BadUser));
        assert!(http.seen.borrow().is_empty());
    }

    #[test]
    fn sees_whether_the_user_tapped_extend() {
        let http = Fake::replying(&[
            (204, ""),
            (200, r#"[{"id":"555"}]"#),
            (200, &format!(r#"[{{"id":"555"}},{{"id":"{USER}"}}]"#)),
        ]);
        add_extend_reaction(&http, "900", "901").unwrap();
        assert!(!tapped_extend(&http, "900", "901", USER).unwrap());
        assert!(tapped_extend(&http, "900", "901", USER).unwrap());
        let seen = http.seen.borrow();
        assert_eq!(
            seen[0],
            "Put /channels/900/messages/901/reactions/%E2%8F%A9/@me "
        );
        assert!(
            seen[1].starts_with("Get /channels/900/messages/901/reactions/%E2%8F%A9?limit=100")
        );
    }

    #[test]
    fn failures_are_named() {
        assert_eq!(failure(401, r#"{"code":0}"#), Failure::BadToken);
        assert_eq!(failure(403, r#"{"code":50007}"#), Failure::CannotDm);
        assert_eq!(failure(404, r#"{"code":10013}"#), Failure::BadUser);
        assert_eq!(failure(400, r#"{"code":50035}"#), Failure::BadUser);
        assert_eq!(
            failure(429, r#"{"retry_after":1.5}"#),
            Failure::RateLimited { retry_ms: 1500 }
        );
        assert_eq!(
            failure(500, "not json"),
            Failure::Other {
                status: 500,
                code: None
            }
        );
        let http = Fake::default(); // no replies: offline
        assert_eq!(send(&http, "900", "x"), Err(Failure::Network));
    }
}
