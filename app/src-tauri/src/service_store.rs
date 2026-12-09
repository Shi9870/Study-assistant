//! Storage and IPC commands for the service library.
//!
//! The built-in templates are seeded once, by the v3 migration, so a template
//! the user deletes stays deleted. Editing is refused while focus is running
//! or paused, so loosening a service cannot be used to dodge blocking.

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::AppTimer;
use crate::service_pending::{self, Entry, Outcome};
use crate::services::{self, AppMatcher, OpenHours, Service, ServiceError, ServiceKind};
use crate::storage::{Db, StorageError};

type Result<T> = std::result::Result<T, ServiceError>;

/// Everything but id, name and template key, stored as JSON so fields can be
/// added later without a migration.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Body {
    /// Missing in rows saved before kinds existed: inferred on read.
    kind: Option<ServiceKind>,
    apps: Vec<AppMatcher>,
    domains: Vec<String>,
    exceptions: Vec<String>,
    hours: OpenHours,
}

fn body_json(s: &Service) -> String {
    let body = Body {
        kind: Some(s.kind),
        apps: s.apps.clone(),
        domains: s.domains.clone(),
        exceptions: s.exceptions.clone(),
        hours: s.hours.clone(),
    };
    serde_json::to_string(&body).expect("service body serializes")
}

fn from_row(r: &rusqlite::Row) -> rusqlite::Result<Service> {
    let data: String = r.get(3)?;
    // A row that no longer parses keeps its name but loses its lists rather
    // than failing the whole library.
    let body: Body = serde_json::from_str(&data).unwrap_or_default();
    Ok(Service {
        id: Some(r.get(0)?),
        name: r.get(1)?,
        template_key: r.get(2)?,
        kind: body
            .kind
            .unwrap_or_else(|| ServiceKind::infer(&body.apps, &body.domains)),
        apps: body.apps,
        domains: body.domains,
        exceptions: body.exceptions,
        hours: body.hours,
    })
}

/// Schema v3: the services table plus the built-in templates.
pub fn migrate_v3(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "CREATE TABLE services (
             id           INTEGER PRIMARY KEY,
             name         TEXT NOT NULL UNIQUE,
             template_key TEXT,
             data         TEXT NOT NULL
         );",
    )?;
    for s in services::builtin_templates() {
        tx.execute(
            "INSERT INTO services (name, template_key, data) VALUES (?1, ?2, ?3)",
            params![s.name, s.template_key, body_json(&s)],
        )?;
    }
    Ok(())
}

/// The Windows folder, whose programs can never be restricted.
pub fn windows_dir() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into())
}

pub fn list(db: &Db) -> Result<Vec<Service>> {
    Ok(db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT id, name, template_key, data FROM services
             ORDER BY template_key IS NULL, id",
        )?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?)
}

pub fn get(db: &Db, id: i64) -> Result<Service> {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT id, name, template_key, data FROM services WHERE id = ?1",
            [id],
            from_row,
        )
        .optional()?)
    })?
    .ok_or(ServiceError::NotFound)
}

/// Creates (`id: None`) or updates a service; returns its id. The template
/// key cannot be changed from the UI: a new service never has one, and an
/// update keeps the stored one.
pub fn save(db: &Db, s: Service, windows_dir: &str) -> Result<i64> {
    let s = services::validate(s, windows_dir)?;
    let data = body_json(&s);
    let result = db.with(|c| {
        Ok(match s.id {
            None => {
                c.execute(
                    "INSERT INTO services (name, data) VALUES (?1, ?2)",
                    params![s.name, data],
                )?;
                Some(c.last_insert_rowid())
            }
            Some(id) => {
                let n = c.execute(
                    "UPDATE services SET name = ?1, data = ?2 WHERE id = ?3",
                    params![s.name, data, id],
                )?;
                (n == 1).then_some(id)
            }
        })
    });
    match result {
        Ok(Some(id)) => Ok(id),
        Ok(None) => Err(ServiceError::NotFound),
        Err(StorageError::Sqlite(rusqlite::Error::SqliteFailure(e, _)))
            if e.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Err(ServiceError::NameTaken)
        }
        Err(e) => Err(e.into()),
    }
}

/// Deletes a service and unticks it in every profile, in one transaction.
pub fn delete(db: &Db, id: i64) -> Result<()> {
    let n = db.with(|c| {
        let tx = c.transaction()?;
        let n = tx.execute("DELETE FROM services WHERE id = ?1", [id])?;
        crate::profiles::forget_service(&tx, id)?;
        tx.commit()?;
        Ok(n)
    })?;
    if n == 0 {
        return Err(ServiceError::NotFound);
    }
    Ok(())
}

/// The built-in contents of a template-based service ("還原預設"), with its
/// id; saved like any other edit.
pub fn template_of(db: &Db, id: i64) -> Result<Service> {
    services::restore_default(&get(db, id)?).ok_or(ServiceError::NoTemplate)
}

// ---- IPC ---------------------------------------------------------------
// Edits go through `service_pending`, so loosening a time-limited service
// waits until tomorrow.

fn ensure_unlocked(timer: &AppTimer) -> Result<()> {
    if crate::profile_commands::timer_is_idle(timer) {
        Ok(())
    } else {
        Err(ServiceError::Locked)
    }
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

#[tauri::command]
pub fn services_list(db: State<Db>) -> Result<Vec<Entry>> {
    service_pending::apply_due(&db, &windows_dir(), today())?;
    service_pending::entries(&db)
}

#[tauri::command]
pub fn service_save(db: State<Db>, timer: State<AppTimer>, service: Service) -> Result<Outcome> {
    ensure_unlocked(&timer)?;
    service_pending::edit(&db, service, &windows_dir(), today())
}

#[tauri::command]
pub fn service_delete(db: State<Db>, timer: State<AppTimer>, id: i64) -> Result<Outcome> {
    ensure_unlocked(&timer)?;
    service_pending::remove(&db, id, today())
}

#[tauri::command]
pub fn service_restore(db: State<Db>, timer: State<AppTimer>, id: i64) -> Result<Outcome> {
    ensure_unlocked(&timer)?;
    let template = template_of(&db, id)?;
    service_pending::edit(&db, template, &windows_dir(), today())
}

/// Cancelling only keeps things as strict as they are, so it is always allowed.
#[tauri::command]
pub fn service_cancel_pending(db: State<Db>, id: i64) -> Result<()> {
    service_pending::cancel(&db, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: &str = r"C:\Windows";

    fn db() -> Db {
        Db::open_in_memory().unwrap()
    }

    fn by_key(db: &Db, key: &str) -> Service {
        list(db)
            .unwrap()
            .into_iter()
            .find(|s| s.template_key.as_deref() == Some(key))
            .unwrap()
    }

    #[test]
    fn migration_seeds_every_template_in_order() {
        let db = db();
        let stored: Vec<Service> = list(&db)
            .unwrap()
            .into_iter()
            .map(|s| Service { id: None, ..s })
            .collect();
        assert_eq!(stored, services::builtin_templates());
    }

    #[test]
    fn create_update_and_delete_a_custom_service() {
        let db = db();
        let new = Service {
            id: None,
            name: "Minecraft".into(),
            template_key: Some("youtube".into()), // ignored for new services
            kind: ServiceKind::Both,
            apps: vec![AppMatcher::Win32 {
                exe: "Minecraft.exe".into(),
                path: None,
                publisher: Some("Mojang".into()),
            }],
            domains: vec!["https://www.minecraft.net/".into()],
            exceptions: vec![],
            hours: OpenHours::default(),
        };
        let id = save(&db, new, WIN).unwrap();
        let saved = get(&db, id).unwrap();
        assert_eq!(saved.template_key, None);
        assert_eq!(saved.domains, vec!["minecraft.net"]);
        assert_eq!(list(&db).unwrap().last().unwrap().id, Some(id));

        let renamed = Service {
            name: "創世神".into(),
            ..saved
        };
        save(&db, renamed, WIN).unwrap();
        assert_eq!(get(&db, id).unwrap().name, "創世神");

        delete(&db, id).unwrap();
        assert_eq!(get(&db, id), Err(ServiceError::NotFound));
        assert_eq!(delete(&db, id), Err(ServiceError::NotFound));
    }

    #[test]
    fn names_are_unique() {
        let db = db();
        let dup = Service {
            id: None,
            ..by_key(&db, "steam")
        };
        assert_eq!(save(&db, dup, WIN), Err(ServiceError::NameTaken));
    }

    #[test]
    fn updates_keep_the_template_key_and_restore_undoes_edits() {
        let db = db();
        let yt = by_key(&db, "youtube");
        let edited = Service {
            template_key: None,
            kind: crate::services::ServiceKind::Both,
            domains: vec!["youtube.com".into()],
            exceptions: vec!["music.youtube.com".into()],
            ..yt.clone()
        };
        save(&db, edited, WIN).unwrap();
        let stored = get(&db, yt.id.unwrap()).unwrap();
        assert_eq!(stored.template_key.as_deref(), Some("youtube"));
        assert_eq!(stored.exceptions, vec!["music.youtube.com"]);

        assert_eq!(template_of(&db, yt.id.unwrap()).unwrap(), yt);
    }

    #[test]
    fn restore_needs_a_template() {
        let db = db();
        let custom = Service {
            id: None,
            name: "自訂".into(),
            template_key: None,
            kind: crate::services::ServiceKind::Both,
            apps: vec![],
            domains: vec!["example.com".into()],
            exceptions: vec![],
            hours: OpenHours::default(),
        };
        let id = save(&db, custom, WIN).unwrap();
        assert_eq!(template_of(&db, id), Err(ServiceError::NoTemplate));
    }

    #[test]
    fn invalid_services_are_not_stored() {
        let db = db();
        let bad = Service {
            apps: vec![AppMatcher::Win32 {
                exe: "explorer.exe".into(),
                path: None,
                publisher: Some("Microsoft Windows".into()),
            }],
            ..by_key(&db, "steam")
        };
        assert!(matches!(
            save(&db, bad, WIN),
            Err(ServiceError::ProtectedApp { .. })
        ));
        assert_eq!(by_key(&db, "steam").apps.len(), 1);
    }

    #[test]
    fn deleting_a_service_unticks_it_in_profiles() {
        let db = db();
        crate::profiles::seed_builtins(&db).unwrap();
        let study = || {
            crate::profiles::list(&db)
                .unwrap()
                .into_iter()
                .find(|p| p.name == "讀書")
                .unwrap()
        };
        let yt = by_key(&db, "youtube").id.unwrap();
        assert_eq!(study().data.blocked_services, vec![yt]);
        delete(&db, yt).unwrap();
        assert!(study().data.blocked_services.is_empty());
    }

    #[test]
    fn rows_saved_before_kinds_existed_get_an_inferred_kind() {
        let db = db();
        db.with(|c| {
            c.execute(
                "INSERT INTO services (name, data) VALUES ('舊', '{\"domains\":[\"a.com\"]}')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
        let old = list(&db)
            .unwrap()
            .into_iter()
            .find(|s| s.name == "舊")
            .unwrap();
        assert_eq!(old.kind, ServiceKind::Web);
    }

    #[test]
    fn a_deleted_template_is_not_seeded_again() {
        let dir = std::env::temp_dir().join(format!("sa-svc-{}", std::process::id()));
        let path = dir.join("svc.db");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let db = Db::open(&path).unwrap();
            let id = by_key(&db, "discord").id.unwrap();
            delete(&db, id).unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert!(list(&db).unwrap().iter().all(|s| s.name != "Discord"));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
