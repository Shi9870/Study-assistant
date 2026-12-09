//! Focus profiles: timer lengths, which services from the service library to
//! block during focus, extra domains (browser only) and the AI-wait content,
//! stored in the local database. Two built-in templates ("讀書", "寫程式")
//! are seeded on first run; they can be edited, not deleted.
//!
//! Lists are only stored and validated here; blocking reads them when a
//! focus session starts.

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domains;
use crate::services::{self, Service};
use crate::storage::{Db, StorageError};
use crate::timer::TimerConfig;

/// What the AI-wait tab shows.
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
    /// Ids from the service library.
    pub blocked_services: Vec<i64>,
    /// Extra blocked domains, browser only.
    pub other_domains: Vec<String>,
    pub ai_wait: AiWait,
    /// "Always allow" entries from before the service library that did not
    /// match a built-in service. Shown in the editor until the user removes
    /// them; they no longer have any effect.
    pub review_allow: Vec<String>,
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
    /// A ticked service no longer exists (deleted in the meantime).
    UnknownService {
        id: i64,
    },
    NameTaken,
    NotFound,
    BuiltinUndeletable,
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

/// `youtube` is the id of the YouTube service, if the library still has it.
pub fn builtin_templates(youtube: Option<i64>) -> Vec<Profile> {
    let study = ProfileData {
        blocked_services: youtube.into_iter().collect(),
        ai_wait: AiWait::Predict,
        ..ProfileData::default()
    };
    let coding = ProfileData {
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

/// See [`crate::domains::normalize`].
pub fn normalize_domain(input: &str) -> Option<String> {
    domains::normalize(input).ok()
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

/// Validates and normalizes a profile before it is stored. Whether the
/// ticked services exist is checked by [`save`].
pub fn validate(mut p: Profile) -> Result<Profile> {
    p.name = p.name.trim().to_string();
    if p.name.is_empty() || p.name.chars().count() > 30 {
        return Err(ProfileError::InvalidName);
    }
    p.data
        .timer
        .validate()
        .map_err(|_| ProfileError::InvalidTimer)?;
    p.data.other_domains = normalize_list(&p.data.other_domains)?;
    let mut seen = Vec::new();
    p.data.blocked_services.retain(|id| {
        let new = !seen.contains(id);
        seen.push(*id);
        new
    });
    Ok(p)
}

fn service_ids(c: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut stmt = c.prepare("SELECT id FROM services")?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    rows.collect()
}

/// Inserts the built-in templates if there are no profiles yet.
pub fn seed_builtins(db: &Db) -> Result<()> {
    let (empty, youtube) = db.with(|c| {
        let empty = c.query_row("SELECT COUNT(*) FROM profiles", [], |r| r.get::<_, i64>(0))? == 0;
        let youtube = c
            .query_row(
                "SELECT id FROM services WHERE template_key = 'youtube'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok((empty, youtube))
    })?;
    if empty {
        for p in builtin_templates(youtube) {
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
    let known = db.with(|c| Ok(service_ids(c)?))?;
    if let Some(&id) = p
        .data
        .blocked_services
        .iter()
        .find(|id| !known.contains(id))
    {
        return Err(ProfileError::UnknownService { id });
    }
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

/// Rewrites every profile's JSON with `f`; used by migrations and by
/// service deletion (inside the caller's transaction).
fn rewrite_all(c: &Connection, mut f: impl FnMut(&str) -> Option<String>) -> rusqlite::Result<()> {
    let rows: Vec<(i64, String)> = {
        let mut stmt = c.prepare("SELECT id, data FROM profiles")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, data) in rows {
        if let Some(new) = f(&data) {
            c.execute(
                "UPDATE profiles SET data = ?1 WHERE id = ?2",
                params![new, id],
            )?;
        }
    }
    Ok(())
}

/// Unticks a deleted service in every profile.
pub fn forget_service(c: &Connection, service_id: i64) -> rusqlite::Result<()> {
    rewrite_all(c, |data| {
        let mut d: ProfileData = serde_json::from_str(data).ok()?;
        let before = d.blocked_services.len();
        d.blocked_services.retain(|&id| id != service_id);
        (d.blocked_services.len() != before)
            .then(|| serde_json::to_string(&d).expect("profile data serializes"))
    })
}

// ---- migration from the pre-service-library format ---------------------

/// Converts a profile body from before the service library (SPEC "資料遷移"):
/// - "封鎖的網站" (`siteBlock`) becomes "其他網域";
/// - an "一律允許的網站" (`siteAllow`) entry covered by a built-in service
///   is dropped, any other is kept for the user to review;
/// - the old program lists were never editable and are dropped.
pub fn convert_v1(old: &Value, templates: &[Service]) -> ProfileData {
    let strings = |key: &str| -> Vec<String> {
        old.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };
    let field = |key: &str| old.get(key).cloned().unwrap_or(Value::Null);
    let mut other_domains: Vec<String> = Vec::new();
    for d in strings("siteBlock")
        .iter()
        .filter_map(|d| normalize_domain(d))
    {
        if !other_domains.contains(&d) {
            other_domains.push(d);
        }
    }
    let builtin = |d: &str| {
        templates
            .iter()
            .any(|t| t.domains.iter().any(|td| domains::covers(td, d)))
    };
    let mut review_allow: Vec<String> = Vec::new();
    for d in strings("siteAllow")
        .iter()
        .filter_map(|d| normalize_domain(d))
    {
        if !builtin(&d) && !review_allow.contains(&d) {
            review_allow.push(d);
        }
    }
    ProfileData {
        timer: serde_json::from_value(field("timer")).unwrap_or_default(),
        blocked_services: vec![],
        other_domains,
        ai_wait: serde_json::from_value(field("aiWait")).unwrap_or_default(),
        review_allow,
    }
}

/// Schema v4: profiles move to the service-library format.
pub fn migrate_v4(tx: &Transaction) -> rusqlite::Result<()> {
    let templates = services::builtin_templates();
    rewrite_all(tx, |data| {
        let old: Value = serde_json::from_str(data).unwrap_or(Value::Null);
        let new = convert_v1(&old, &templates);
        Some(serde_json::to_string(&new).expect("profile data serializes"))
    })
}

#[cfg(test)]
#[path = "profiles_tests.rs"]
mod tests;
