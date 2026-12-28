//! IPC commands for F2 profiles, and the glue between the active profile and
//! the timer. The active profile's id is kept in the settings table.
//!
//! Switching profiles is only allowed when no focus session is running or
//! paused, so switching cannot be used to dodge the blocking friction. Edits
//! to the active profile's timer apply from the next phase (timer semantics).

use serde::Serialize;
use tauri::State;

use crate::AppTimer;
use crate::profiles::{self, Profile, ProfileError};
use crate::service_store;
use crate::services::{self, Service};
use crate::storage::Db;
use crate::timer::State as TimerState;

pub(crate) const ACTIVE_KEY: &str = "active_profile_id";

/// The active profile, falling back to the first one if the stored id is
/// missing or was deleted.
pub fn active(db: &Db) -> profiles::Result<Profile> {
    let stored = db
        .get_setting(ACTIVE_KEY)?
        .and_then(|v| v.parse::<i64>().ok());
    if let Some(p) = stored.and_then(|id| profiles::get(db, id).ok()) {
        return Ok(p);
    }
    profiles::list(db)?
        .into_iter()
        .next()
        .ok_or(ProfileError::NotFound)
}

pub(crate) fn timer_is_idle(timer: &AppTimer) -> bool {
    let t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    matches!(t.state(), TimerState::Idle | TimerState::AwaitingStart)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileList {
    profiles: Vec<Profile>,
    active_id: Option<i64>,
}

#[tauri::command]
pub fn profiles_list(db: State<Db>) -> Result<ProfileList, ProfileError> {
    Ok(ProfileList {
        profiles: profiles::list(&db)?,
        active_id: active(&db)?.id,
    })
}

#[tauri::command]
pub fn profile_select(
    db: State<Db>,
    timer: State<AppTimer>,
    id: i64,
) -> Result<Profile, ProfileError> {
    if !timer_is_idle(&timer) {
        return Err(ProfileError::Locked);
    }
    let p = profiles::get(&db, id)?;
    db.set_setting(ACTIVE_KEY, &id.to_string())?;
    let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
    t.set_config(p.data.timer.clone())
        .map_err(|_| ProfileError::InvalidTimer)?;
    Ok(p)
}

/// Creates or updates a profile. Saving the active profile updates the timer
/// lengths from the next phase on.
#[tauri::command]
pub fn profile_save(
    db: State<Db>,
    timer: State<AppTimer>,
    profile: Profile,
) -> Result<Profile, ProfileError> {
    let id = profiles::save(&db, profile)?;
    let saved = profiles::get(&db, id)?;
    if active(&db)?.id == Some(id) {
        let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
        t.set_config(saved.data.timer.clone())
            .map_err(|_| ProfileError::InvalidTimer)?;
    }
    Ok(saved)
}

/// AI-wait sites the editor's current selection would block. Only a
/// warning: saving is still allowed. Lines that are not valid domains yet
/// are skipped (saving reports them).
pub fn ai_warning(
    library: &[Service],
    blocked_services: &[i64],
    other_domains: &[String],
) -> Vec<&'static str> {
    let ticked: Vec<&Service> = library
        .iter()
        .filter(|s| s.id.is_some_and(|id| blocked_services.contains(&id)))
        .collect();
    let others: Vec<String> = other_domains
        .iter()
        .filter_map(|d| profiles::normalize_domain(d))
        .collect();
    services::blocked_ai_sites(&ticked, &others)
}

#[tauri::command]
pub fn profile_ai_warning(
    db: State<Db>,
    blocked_services: Vec<i64>,
    other_domains: Vec<String>,
) -> Result<Vec<&'static str>, ProfileError> {
    let library = service_store::list(&db).map_err(|e| ProfileError::Storage {
        message: format!("{e:?}"),
    })?;
    Ok(ai_warning(&library, &blocked_services, &other_domains))
}

/// Deletes a custom profile. Deleting the active one switches to the first
/// built-in first (only allowed when no focus is running, like switching).
/// Returns the profile that is active afterwards.
#[tauri::command]
pub fn profile_delete(
    db: State<Db>,
    timer: State<AppTimer>,
    id: i64,
) -> Result<Profile, ProfileError> {
    if profiles::get(&db, id)?.builtin {
        return Err(ProfileError::BuiltinUndeletable);
    }
    if active(&db)?.id == Some(id) {
        if !timer_is_idle(&timer) {
            return Err(ProfileError::Locked);
        }
        let fallback = profiles::list(&db)?
            .into_iter()
            .find(|p| p.builtin)
            .ok_or(ProfileError::NotFound)?;
        db.set_setting(ACTIVE_KEY, &fallback.id.unwrap_or_default().to_string())?;
        let mut t = timer.0.lock().unwrap_or_else(|e| e.into_inner());
        t.set_config(fallback.data.timer.clone())
            .map_err(|_| ProfileError::InvalidTimer)?;
    }
    profiles::delete(&db, id)?;
    active(&db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Db {
        let db = Db::open_in_memory().unwrap();
        profiles::seed_builtins(&db).unwrap();
        db
    }

    #[test]
    fn active_defaults_to_first_profile_and_survives_deletion() {
        let db = db();
        assert_eq!(active(&db).unwrap().name, "讀書");
        let mut p = active(&db).unwrap();
        p.id = None;
        p.name = "考試".into();
        p.builtin = false;
        let id = profiles::save(&db, p).unwrap();
        db.set_setting(ACTIVE_KEY, &id.to_string()).unwrap();
        assert_eq!(active(&db).unwrap().name, "考試");
        profiles::delete(&db, id).unwrap();
        assert_eq!(active(&db).unwrap().name, "讀書");
    }

    #[test]
    fn ai_warning_covers_ticked_services_and_other_domains() {
        let db = db();
        let mut library = service_store::list(&db).unwrap();
        let google = Service {
            id: Some(999),
            name: "Google".into(),
            template_key: None,
            kind: crate::services::ServiceKind::Both,
            apps: vec![],
            domains: vec!["google.com".into()],
            exceptions: vec![],
            hours: Default::default(),
        };
        library.push(google);
        let yt = library[0].id.unwrap();
        assert!(ai_warning(&library, &[yt], &[]).is_empty());
        assert_eq!(ai_warning(&library, &[yt, 999], &[]), ["gemini.google.com"]);
        let typed = vec!["https://claude.ai/new".to_string(), "not valid".into()];
        assert_eq!(ai_warning(&library, &[], &typed), ["claude.ai"]);
    }
}
