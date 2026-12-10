//! Phone reminder through the user's own Discord bot (SPEC F17). Off until
//! the user agrees (it uses the network). The bot token lives only in
//! Windows Credential Manager; the user's Discord ID is a plain setting.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::consent::{self, Capability};
use crate::discord::{self, Failure};
use crate::secrets::{self, Secret};
use crate::storage::Db;
use crate::timer::{AwaySnapshot, Millis};

const USER_KEY: &str = "discord.user_id";

pub const TEST_TEXT: &str =
    "這是 Study Assistant 的測試訊息：手機提醒設定好了。離開一下的時間到了，會在這裡提醒你。";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PhoneError {
    NotAgreed,
    NoToken,
    NoUser,
    InvalidToken,
    InvalidUser,
    /// The setting or Credential Manager could not be read or written.
    Storage,
    Discord {
        failure: Failure,
    },
}

/// The last failure of a reminder sent in the background, for the settings
/// screen. Cleared by the next success.
#[derive(Default)]
pub struct LastFailure(pub Mutex<Option<Failure>>);

impl LastFailure {
    pub fn record(&self, result: &Result<(), Failure>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = result.clone().err();
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    consent: bool,
    has_token: bool,
    user_id: Option<String>,
    last_failure: Option<Failure>,
}

fn user_id(db: &Db) -> Option<String> {
    db.get_setting(USER_KEY)
        .ok()
        .flatten()
        .filter(|id| discord::valid_user_id(id))
}

/// Token and user ID, if the user agreed and set both up.
pub fn ready(db: &Db) -> Result<(String, String), PhoneError> {
    if !consent::granted(db, Capability::PhoneReminder).unwrap_or(false) {
        return Err(PhoneError::NotAgreed);
    }
    let token = secrets::read(Secret::DiscordBot)
        .map_err(|_| PhoneError::Storage)?
        .ok_or(PhoneError::NoToken)?;
    let user = user_id(db).ok_or(PhoneError::NoUser)?;
    Ok((token, user))
}

/// Opens the DM and sends `text`; returns the channel and message IDs.
pub fn send_to_user(
    http: &impl discord::Http,
    user: &str,
    text: &str,
) -> Result<(String, String), Failure> {
    let channel = discord::open_dm(http, user)?;
    let message = discord::send(http, &channel, text)?;
    Ok((channel, message))
}

// ---- when the time away is up ----

/// How often to look for a tap on ⏩.
const POLL_MS: u64 = 5_000;
/// Stop looking after this long without a tap.
const POLL_FOR_MS: u64 = 2 * 60 * 60_000;
/// Noticed this late (the computer slept): no stale reminder (SPEC F17 step 7).
const STALE_MS: Millis = 2 * 60_000;

/// Generic on purpose: it does not say why the user stepped away.
pub fn time_up_text(extensions_left: u8) -> String {
    let head = "離開一下的時間到了，該回來了。";
    if extensions_left > 0 {
        format!(
            "{head}\n還需要一點時間的話，在這則訊息按 ⏩ 再延長 5 分鐘（還能 {extensions_left} 次）。"
        )
    } else {
        format!("{head}\n已經延長 2 次，不能再延長了。")
    }
}

pub const EXTENDED_TEXT: &str = "已延長 5 分鐘。";

/// What the reminder needs from the rest of the app; faked in tests.
pub trait AwayLink {
    /// Still away with the same deadline, and the user still agrees.
    fn still_waiting(&self) -> bool;
    /// "再 5 分鐘"; false if the timer refused.
    fn extend(&self) -> bool;
    fn sleep(&self, ms: u64);
    fn record(&self, result: Result<(), Failure>);
}

/// Sends the reminder, then, if the user may still extend, waits for a tap
/// on ⏩ while the time away stays up.
pub fn remind(http: &impl discord::Http, link: &impl AwayLink, user: &str, extensions_left: u8) {
    let (channel, message) = match send_to_user(http, user, &time_up_text(extensions_left)) {
        Ok(ids) => ids,
        Err(f) => return link.record(Err(f)),
    };
    link.record(Ok(()));
    if extensions_left == 0 {
        return;
    }
    if let Err(f) = discord::add_extend_reaction(http, &channel, &message) {
        return link.record(Err(f));
    }
    let mut waited = 0;
    while waited < POLL_FOR_MS {
        link.sleep(POLL_MS);
        waited += POLL_MS;
        if !link.still_waiting() {
            return;
        }
        match discord::tapped_extend(http, &channel, &message, user) {
            Ok(true) => {
                if link.extend() {
                    let _ = discord::send(http, &channel, EXTENDED_TEXT);
                }
                return;
            }
            Ok(false) | Err(Failure::Network) => {}
            Err(Failure::RateLimited { retry_ms }) => {
                link.sleep(retry_ms);
                waited += retry_ms;
            }
            Err(f) => return link.record(Err(f)),
        }
    }
}

struct AppLink {
    app: AppHandle,
    until: Millis,
}

impl AwayLink for AppLink {
    fn still_waiting(&self) -> bool {
        let db = self.app.state::<Db>();
        consent::granted(&db, Capability::PhoneReminder).unwrap_or(false)
            && crate::away_until(&self.app) == Some(self.until)
    }

    fn extend(&self) -> bool {
        crate::extend_away(&self.app).is_ok()
    }

    fn sleep(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    /// A failure is never silent: a Windows notification says so (SPEC F17).
    fn record(&self, result: Result<(), Failure>) {
        self.app.state::<LastFailure>().record(&result);
        if result.is_err() {
            use tauri_plugin_notification::NotificationExt;
            let _ = self
                .app
                .notification()
                .builder()
                .title("手機提醒沒有送出")
                .body("原因在「設定 → 手機提醒（Discord）」。")
                .show();
        }
    }
}

/// Called when the time away is up. Does nothing unless the user agreed and
/// set up the bot; the network part runs on its own thread.
pub fn on_time_up(app: &AppHandle, at: Millis, away: &AwaySnapshot) {
    if at - away.until_ms > STALE_MS {
        return;
    }
    let Ok((token, user)) = ready(&app.state::<Db>()) else {
        return;
    };
    let link = AppLink {
        app: app.clone(),
        until: away.until_ms,
    };
    let left = away.extensions_left;
    std::thread::spawn(move || remind(&discord::Client::new(&token), &link, &user, left));
}

#[tauri::command]
pub fn phone_status(db: State<Db>, last: State<LastFailure>) -> Status {
    Status {
        consent: consent::granted(&db, Capability::PhoneReminder).unwrap_or(false),
        has_token: secrets::exists(Secret::DiscordBot),
        user_id: user_id(&db),
        last_failure: last.0.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    }
}

/// Stores the token in Credential Manager. It is never sent back to the UI.
#[tauri::command]
pub fn phone_set_token(token: String) -> Result<(), PhoneError> {
    secrets::write(Secret::DiscordBot, token.trim()).map_err(|e| match e {
        secrets::SecretError::Invalid => PhoneError::InvalidToken,
        secrets::SecretError::System(_) => PhoneError::Storage,
    })
}

#[tauri::command]
pub fn phone_clear_token() -> Result<(), PhoneError> {
    secrets::delete(Secret::DiscordBot).map_err(|_| PhoneError::Storage)
}

#[tauri::command]
pub fn phone_set_user(db: State<Db>, user_id: String) -> Result<(), PhoneError> {
    let id = user_id.trim();
    if !id.is_empty() && !discord::valid_user_id(id) {
        return Err(PhoneError::InvalidUser);
    }
    db.set_setting(USER_KEY, id)
        .map_err(|_| PhoneError::Storage)
}

/// "送出測試訊息". Runs off the main thread: it waits on the network.
#[tauri::command]
pub async fn phone_test(app: AppHandle) -> Result<(), PhoneError> {
    tauri::async_runtime::spawn_blocking(move || {
        let (token, user) = ready(&app.state::<Db>())?;
        let result = send_to_user(&discord::Client::new(&token), &user, TEST_TEXT).map(|_| ());
        app.state::<LastFailure>().record(&result);
        result.map_err(|failure| PhoneError::Discord { failure })
    })
    .await
    .unwrap_or(Err(PhoneError::Storage))
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::discord::fake::Fake;

    #[test]
    fn nothing_is_ready_without_consent() {
        let db = Db::open_in_memory().unwrap();
        db.set_setting(USER_KEY, "123456789012345678").unwrap();
        assert_eq!(ready(&db), Err(PhoneError::NotAgreed));
    }

    #[test]
    fn a_malformed_stored_id_counts_as_none() {
        let db = Db::open_in_memory().unwrap();
        db.set_setting(USER_KEY, "not-an-id").unwrap();
        assert_eq!(user_id(&db), None);
        db.set_setting(USER_KEY, "123456789012345678").unwrap();
        assert_eq!(user_id(&db).as_deref(), Some("123456789012345678"));
    }

    #[test]
    fn sending_opens_the_dm_first() {
        let http = Fake::replying(&[(200, r#"{"id":"900"}"#), (200, r#"{"id":"901"}"#)]);
        let ids = send_to_user(&http, "123456789012345678", TEST_TEXT).unwrap();
        assert_eq!(ids, ("900".into(), "901".into()));
    }

    /// Waits `waiting_for` polls, then says the time away is over.
    #[derive(Default)]
    struct Link {
        waiting_for: Cell<u32>,
        extended: Cell<bool>,
        slept: Cell<u64>,
        results: RefCell<Vec<Result<(), Failure>>>,
    }

    impl AwayLink for Link {
        fn still_waiting(&self) -> bool {
            let n = self.waiting_for.get();
            self.waiting_for.set(n.saturating_sub(1));
            n > 0
        }
        fn extend(&self) -> bool {
            self.extended.set(true);
            true
        }
        fn sleep(&self, ms: u64) {
            self.slept.set(self.slept.get() + ms);
        }
        fn record(&self, result: Result<(), Failure>) {
            self.results.borrow_mut().push(result);
        }
    }

    const USER: &str = "123456789012345678";
    const DM: (u16, &str) = (200, r#"{"id":"900"}"#);
    const SENT: (u16, &str) = (200, r#"{"id":"901"}"#);
    const REACTED: (u16, &str) = (204, "");
    const NOBODY: (u16, &str) = (200, r#"[{"id":"555"}]"#);
    const TAPPED: (u16, &str) = (200, r#"[{"id":"555"},{"id":"123456789012345678"}]"#);

    #[test]
    fn the_message_is_generic_and_says_how_many_extensions_are_left() {
        assert!(time_up_text(2).contains("還能 2 次"));
        assert!(time_up_text(0).contains("不能再延長"));
        assert!(!time_up_text(0).contains("⏩"));
    }

    #[test]
    fn a_tap_on_extend_extends_and_confirms() {
        let http = Fake::replying(&[DM, SENT, REACTED, NOBODY, TAPPED, SENT]);
        let link = Link::default();
        link.waiting_for.set(5);
        remind(&http, &link, USER, 2);
        assert!(link.extended.get());
        assert_eq!(*link.results.borrow(), vec![Ok(())]);
        let seen = http.seen.borrow();
        assert!(seen.last().unwrap().contains(EXTENDED_TEXT));
        assert_eq!(link.slept.get(), 2 * POLL_MS);
    }

    #[test]
    fn coming_back_stops_the_watch() {
        let http = Fake::replying(&[DM, SENT, REACTED, NOBODY]);
        let link = Link::default();
        link.waiting_for.set(1);
        remind(&http, &link, USER, 1);
        assert!(!link.extended.get());
        assert_eq!(http.seen.borrow().len(), 4); // no more polls after that
    }

    #[test]
    fn no_extensions_left_means_no_reaction_and_no_watch() {
        let http = Fake::replying(&[DM, SENT]);
        let link = Link::default();
        link.waiting_for.set(5);
        remind(&http, &link, USER, 0);
        assert_eq!(http.seen.borrow().len(), 2);
        assert_eq!(link.slept.get(), 0);
    }

    #[test]
    fn a_failure_to_send_is_recorded_for_the_settings_screen() {
        let http = Fake::replying(&[(403, r#"{"code":50007}"#)]);
        let link = Link::default();
        remind(&http, &link, USER, 2);
        assert_eq!(*link.results.borrow(), vec![Err(Failure::CannotDm)]);
    }

    #[test]
    fn a_short_network_blip_while_watching_is_ridden_out() {
        // The fake runs out of replies after one poll: every later poll is a
        // network failure, which keeps watching until the user comes back.
        let http = Fake::replying(&[DM, SENT, REACTED, NOBODY]);
        let link = Link::default();
        link.waiting_for.set(3);
        remind(&http, &link, USER, 2);
        assert_eq!(*link.results.borrow(), vec![Ok(())]);
        assert_eq!(link.slept.get(), 4 * POLL_MS);
    }

    #[test]
    fn the_last_failure_is_kept_until_a_success() {
        let last = LastFailure::default();
        last.record(&Err(Failure::CannotDm));
        assert_eq!(*last.0.lock().unwrap(), Some(Failure::CannotDm));
        last.record(&Ok(()));
        assert_eq!(*last.0.lock().unwrap(), None);
    }
}
