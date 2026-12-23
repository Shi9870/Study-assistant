//! 桌面小精靈: starts PomoChibi, a program installed on its own, so that it
//! follows the timer, and asks it to quit when the user turns it off.
//!
//! Only PomoChibi's own exe is started: the one its installer recorded in
//! the current user's uninstall entry, or else one the user picked, and in
//! both cases only a file named `pomo-chibi.exe`. It is started with
//! `--with-pomodoro`: a sprite started that way quits once this app's link
//! ends, so it closes with this app. A sprite the user started themselves
//! keeps running and only follows. Nothing restarts it if it ends.
//!
//! The switch needs the plugin consent (observe.rs): without it the sprite
//! would have nothing to read, so it cannot be turned on, and withdrawing
//! consent turns it off.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::consent::{self, Capability};
use crate::storage::Db;

/// The name PomoChibi's installer gives its exe.
pub const EXE_NAME: &str = "pomo-chibi.exe";
/// Tells PomoChibi that this app started it (and that it should follow).
pub const WITH_POMODORO_ARG: &str = "--with-pomodoro";
/// Written by PomoChibi's installer (current user, no admin rights).
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\PomoChibi";
const ENABLED_KEY: &str = "sprite.enabled";
const PICKED_KEY: &str = "sprite.exe";

// ---- which exe ------------------------------------------------------------------

/// A full path to a file named like PomoChibi's exe.
pub fn is_sprite_exe(path: &Path) -> bool {
    path.is_absolute()
        && path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(EXE_NAME))
}

/// A `DisplayIcon` value may be quoted and end in an icon index:
/// `"C:\Apps\PomoChibi\pomo-chibi.exe",0`.
fn icon_path(value: &str) -> &str {
    let v = value.trim();
    let v = match v.rsplit_once(',') {
        Some((path, index)) if index.trim().parse::<i32>().is_ok() => path.trim(),
        _ => v,
    };
    v.trim_matches('"')
}

/// The exe PomoChibi's installer recorded: `DisplayIcon` names it, else it
/// is in `InstallLocation`. Anything not named like its exe is ignored.
pub fn from_uninstall(
    display_icon: Option<&str>,
    install_location: Option<&str>,
) -> Option<PathBuf> {
    let icon = display_icon.map(|v| PathBuf::from(icon_path(v)));
    let folder = install_location.map(|d| PathBuf::from(d.trim().trim_matches('"')).join(EXE_NAME));
    icon.into_iter().chain(folder).find(|p| is_sprite_exe(p))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Found {
    /// Where its installer put it.
    Installed,
    /// The exe the user picked.
    Picked,
}

/// The installed exe if it is there, else the one the user picked.
pub fn find(
    installed: Option<PathBuf>,
    picked: Option<PathBuf>,
    exists: impl Fn(&Path) -> bool,
) -> Option<(PathBuf, Found)> {
    installed
        .map(|p| (p, Found::Installed))
        .into_iter()
        .chain(picked.map(|p| (p, Found::Picked)))
        .find(|(p, _)| is_sprite_exe(p) && exists(p))
}

fn installed() -> Option<PathBuf> {
    from_uninstall(
        registry::read_string(UNINSTALL_KEY, Some("DisplayIcon")).as_deref(),
        registry::read_string(UNINSTALL_KEY, Some("InstallLocation")).as_deref(),
    )
}

fn located(db: &Db) -> Option<(PathBuf, Found)> {
    find(installed(), picked(db), Path::is_file)
}

// ---- saved choices ----------------------------------------------------------------

/// The switch as saved; off until turned on.
pub fn saved_on(db: &Db) -> bool {
    db.get_setting(ENABLED_KEY).ok().flatten().as_deref() == Some("true")
}

pub fn save_on(db: &Db, on: bool) -> Result<(), crate::storage::StorageError> {
    db.set_setting(ENABLED_KEY, if on { "true" } else { "false" })
}

fn picked(db: &Db) -> Option<PathBuf> {
    db.get_setting(PICKED_KEY)
        .ok()
        .flatten()
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

fn consented(db: &Db) -> bool {
    consent::granted(db, Capability::PluginObserve).unwrap_or(false)
}

// ---- the switch -------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum SwitchError {
    NoConsent,
    NotFound,
    Launch(String),
    Storage,
}

impl SwitchError {
    pub fn message(&self) -> String {
        match self {
            Self::NoConsent => "請先同意讓外掛讀取番茄鐘的狀態".into(),
            Self::NotFound => "找不到 PomoChibi，請選擇它的執行檔".into(),
            Self::Launch(e) => format!("無法啟動 PomoChibi：{e}"),
            Self::Storage => "無法儲存設定".into(),
        }
    }
}

/// Turning on starts the sprite; the switch is saved only if it started.
pub fn turn_on(
    db: &Db,
    exe: Option<PathBuf>,
    launch: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<(), SwitchError> {
    if !consented(db) {
        return Err(SwitchError::NoConsent);
    }
    let exe = exe.ok_or(SwitchError::NotFound)?;
    launch(&exe).map_err(|e| SwitchError::Launch(e.to_string()))?;
    save_on(db, true).map_err(|_| SwitchError::Storage)
}

/// Turning off asks the sprite to quit, even if the switch cannot be saved.
pub fn turn_off(db: &Db, quit: impl FnOnce()) -> Result<(), SwitchError> {
    let saved = save_on(db, false);
    quit();
    saved.map_err(|_| SwitchError::Storage)
}

/// When this app starts: the sprite comes along if the switch is on and
/// consent stands. A failure leaves the switch as it is, to try next time.
pub fn at_start(db: &Db, exe: Option<PathBuf>, launch: impl FnOnce(&Path) -> io::Result<()>) {
    if saved_on(db)
        && consented(db)
        && let Some(exe) = exe
    {
        let _ = launch(&exe);
    }
}

/// How the sprite is started: from its own folder, told who started it.
pub fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.arg(WITH_POMODORO_ARG)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = exe.parent() {
        c.current_dir(dir);
    }
    c
}

/// Starts it and lets it run on its own; this app never waits for it. If
/// it is running already, PomoChibi passes the start to the running one.
fn launch(exe: &Path) -> io::Result<()> {
    command(exe).spawn().map(drop)
}

// ---- commands ---------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// On, and consent stands.
    pub enabled: bool,
    /// The exe that would be started, if one was found.
    pub exe: Option<String>,
    pub found: Option<Found>,
}

fn status(db: &Db) -> Status {
    let located = located(db);
    Status {
        enabled: saved_on(db) && consented(db),
        exe: located
            .as_ref()
            .map(|(p, _)| p.to_string_lossy().into_owned()),
        found: located.map(|(_, f)| f),
    }
}

#[tauri::command]
pub fn sprite_status(db: State<Db>) -> Status {
    status(&db)
}

#[tauri::command]
pub fn sprite_set(app: AppHandle, db: State<Db>, enabled: bool) -> Result<Status, String> {
    let done = if enabled {
        turn_on(&db, located(&db).map(|(p, _)| p), launch)
    } else {
        turn_off(&db, || app.state::<crate::observe::Observers>().quit_all())
    };
    done.map_err(|e| e.message())?;
    Ok(status(&db))
}

/// The file picker, when the installed exe is not found. `None` if the user
/// cancelled; any file not named like PomoChibi's exe is refused.
#[tauri::command]
pub async fn sprite_pick(app: AppHandle) -> Result<Option<Status>, String> {
    let dialog = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        dialog
            .dialog()
            .file()
            .set_title("選擇 PomoChibi 的執行檔")
            .add_filter("程式", &["exe"])
            .blocking_pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else {
        return Ok(None);
    };
    if !is_sprite_exe(&path) {
        return Err(format!("只能選擇 PomoChibi 的執行檔（{EXE_NAME}）"));
    }
    let db = app.state::<Db>();
    db.set_setting(PICKED_KEY, &path.to_string_lossy())
        .map_err(|_| SwitchError::Storage.message())?;
    Ok(Some(status(&db)))
}

pub fn launch_at_start(app: &AppHandle) {
    let db = app.state::<Db>();
    at_start(&db, located(&db).map(|(p, _)| p), launch);
}

// ---- the registry -----------------------------------------------------------------

#[cfg(windows)]
pub mod registry {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::{HSTRING, PCWSTR};

    /// A text value under `HKCU\<subkey>` (`None` names the default value).
    pub fn read_string(subkey: &str, name: Option<&str>) -> Option<String> {
        let subkey = HSTRING::from(subkey);
        let name = name.map(HSTRING::from);
        let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
        let mut bytes = 0u32;
        // SAFETY: plain Win32 calls; the buffer is as long as the size the
        // first call reported, and the second call is told that size.
        unsafe {
            let r = RegGetValueW(
                HKEY_CURRENT_USER,
                &subkey,
                name,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&mut bytes),
            );
            if r != ERROR_SUCCESS {
                return None;
            }
            let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
            let r = RegGetValueW(
                HKEY_CURRENT_USER,
                &subkey,
                name,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut bytes),
            );
            if r != ERROR_SUCCESS {
                return None;
            }
            // The value ends in one or more NULs, dropped here.
            Some(
                String::from_utf16_lossy(&buf)
                    .trim_end_matches('\0')
                    .to_owned(),
            )
        }
    }
}

#[cfg(not(windows))]
pub mod registry {
    pub fn read_string(_subkey: &str, _name: Option<&str>) -> Option<String> {
        None
    }
}

#[cfg(test)]
#[path = "sprite_tests.rs"]
mod tests;
