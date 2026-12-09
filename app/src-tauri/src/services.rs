//! The service library (SPEC "服務庫與封鎖規則"): a global list of services,
//! each naming the programs and domains that make it up plus optional open
//! hours. Profiles only tick which services to block during focus.
//!
//! Matching is generic: a game, a chat app and a video site are all just
//! services. The built-in templates are sample data, and every program and
//! domain in them was checked against a real install or an official source
//! before being written here (see SPEC "風險").

use serde::{Deserialize, Serialize};

use crate::domains::{self, DomainError, Rule};

/// How a program is recognised. Names alone are never enough: a Win32
/// program needs its signer (or, if unsigned, a full path), a Store app its
/// Package Family Name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum AppMatcher {
    Win32 {
        /// File name, e.g. `steam.exe`.
        exe: String,
        /// Full path; `None` means any folder (install locations vary).
        #[serde(default)]
        path: Option<String>,
        /// Code-signing certificate subject CN, e.g. `Valve Corp.`.
        #[serde(default)]
        publisher: Option<String>,
    },
    Store {
        package_family_name: String,
        /// The package's Publisher field, e.g. `CN=...`.
        publisher: String,
    },
}

/// Minutes since local midnight. `end_min <= start_min` means the window
/// crosses midnight and belongs to the day it starts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub start_min: u16,
    pub end_min: u16,
}

pub const MIDNIGHT: u16 = 24 * 60;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "windows", rename_all = "camelCase")]
pub enum DayRule {
    #[default]
    Unrestricted,
    /// Open only inside these windows; an empty list means closed all day.
    Windows(Vec<Window>),
}

/// Weekday = Monday to Friday, weekend = Saturday and Sunday.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenHours {
    pub weekday: DayRule,
    pub weekend: DayRule,
}

/// What a service consists of; the editor only shows the matching lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceKind {
    /// Programs only, e.g. a game.
    App,
    /// Domains only, e.g. a video site.
    Web,
    /// Both, e.g. a chat service with a desktop app and a web version.
    #[default]
    Both,
}

impl ServiceKind {
    /// The kind that fits what a service already lists (for data saved
    /// before kinds existed, and for the templates).
    pub fn infer(apps: &[AppMatcher], domains: &[String]) -> Self {
        match (apps.is_empty(), domains.is_empty()) {
            (false, true) => Self::App,
            (true, _) => Self::Web,
            (false, false) => Self::Both,
        }
    }

    pub fn has_apps(self) -> bool {
        self != Self::Web
    }

    pub fn has_domains(self) -> bool {
        self != Self::App
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    /// `None` when creating a new service.
    #[serde(default)]
    pub id: Option<i64>,
    pub name: String,
    /// Set for services that came from a built-in template, so "還原預設"
    /// knows what to restore.
    #[serde(default)]
    pub template_key: Option<String>,
    #[serde(default)]
    pub kind: ServiceKind,
    #[serde(default)]
    pub apps: Vec<AppMatcher>,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub exceptions: Vec<String>,
    #[serde(default)]
    pub hours: OpenHours,
}

impl Service {
    pub fn rules(&self) -> Vec<Rule> {
        let blocks = self.domains.iter().map(|d| Rule::block(d));
        blocks
            .chain(self.exceptions.iter().map(|d| Rule::allow(d)))
            .collect()
    }

    pub fn blocks_host(&self, host: &str) -> bool {
        domains::is_blocked(host, &self.rules())
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ServiceError {
    InvalidName,
    InvalidDomain {
        value: String,
        reason: DomainError,
    },
    BlockedAndAllowed {
        domain: String,
    },
    /// Missing file name, a file name that is not an `.exe`, or a Win32
    /// program with neither signer nor full path.
    InvalidApp {
        exe: String,
    },
    /// System programs and this app can never be restricted.
    ProtectedApp {
        exe: String,
    },
    InvalidHours,
    NameTaken,
    NotFound,
    /// "還原預設" on a service that did not come from a template.
    NoTemplate,
    /// Services cannot be edited while focus is running or paused.
    Locked,
    Storage {
        message: String,
    },
}

impl From<crate::storage::StorageError> for ServiceError {
    fn from(e: crate::storage::StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

impl From<rusqlite::Error> for ServiceError {
    fn from(e: rusqlite::Error) -> Self {
        crate::storage::StorageError::from(e).into()
    }
}

// ---- built-in templates ------------------------------------------------

fn win32(exe: &str, publisher: &str) -> AppMatcher {
    AppMatcher::Win32 {
        exe: exe.into(),
        path: None,
        publisher: Some(publisher.into()),
    }
}

fn store(pfn: &str, publisher: &str) -> AppMatcher {
    AppMatcher::Store {
        package_family_name: pfn.into(),
        publisher: publisher.into(),
    }
}

/// 18:00 to midnight on every day: the default for game services.
fn evenings() -> OpenHours {
    let day = DayRule::Windows(vec![Window {
        start_min: 18 * 60,
        end_min: MIDNIGHT,
    }]);
    OpenHours {
        weekday: day.clone(),
        weekend: day,
    }
}

fn template(key: &str, name: &str, apps: Vec<AppMatcher>, domains: &[&str]) -> Service {
    let domains: Vec<String> = domains.iter().map(|d| d.to_string()).collect();
    Service {
        id: None,
        name: name.into(),
        template_key: Some(key.into()),
        kind: ServiceKind::infer(&apps, &domains),
        apps,
        domains,
        exceptions: vec![],
        hours: OpenHours::default(),
    }
}

/// The built-in templates. Sources:
/// - Win32 signers and Store package IDs: read from installed copies
///   (HoYoPlay 1.20.1.392, Steam, Discord app-1.0.9271, Spotify and WhatsApp
///   from the Microsoft Store).
/// - Threads moved to threads.com in April 2025; threads.net still redirects.
/// - Left out until they can be checked: the Spotify installer version's
///   signer, an Instagram/Threads desktop app, and the mainland China build of
///   Genshin Impact.
pub fn builtin_templates() -> Vec<Service> {
    const HOYO: &str = "COGNOSPHERE PTE. LTD.";
    vec![
        template("youtube", "YouTube", vec![], &["youtube.com", "youtu.be"]),
        template("instagram", "Instagram", vec![], &["instagram.com"]),
        template(
            "threads",
            "Threads",
            vec![],
            &["threads.com", "threads.net"],
        ),
        template(
            "whatsapp",
            "WhatsApp",
            vec![store(
                "5319275A.WhatsAppDesktop_cv1g1gvanyjgm",
                "CN=24803D75-212C-471A-BC57-9EF86AB91435",
            )],
            &["web.whatsapp.com"],
        ),
        template(
            "discord",
            "Discord",
            vec![win32("Discord.exe", "Discord Inc.")],
            &["discord.com"],
        ),
        template(
            "spotify",
            "Spotify",
            vec![store(
                "SpotifyAB.SpotifyMusic_zpdnekdrzrea0",
                "CN=453637B3-4E12-4CDF-B0D3-2A3C863BF6EF",
            )],
            &["open.spotify.com"],
        ),
        Service {
            hours: evenings(),
            ..template(
                "genshin",
                "原神",
                vec![
                    // The HoYoPlay launcher runs without admin rights, so it
                    // can be closed; the other two ask for admin rights.
                    win32("launcher.exe", HOYO),
                    win32("HYP.exe", HOYO),
                    win32("GenshinImpact.exe", HOYO),
                ],
                &[],
            )
        },
        Service {
            hours: evenings(),
            ..template(
                "steam",
                "Steam",
                vec![win32("steam.exe", "Valve Corp.")],
                &[],
            )
        },
    ]
}

/// The template a service was created from, for "還原預設". The id is kept.
pub fn restore_default(s: &Service) -> Option<Service> {
    let key = s.template_key.as_deref()?;
    let t = builtin_templates()
        .into_iter()
        .find(|t| t.template_key.as_deref() == Some(key))?;
    Some(Service { id: s.id, ..t })
}

// ---- protected programs ------------------------------------------------

/// This app's own executable (Cargo package name).
pub const SELF_EXE: &str = "study-assistant.exe";

/// Core Windows programs that must never be closed. Anything under the
/// Windows folder or signed as part of Windows is also protected.
const SYSTEM_EXES: &[&str] = &[
    "system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "svchost.exe",
    "dwm.exe",
    "explorer.exe",
    "taskmgr.exe",
    "sihost.exe",
    "fontdrvhost.exe",
    "ctfmon.exe",
    "conhost.exe",
    "runtimebroker.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "logonui.exe",
    "msedgewebview2.exe",
];

const WINDOWS_SIGNERS: &[&str] = &["Microsoft Windows", "Microsoft Windows Publisher"];

/// `windows_dir` is the system's Windows folder (e.g. `C:\Windows`), passed
/// in so this stays testable.
pub fn is_protected(app: &AppMatcher, windows_dir: &str) -> bool {
    let (exe, path, publisher) = match app {
        AppMatcher::Win32 {
            exe,
            path,
            publisher,
        } => (exe, path, publisher),
        // Windows components shipped as packages are published by Windows.
        AppMatcher::Store { publisher, .. } => {
            return publisher.starts_with("CN=Microsoft Windows");
        }
    };
    let exe = exe.to_lowercase();
    if exe == SELF_EXE || SYSTEM_EXES.contains(&exe.as_str()) {
        return true;
    }
    if publisher
        .as_deref()
        .is_some_and(|p| WINDOWS_SIGNERS.contains(&p))
    {
        return true;
    }
    let under = |p: &str| {
        let dir = windows_dir.trim_end_matches(['\\', '/']).to_lowercase() + "\\";
        p.replace('/', "\\").to_lowercase().starts_with(&dir)
    };
    path.as_deref().is_some_and(under)
}

// ---- validation --------------------------------------------------------

fn normalize_list(list: &[String]) -> Result<Vec<String>, ServiceError> {
    let mut out: Vec<String> = Vec::new();
    for raw in list.iter().filter(|s| !s.trim().is_empty()) {
        let d = domains::normalize(raw).map_err(|reason| ServiceError::InvalidDomain {
            value: raw.clone(),
            reason,
        })?;
        if !out.contains(&d) {
            out.push(d);
        }
    }
    Ok(out)
}

fn exe_ok(exe: &str) -> bool {
    !exe.contains(['\\', '/']) && exe.len() > 4 && exe.to_lowercase().ends_with(".exe")
}

fn validate_app(app: AppMatcher, windows_dir: &str) -> Result<AppMatcher, ServiceError> {
    let app = match app {
        AppMatcher::Win32 {
            exe,
            path,
            publisher,
        } => {
            let exe = exe.trim().to_string();
            let path = path.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
            let publisher = publisher
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty());
            if !exe_ok(&exe) || (path.is_none() && publisher.is_none()) {
                return Err(ServiceError::InvalidApp { exe });
            }
            AppMatcher::Win32 {
                exe,
                path,
                publisher,
            }
        }
        AppMatcher::Store {
            package_family_name,
            publisher,
        } => {
            let pfn = package_family_name.trim().to_string();
            if !pfn.contains('_') || publisher.trim().is_empty() {
                return Err(ServiceError::InvalidApp { exe: pfn });
            }
            AppMatcher::Store {
                package_family_name: pfn,
                publisher: publisher.trim().to_string(),
            }
        }
    };
    if is_protected(&app, windows_dir) {
        let exe = match &app {
            AppMatcher::Win32 { exe, .. } => exe.clone(),
            AppMatcher::Store {
                package_family_name,
                ..
            } => package_family_name.clone(),
        };
        return Err(ServiceError::ProtectedApp { exe });
    }
    Ok(app)
}

fn day_ok(day: &DayRule) -> bool {
    match day {
        DayRule::Unrestricted => true,
        DayRule::Windows(ws) => ws
            .iter()
            .all(|w| w.start_min < MIDNIGHT && w.end_min <= MIDNIGHT && w.start_min != w.end_min),
    }
}

/// Validates and normalizes a service before it is stored.
pub fn validate(mut s: Service, windows_dir: &str) -> Result<Service, ServiceError> {
    s.name = s.name.trim().to_string();
    if s.name.is_empty() || s.name.chars().count() > 30 {
        return Err(ServiceError::InvalidName);
    }
    // Lists the kind does not show are dropped, so nothing hidden blocks.
    if !s.kind.has_apps() {
        s.apps.clear();
    }
    if !s.kind.has_domains() {
        s.domains.clear();
        s.exceptions.clear();
    }
    s.domains = normalize_list(&s.domains)?;
    s.exceptions = normalize_list(&s.exceptions)?;
    if let Some(domain) = domains::conflicts(&s.rules()).into_iter().next() {
        return Err(ServiceError::BlockedAndAllowed { domain });
    }
    s.apps = s
        .apps
        .into_iter()
        .map(|a| validate_app(a, windows_dir))
        .collect::<Result<_, _>>()?;
    if !day_ok(&s.hours.weekday) || !day_ok(&s.hours.weekend) {
        return Err(ServiceError::InvalidHours);
    }
    Ok(s)
}

// ---- AI-wait guard -----------------------------------------------------

/// Sites the AI-wait mode watches; blocking them would defeat it.
pub const AI_SITES: &[&str] = &["claude.ai", "chatgpt.com", "gemini.google.com"];

/// AI sites that these services or extra domains would block, for the
/// warning in the profile editor.
pub fn blocked_ai_sites(services: &[&Service], other_domains: &[String]) -> Vec<&'static str> {
    let extra: Vec<Rule> = other_domains.iter().map(|d| Rule::block(d)).collect();
    AI_SITES
        .iter()
        .copied()
        .filter(|host| {
            services.iter().any(|s| s.blocks_host(host)) || domains::is_blocked(host, &extra)
        })
        .collect()
}

#[cfg(test)]
#[path = "services_tests.rs"]
mod tests;
