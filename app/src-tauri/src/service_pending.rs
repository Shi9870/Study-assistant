//! Edits to time-limited services that wait until tomorrow (SPEC "開放時段
//! 規則"). One pending change per service; the latest edit replaces it. A
//! stricter edit applies at once and drops any pending one, since it is
//! what the user wants now.
//!
//! The editor shows the pending version, so the user continues from their
//! last edit; saving is always compared with the version in force.

use chrono::NaiveDate;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use crate::loosening::{delete_waits, edit_waits};
use crate::service_store::{self, get};
use crate::services::{self, Service, ServiceError};
use crate::storage::Db;

type Result<T> = std::result::Result<T, ServiceError>;

/// Schema v5.
pub const MIGRATION_V5: &str = "CREATE TABLE service_pending (
     service_id INTEGER PRIMARY KEY REFERENCES services (id) ON DELETE CASCADE,
     from_date  TEXT NOT NULL,
     service    TEXT
 );";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    /// Local date (`YYYY-MM-DD`) the change takes effect.
    pub from: String,
    /// The new version, or `None` if the service is to be deleted.
    pub service: Option<Service>,
}

/// A service as it is now, plus its waiting change.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(flatten)]
    pub service: Service,
    pub pending: Option<Pending>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Outcome {
    /// In force now; `None` after a delete.
    Applied { service: Option<Service> },
    /// Takes effect on this local date.
    Scheduled { from: String },
}

fn tomorrow(today: NaiveDate) -> String {
    today.succ_opt().unwrap_or(today).to_string()
}

pub fn pending(db: &Db, id: i64) -> Result<Option<Pending>> {
    let row: Option<(String, Option<String>)> = db.with(|c| {
        Ok(c.query_row(
            "SELECT from_date, service FROM service_pending WHERE service_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
    })?;
    Ok(row.map(|(from, json)| Pending {
        from,
        service: json.and_then(|j| serde_json::from_str(&j).ok()),
    }))
}

fn set_pending(db: &Db, id: i64, from: &str, s: Option<&Service>) -> Result<()> {
    let json = s.map(|s| serde_json::to_string(s).expect("service serializes"));
    db.with(|c| {
        c.execute(
            "INSERT INTO service_pending (service_id, from_date, service) VALUES (?1, ?2, ?3)
             ON CONFLICT (service_id) DO UPDATE
             SET from_date = excluded.from_date, service = excluded.service",
            params![id, from, json],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// Drops a waiting change ("取消").
pub fn cancel(db: &Db, id: i64) -> Result<()> {
    db.with(|c| Ok(c.execute("DELETE FROM service_pending WHERE service_id = ?1", [id])?))?;
    Ok(())
}

pub fn entries(db: &Db) -> Result<Vec<Entry>> {
    service_store::list(db)?
        .into_iter()
        .map(|service| {
            let pending = pending(db, service.id.unwrap_or_default())?;
            Ok(Entry { service, pending })
        })
        .collect()
}

fn name_used_elsewhere(db: &Db, name: &str, id: i64) -> Result<bool> {
    Ok(db.with(|c| {
        Ok(c.query_row(
            "SELECT COUNT(*) FROM services WHERE name = ?1 AND id != ?2",
            params![name, id],
            |r| r.get::<_, i64>(0),
        )? > 0)
    })?)
}

/// Saves an edit: at once, or from tomorrow if it loosens a time-limited
/// service.
pub fn edit(db: &Db, s: Service, windows_dir: &str, today: NaiveDate) -> Result<Outcome> {
    let s = services::validate(s, windows_dir)?;
    let Some(id) = s.id else {
        let id = service_store::save(db, s, windows_dir)?;
        return Ok(Outcome::Applied {
            service: Some(get(db, id)?),
        });
    };
    let current = get(db, id)?;
    if edit_waits(&current, &s) {
        if name_used_elsewhere(db, &s.name, id)? {
            return Err(ServiceError::NameTaken);
        }
        let s = Service {
            template_key: current.template_key,
            ..s
        };
        let from = tomorrow(today);
        set_pending(db, id, &from, Some(&s))?;
        return Ok(Outcome::Scheduled { from });
    }
    service_store::save(db, s, windows_dir)?;
    cancel(db, id)?;
    Ok(Outcome::Applied {
        service: Some(get(db, id)?),
    })
}

/// Deletes a service: at once, or from tomorrow if it is time-limited.
pub fn remove(db: &Db, id: i64, today: NaiveDate) -> Result<Outcome> {
    if delete_waits(&get(db, id)?) {
        let from = tomorrow(today);
        set_pending(db, id, &from, None)?;
        return Ok(Outcome::Scheduled { from });
    }
    service_store::delete(db, id)?;
    Ok(Outcome::Applied { service: None })
}

/// Applies every change whose date has come. A pending rename that now
/// clashes keeps the old name; a change that no longer validates is dropped.
pub fn apply_due(db: &Db, windows_dir: &str, today: NaiveDate) -> Result<()> {
    let due: Vec<i64> = db.with(|c| {
        let mut stmt = c.prepare("SELECT service_id FROM service_pending WHERE from_date <= ?1")?;
        let rows = stmt.query_map([today.to_string()], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?;
    for id in due {
        match pending(db, id)?.and_then(|p| p.service) {
            None => match service_store::delete(db, id) {
                Ok(()) | Err(ServiceError::NotFound) => {}
                Err(e) => return Err(e),
            },
            Some(s) => {
                if let Err(ServiceError::NameTaken) =
                    service_store::save(db, s.clone(), windows_dir)
                {
                    let name = get(db, id)?.name;
                    let _ = service_store::save(db, Service { name, ..s }, windows_dir);
                }
            }
        }
        cancel(db, id)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "service_pending_tests.rs"]
mod tests;
