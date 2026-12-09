//! F2 focus profiles: timer lengths, site/app block and allow lists, and the
//! AI-wait content, stored in the local database. Two built-in templates
//! ("讀書", "寫程式") are seeded on first run; they can be edited, not deleted.
//!
//! Lists are only stored and validated here. Enforcement is F3 (apps) and
//! F4 (sites), which read the lists when a focus session starts.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::storage::{Db, StorageError};
use crate::timer::TimerConfig;

/// A program rule. F3 matches by executable path plus code-signing publisher,
/// not just by name; `path` and `publisher` are filled in when F3 lands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppRule {
    pub name: String,
    pub exe: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
}

/// What the AI-wait tab shows (F5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiWait {
    /// Write down what you expect the AI to answer.
    Predict,
    ReviewCards,
    #[default]
    Countdown,
}

/// Stored as JSON in `profiles.data`; `#[serde(default)]` keeps older rows
/// readable when fields are added later.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProfileData {
    pub timer: TimerConfig,
    pub site_block: Vec<String>,
    pub site_allow: Vec<String>,
    pub app_block: Vec<AppRule>,
    pub app_allow: Vec<AppRule>,
    pub ai_wait: AiWait,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    /// `None` when creating a new profile.
    pub id: Option<i64>,
    pub name: String,
    #[serde(default)]
    pub builtin: bool,
    #[serde(flatten)]
    pub data: ProfileData,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProfileError {
    InvalidName,
    InvalidTimer,
    InvalidDomain {
        value: String,
    },
    BlockedAndAllowed {
        domain: String,
    },
    NameTaken,
    NotFound,
    BuiltinUndeletable,
    /// The active profile cannot be deleted; switch to another one first.
    InUse,
    /// Profiles cannot be switched while focus is running or paused.
    Locked,
    Storage {
        message: String,
    },
}

impl From<StorageError> for ProfileError {
    fn from(e: StorageError) -> Self {
        Self::Storage {
            message: e.to_string(),
        }
    }
}

impl From<rusqlite::Error> for ProfileError {
    fn from(e: rusqlite::Error) -> Self {
        StorageError::from(e).into()
    }
}

pub type Result<T> = std::result::Result<T, ProfileError>;

fn spotify() -> AppRule {
    AppRule {
        name: "Spotify".into(),
        exe: "Spotify.exe".into(),
        path: None,
        publisher: None,
    }
}

pub fn builtin_templates() -> Vec<Profile> {
    let study = ProfileData {
        site_block: vec!["youtube.com".into()],
        site_allow: vec!["open.spotify.com".into()],
        app_allow: vec![spotify()],
        ai_wait: AiWait::Predict,
        ..ProfileData::default()
    };
    let coding = ProfileData {
        site_allow: vec!["open.spotify.com".into()],
        app_allow: vec![spotify()],
        ai_wait: AiWait::Countdown,
        ..ProfileData::default()
    };
    vec![
        Profile {
            id: None,
            name: "讀書".into(),
            builtin: true,
            data: study,
        },
        Profile {
            id: None,
            name: "寫程式".into(),
            builtin: true,
            data: coding,
        },
    ]
}

/// `"https://www.YouTube.com/watch?v=1"` -> `"youtube.com"`. Rejects anything
/// that is not a plain host name with at least two labels.
pub fn normalize_domain(input: &str) -> Option<String> {
    let mut s = input.trim().to_ascii_lowercase();
    for scheme in ["https://", "http://"] {
        if let Some(rest) = s.strip_prefix(scheme) {
            s = rest.to_string();
        }
    }
    let host = s.split(['/', '?', '#']).next()?.trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host);
    let labels: Vec<&str> = host.split('.').collect();
    let label_ok = |l: &&str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let tld_ok = labels
        .last()
        .is_some_and(|t| t.len() >= 2 && t.bytes().all(|b| b.is_ascii_lowercase()));
    (labels.len() >= 2 && host.len() <= 253 && labels.iter().all(label_ok) && tld_ok)
        .then(|| host.to_string())
}

fn normalize_list(list: &[String]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for raw in list.iter().filter(|s| !s.trim().is_empty()) {
        let d = normalize_domain(raw)
            .ok_or_else(|| ProfileError::InvalidDomain { value: raw.clone() })?;
        if !out.contains(&d) {
            out.push(d);
        }
    }
    Ok(out)
}

/// Validates and normalizes a profile before it is stored.
pub fn validate(mut p: Profile) -> Result<Profile> {
    p.name = p.name.trim().to_string();
    if p.name.is_empty() || p.name.chars().count() > 30 {
        return Err(ProfileError::InvalidName);
    }
    p.data
        .timer
        .validate()
        .map_err(|_| ProfileError::InvalidTimer)?;
    p.data.site_block = normalize_list(&p.data.site_block)?;
    p.data.site_allow = normalize_list(&p.data.site_allow)?;
    if let Some(d) = p
        .data
        .site_block
        .iter()
        .find(|d| p.data.site_allow.contains(d))
    {
        return Err(ProfileError::BlockedAndAllowed { domain: d.clone() });
    }
    Ok(p)
}

/// Inserts the built-in templates if there are no profiles yet.
pub fn seed_builtins(db: &Db) -> Result<()> {
    let empty = db.with(|c| {
        Ok(c.query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get::<_, i64>(0))? == 0)
    })?;
    if empty {
        for p in builtin_templates() {
            save(db, p)?;
        }
    }
    Ok(())
}

fn row_to_profile(id: i64, name: String, builtin: bool, data: String) -> Profile {
    // A row that no longer parses falls back to defaults rather than failing the whole list.
    let data = serde_json::from_str(&data).unwrap_or_default();
    Profile {
        id: Some(id),
        name,
        builtin,
        data,
    }
}

pub fn list(db: &Db) -> Result<Vec<Profile>> {
    Ok(db.with(|c| {
        let mut stmt =
            c.prepare("SELECT id, name, builtin, data FROM profiles ORDER BY builtin DESC, id")?;
        let rows = stmt.query_map([], |r| {
            Ok(row_to_profile(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?)
}

pub fn get(db: &Db, id: i64) -> Result<Profile> {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT id, name, builtin, data FROM profiles WHERE id = ?1",
            [id],
            |r| Ok(row_to_profile(r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?)
    })?
    .ok_or(ProfileError::NotFound)
}

/// Creates (`id: None`) or updates a profile; returns its id.
pub fn save(db: &Db, p: Profile) -> Result<i64> {
    let p = validate(p)?;
    let data = serde_json::to_string(&p.data).expect("profile data serializes");
    let result = db.with(|c| {
        Ok(match p.id {
            None => {
                c.execute(
                    "INSERT INTO profiles (name, builtin, data) VALUES (?1, ?2, ?3)",
                    params![p.name, p.builtin, data],
                )?;
                Some(c.last_insert_rowid())
            }
            Some(id) => {
                let n = c.execute(
                    "UPDATE profiles SET name = ?1, data = ?2 WHERE id = ?3",
                    params![p.name, data, id],
                )?;
                (n == 1).then_some(id)
            }
        })
    });
    match result {
        Ok(Some(id)) => Ok(id),
        Ok(None) => Err(ProfileError::NotFound),
        Err(StorageError::Sqlite(rusqlite::Error::SqliteFailure(e, _)))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Err(ProfileError::NameTaken)
        }
        Err(e) => Err(e.into()),
    }
}

pub fn delete(db: &Db, id: i64) -> Result<()> {
    if get(db, id)?.builtin {
        return Err(ProfileError::BuiltinUndeletable);
    }
    db.with(|c| Ok(c.execute("DELETE FROM profiles WHERE id = ?1", [id])?))?;
    Ok(())
}

#[cfg(test)]
#[path = "profiles_tests.rs"]
mod tests;
