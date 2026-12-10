//! Hotkeys (SPEC F13), kept to two so they are quick to remember:
//!
//! - "下一步" (default Ctrl+Alt+F): start focus, pause or resume it, or come
//!   back from stepping away. Nothing during a break, so a stray press cannot
//!   skip it.
//! - "離開一下" (default Ctrl+Alt+A): the bathroom, 10 minutes, without a menu.
//!
//! They work from any program; in the main window, the main key alone (F and
//! A by default) does the same (handled by the UI). A global press brings the
//! window to the front; if it could not do anything, the window says why for
//! a moment. One switch turns both on or off (default on).
//!
//! Either key can be changed in the settings. A new combination is
//! registered before the old one is let go, so a combination another program
//! holds is refused and the old one kept. A key another program already held
//! at startup is reported in the settings.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State as TauriState};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::storage::Db;
use crate::timer::{AwayReason, Millis, Phase, Snapshot, State, Timer, TimerError};

const ENABLED_KEY: &str = "hotkeys.enabled";
/// "離開一下" from a hotkey: the bathroom, 10 minutes.
const AWAY_MINUTES: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Hotkey {
    Next,
    Away,
}

impl Hotkey {
    const ALL: [Hotkey; 2] = [Hotkey::Next, Hotkey::Away];

    fn index(self) -> usize {
        match self {
            Self::Next => 0,
            Self::Away => 1,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Next => Self::Away,
            Self::Away => Self::Next,
        }
    }

    fn default_combo(self) -> &'static str {
        match self {
            Self::Next => "Ctrl+Alt+F",
            Self::Away => "Ctrl+Alt+A",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Next => "下一步",
            Self::Away => "離開一下",
        }
    }

    fn setting_key(self) -> &'static str {
        match self {
            Self::Next => "hotkeys.next",
            Self::Away => "hotkeys.away",
        }
    }
}

/// A checked key combination, always written the one way it is shown:
/// modifiers in the order Ctrl, Alt, Shift, then the main key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combo {
    label: String,
    /// The key pressed alone in the main window: "F", "5" or "F5".
    main: String,
}

/// Common keys other programs need; taking them everywhere would break them.
const EDITING_KEYS: [&str; 7] = ["A", "C", "V", "X", "Z", "Y", "S"];

impl Combo {
    /// Reads "Ctrl+Alt+F" (any case, any modifier order). The reason for a
    /// refusal is shown to the user as is.
    pub fn parse(text: &str) -> Result<Combo, &'static str> {
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        let mut main: Option<String> = None;
        for token in text.split('+').map(str::trim) {
            if main.is_some() {
                return Err("一個組合只能有一個主要按鍵");
            }
            match token.to_ascii_uppercase().as_str() {
                "CTRL" | "CONTROL" => ctrl = true,
                "ALT" => alt = true,
                "SHIFT" => shift = true,
                "WIN" | "SUPER" | "META" | "CMD" => {
                    return Err("不能用 Windows 鍵，它的組合大多被 Windows 自己占用了");
                }
                key => main = Some(main_key(key).ok_or("主要按鍵要是字母、數字或 F1–F12")?),
            }
        }
        let main = main.ok_or("要再加一個字母、數字或 F1–F12")?;
        if !ctrl && !alt {
            return Err("要包含 Ctrl 或 Alt");
        }
        if ctrl && !alt && !shift && EDITING_KEYS.contains(&main.as_str()) {
            return Err("這組是常用的編輯按鍵（例如複製、貼上），設成快捷鍵會讓其他程式不能用");
        }
        if alt && !ctrl && main == "F4" {
            return Err("Alt+F4 是關閉視窗的按鍵，不能使用");
        }
        let mut parts = Vec::new();
        if ctrl {
            parts.push("Ctrl");
        }
        if alt {
            parts.push("Alt");
        }
        if shift {
            parts.push("Shift");
        }
        parts.push(&main);
        let label = parts.join("+");
        // The library reads the same text; checked here so shortcut() cannot fail.
        label.parse::<Shortcut>().map_err(|_| "這個組合無法使用")?;
        Ok(Combo { label, main })
    }

    fn shortcut(&self) -> Shortcut {
        // parse() made sure this reads.
        self.label.parse().unwrap_or_else(|_| unreachable!())
    }
}

/// "F", "5" or "F5" from what was typed, or None for any other key.
fn main_key(key: &str) -> Option<String> {
    let one_char = key.len() == 1 && key.chars().all(|c| c.is_ascii_alphanumeric());
    let function = key
        .strip_prefix('F')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=12).contains(&n))
        && !key.starts_with("F0");
    (one_char || function).then(|| key.to_string())
}

fn default_combo(key: Hotkey) -> Combo {
    Combo::parse(key.default_combo()).unwrap_or_else(|_| unreachable!())
}

/// Whether `combo` can be used for `key` next to the other key's combination.
fn check_pair(key: Hotkey, combo: &Combo, other: &Combo) -> Result<(), String> {
    if combo.label == other.label {
        return Err(format!("這組已經是「{}」的快捷鍵", key.other().name()));
    }
    if combo.main == other.main {
        return Err(format!(
            "「{}」已經用了 {}，兩個動作的主要按鍵要不一樣，主視窗裡單按才分得出來",
            key.other().name(),
            other.main
        ));
    }
    Ok(())
}

/// The two combinations in use.
pub struct Bindings(Mutex<[Combo; 2]>);

impl Bindings {
    /// The saved combinations, or the defaults where none is saved, one does
    /// not read, or the two clash.
    pub fn load(db: &Db) -> Self {
        let read = |key: Hotkey| {
            db.get_setting(key.setting_key())
                .ok()
                .flatten()
                .and_then(|s| Combo::parse(&s).ok())
                .unwrap_or_else(|| default_combo(key))
        };
        let (next, away) = (read(Hotkey::Next), read(Hotkey::Away));
        let pair = if check_pair(Hotkey::Next, &next, &away).is_ok() {
            [next, away]
        } else {
            [default_combo(Hotkey::Next), default_combo(Hotkey::Away)]
        };
        Bindings(Mutex::new(pair))
    }

    fn get(&self) -> [Combo; 2] {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, key: Hotkey, combo: Combo) {
        self.0.lock().unwrap_or_else(|e| e.into_inner())[key.index()] = combo;
    }
}

/// What "下一步" does in each state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Start,
    Pause,
    Resume,
    ComeBack,
}

pub fn next_step(state: State) -> Option<Step> {
    match state {
        State::Idle | State::AwaitingStart => Some(Step::Start),
        State::Running {
            phase: Phase::Focus,
            ..
        } => Some(Step::Pause),
        State::Paused { .. } => Some(Step::Resume),
        State::Away(_) => Some(Step::ComeBack),
        State::Running { .. } => None,
    }
}

/// Why a press did nothing, shown briefly in the window.
fn refusal(key: Hotkey, step: Option<Step>) -> &'static str {
    match (key, step) {
        (Hotkey::Next, None) => "休息中，快捷鍵不動作",
        (Hotkey::Away, _) => "現在不能離開一下",
        (Hotkey::Next, Some(_)) => "目前狀態不能這樣操作",
    }
}

/// Does what the key means right now.
fn act(app: &AppHandle, key: Hotkey) -> (Option<Step>, Result<Snapshot, TimerError>) {
    match key {
        Hotkey::Next => {
            let step = next_step(crate::timer_state(app));
            let result = match step {
                Some(Step::Start) => crate::start_focus(app),
                Some(Step::Pause) => crate::act(app, Timer::pause),
                Some(Step::Resume) => crate::act(app, Timer::resume),
                Some(Step::ComeBack) => crate::come_back(app),
                None => Err(TimerError::InvalidTransition { action: "next" }),
            };
            (step, result)
        }
        Hotkey::Away => (
            None,
            crate::act(app, |t, now| {
                t.leave(
                    now,
                    AwayReason::Bathroom,
                    Millis::from(AWAY_MINUTES) * 60_000,
                )
            }),
        ),
    }
}

/// A global press: act, then bring the window to the front so the change is
/// seen; if nothing could be done, the window says why for a moment.
pub fn on_press(app: &AppHandle, shortcut: &Shortcut) {
    let combos = app.state::<Bindings>().get();
    let Some(key) = Hotkey::ALL
        .into_iter()
        .find(|k| combos[k.index()].shortcut() == *shortcut)
    else {
        return;
    };
    let (step, result) = act(app, key);
    crate::attention::bring_to_front(app);
    if result.is_err() {
        let _ = app.emit("hotkey:refused", refusal(key, step));
    }
}

/// Keys that could not be registered (held by another program).
#[derive(Default)]
pub struct Failed(Mutex<Vec<Hotkey>>);

impl Failed {
    fn set(&self, keys: Vec<Hotkey>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = keys;
    }
}

pub fn enabled(db: &Db) -> bool {
    db.get_setting(ENABLED_KEY).ok().flatten().as_deref() != Some("false")
}

/// Registers both keys, or removes them.
pub fn apply(app: &AppHandle, on: bool) {
    let gs = app.global_shortcut();
    let mut failed = Vec::new();
    for (key, combo) in Hotkey::ALL.into_iter().zip(app.state::<Bindings>().get()) {
        let s = combo.shortcut();
        if on {
            if !gs.is_registered(s) && gs.register(s).is_err() {
                failed.push(key);
            }
        } else if gs.is_registered(s) {
            let _ = gs.unregister(s);
        }
    }
    app.state::<Failed>().set(failed);
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyStatus {
    key: Hotkey,
    label: String,
    /// Pressed alone in the main window.
    window_key: String,
    /// Another program already uses it.
    taken: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    enabled: bool,
    keys: Vec<KeyStatus>,
}

fn status(app: &AppHandle) -> Status {
    let failed = app
        .state::<Failed>()
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let combos = app.state::<Bindings>().get();
    Status {
        enabled: enabled(&app.state::<Db>()),
        keys: Hotkey::ALL
            .into_iter()
            .map(|key| {
                let c = &combos[key.index()];
                KeyStatus {
                    key,
                    label: c.label.clone(),
                    window_key: c.main.clone(),
                    taken: failed.contains(&key),
                }
            })
            .collect(),
    }
}

/// Tells every window (the main window follows the main keys).
fn changed(app: &AppHandle) -> Status {
    let s = status(app);
    let _ = app.emit("hotkeys:changed", s.clone());
    s
}

#[tauri::command]
pub fn hotkeys_status(app: AppHandle) -> Status {
    status(&app)
}

#[tauri::command]
pub fn hotkeys_set_enabled(
    app: AppHandle,
    db: TauriState<Db>,
    enabled: bool,
) -> Result<Status, String> {
    db.set_setting(ENABLED_KEY, if enabled { "true" } else { "false" })
        .map_err(|e| e.to_string())?;
    apply(&app, enabled);
    Ok(changed(&app))
}

/// While a new combination is being pressed in the settings, the keys are let
/// go, so pressing the old one does not start or pause anything.
#[tauri::command]
pub fn hotkeys_capture(app: AppHandle, db: TauriState<Db>, on: bool) {
    apply(&app, !on && enabled(&db));
}

/// Changes one key. On a refusal the old combination stays, and the reason
/// is returned for the user.
#[tauri::command]
pub fn hotkey_set(
    app: AppHandle,
    db: TauriState<Db>,
    key: Hotkey,
    combo: String,
) -> Result<Status, String> {
    let result = set_combo(&app, &db, key, &combo);
    if result.is_err() {
        // The keys were let go while the combination was pressed: take them back.
        apply(&app, enabled(&db));
    }
    result
}

fn set_combo(app: &AppHandle, db: &Db, key: Hotkey, combo: &str) -> Result<Status, String> {
    let combo = Combo::parse(combo).map_err(str::to_string)?;
    let bindings = app.state::<Bindings>();
    let current = bindings.get();
    let old = current[key.index()].clone();
    if combo == old {
        apply(app, enabled(db));
        return Ok(changed(app));
    }
    check_pair(key, &combo, &current[key.other().index()])?;
    let gs = app.global_shortcut();
    let on = enabled(db);
    // The settings let go of the keys while one was being pressed.
    apply(app, false);
    if on && gs.register(combo.shortcut()).is_err() {
        apply(app, true);
        return Err(format!(
            "{} 被其他程式占用了，保留原本的 {}",
            combo.label, old.label
        ));
    }
    if db.set_setting(key.setting_key(), &combo.label).is_err() {
        let _ = gs.unregister(combo.shortcut());
        apply(app, on);
        return Err("無法儲存設定，保留原本的按鍵".into());
    }
    bindings.set(key, combo);
    apply(app, on);
    Ok(changed(app))
}

/// Back to Ctrl+Alt+F and Ctrl+Alt+A.
#[tauri::command]
pub fn hotkeys_reset(app: AppHandle, db: TauriState<Db>) -> Result<Status, String> {
    apply(&app, false);
    let bindings = app.state::<Bindings>();
    let mut saved = Ok(());
    for key in Hotkey::ALL {
        bindings.set(key, default_combo(key));
        saved = saved.and(db.set_setting(key.setting_key(), key.default_combo()));
    }
    apply(&app, enabled(&db));
    saved.map_err(|_| "無法儲存設定".to_string())?;
    Ok(changed(&app))
}

/// The main key pressed alone in the main window: the same as the global key,
/// without the raise (the window is already in front). Off with the switch.
#[tauri::command]
pub fn hotkey_press(
    app: AppHandle,
    db: TauriState<Db>,
    key: Hotkey,
) -> Result<Snapshot, TimerError> {
    if !enabled(&db) {
        return Err(TimerError::InvalidTransition { action: "hotkey" });
    }
    act(&app, key).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::{Away, AwayReturn};
    use tauri_plugin_global_shortcut::{Code, Modifiers};

    #[test]
    fn next_does_the_natural_thing_in_each_state() {
        assert_eq!(next_step(State::Idle), Some(Step::Start));
        assert_eq!(next_step(State::AwaitingStart), Some(Step::Start));
        let focus = State::Running {
            phase: Phase::Focus,
            ends_at: 1,
        };
        assert_eq!(next_step(focus), Some(Step::Pause));
        assert_eq!(
            next_step(State::Paused { remaining: 1 }),
            Some(Step::Resume)
        );
        let away = State::Away(Away {
            reason: AwayReason::Bathroom,
            since: 0,
            until: 1,
            back: AwayReturn::Idle,
            announced: false,
            extended: 0,
            shown_from: 0,
        });
        assert_eq!(next_step(away), Some(Step::ComeBack));
    }

    #[test]
    fn next_never_touches_a_break() {
        for phase in [Phase::ShortBreak, Phase::LongBreak] {
            assert_eq!(next_step(State::Running { phase, ends_at: 1 }), None);
        }
        assert_eq!(refusal(Hotkey::Next, None), "休息中，快捷鍵不動作");
        assert_eq!(refusal(Hotkey::Away, None), "現在不能離開一下");
    }

    #[test]
    fn the_defaults_are_ctrl_alt_f_and_a() {
        let next = default_combo(Hotkey::Next);
        assert_eq!(
            next.shortcut(),
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyF)
        );
        assert_eq!(next.main, "F");
        assert_eq!(default_combo(Hotkey::Away).label.as_str(), "Ctrl+Alt+A");
    }

    #[test]
    fn combos_are_written_one_way() {
        let c = Combo::parse("shift + alt + ctrl + j").unwrap();
        assert_eq!(
            (c.label.as_str(), c.main.as_str()),
            ("Ctrl+Alt+Shift+J", "J")
        );
        assert_eq!(Combo::parse("Alt+5").unwrap().label.as_str(), "Alt+5");
        let f = Combo::parse("Ctrl+F12").unwrap();
        assert_eq!((f.label.as_str(), f.main.as_str()), ("Ctrl+F12", "F12"));
        assert_eq!(
            f.shortcut(),
            Shortcut::new(Some(Modifiers::CONTROL), Code::F12)
        );
    }

    #[test]
    fn combos_that_would_get_in_the_way_are_refused() {
        assert_eq!(Combo::parse("Shift+F"), Err("要包含 Ctrl 或 Alt"));
        assert_eq!(Combo::parse("F"), Err("要包含 Ctrl 或 Alt"));
        assert_eq!(
            Combo::parse("Ctrl+Alt"),
            Err("要再加一個字母、數字或 F1–F12")
        );
        assert!(
            Combo::parse("Win+Alt+F")
                .unwrap_err()
                .contains("Windows 鍵")
        );
        assert!(Combo::parse("Ctrl+C").unwrap_err().contains("複製"));
        assert!(Combo::parse("Ctrl+Shift+C").is_ok());
        assert!(Combo::parse("Alt+F4").unwrap_err().contains("關閉視窗"));
        assert_eq!(
            Combo::parse("Ctrl+Alt+F13"),
            Err("主要按鍵要是字母、數字或 F1–F12")
        );
        assert_eq!(
            Combo::parse("Ctrl+Alt+Space"),
            Err("主要按鍵要是字母、數字或 F1–F12")
        );
        assert_eq!(Combo::parse("Ctrl+F+G"), Err("一個組合只能有一個主要按鍵"));
    }

    #[test]
    fn the_two_keys_must_differ_in_their_main_key() {
        let away = default_combo(Hotkey::Away);
        let same = Combo::parse("Alt+Ctrl+A").unwrap();
        assert_eq!(
            check_pair(Hotkey::Next, &same, &away),
            Err("這組已經是「離開一下」的快捷鍵".into())
        );
        let same_letter = Combo::parse("Ctrl+Shift+A").unwrap();
        assert!(
            check_pair(Hotkey::Next, &same_letter, &away)
                .unwrap_err()
                .contains("主要按鍵要不一樣")
        );
        let fine = Combo::parse("Ctrl+Alt+J").unwrap();
        assert!(check_pair(Hotkey::Next, &fine, &away).is_ok());
    }

    #[test]
    fn saved_combos_load_and_bad_ones_fall_back() {
        let db = Db::open_in_memory().unwrap();
        let b = Bindings::load(&db).get();
        assert_eq!(b[0].label.as_str(), "Ctrl+Alt+F");
        db.set_setting("hotkeys.next", "Ctrl+Alt+J").unwrap();
        db.set_setting("hotkeys.away", "nonsense").unwrap();
        let b = Bindings::load(&db).get();
        assert_eq!(
            (b[0].label.as_str(), b[1].label.as_str()),
            ("Ctrl+Alt+J", "Ctrl+Alt+A")
        );
        // Two saved keys that clash: both go back to the defaults.
        db.set_setting("hotkeys.away", "Ctrl+Shift+J").unwrap();
        let b = Bindings::load(&db).get();
        assert_eq!(
            (b[0].label.as_str(), b[1].label.as_str()),
            ("Ctrl+Alt+F", "Ctrl+Alt+A")
        );
    }

    #[test]
    fn hotkeys_are_on_unless_turned_off() {
        let db = Db::open_in_memory().unwrap();
        assert!(enabled(&db));
        db.set_setting(ENABLED_KEY, "false").unwrap();
        assert!(!enabled(&db));
        db.set_setting(ENABLED_KEY, "true").unwrap();
        assert!(enabled(&db));
    }
}
