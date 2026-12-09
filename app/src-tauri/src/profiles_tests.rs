use super::*;

fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    seed_builtins(&db).unwrap();
    db
}

fn custom(name: &str) -> Profile {
    Profile {
        id: None,
        name: name.into(),
        builtin: false,
        data: ProfileData::default(),
    }
}

fn service_id(db: &Db, key: &str) -> i64 {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT id FROM services WHERE template_key = ?1",
            [key],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

#[test]
fn seeds_the_two_builtin_templates_once() {
    let db = db();
    seed_builtins(&db).unwrap(); // second run is a no-op
    let all = list(&db).unwrap();
    let names: Vec<_> = all.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["讀書", "寫程式"]);
    assert!(all.iter().all(|p| p.builtin));
}

#[test]
fn study_template_ticks_youtube() {
    let db = db();
    let study = list(&db).unwrap().remove(0);
    assert_eq!(study.data.blocked_services, [service_id(&db, "youtube")]);
    assert!(study.data.other_domains.is_empty());
    assert_eq!(study.data.ai_wait, AiWait::Predict);
    assert_eq!(study.data.timer.focus_ms, 50 * 60 * 1000);
}

#[test]
fn normalizes_domains() {
    assert_eq!(
        normalize_domain("https://www.YouTube.com/watch?v=1").as_deref(),
        Some("youtube.com")
    );
    for bad in [
        "",
        "localhost",
        "exa mple.com",
        "javascript:alert(1)",
        "*.com",
    ] {
        assert_eq!(normalize_domain(bad), None, "{bad:?} should be rejected");
    }
}

#[test]
fn save_normalizes_and_dedupes_lists() {
    let db = db();
    let steam = service_id(&db, "steam");
    let mut p = custom("考試");
    p.data.other_domains = vec!["Twitch.tv".into(), "https://twitch.tv/".into(), "  ".into()];
    p.data.blocked_services = vec![steam, steam];
    let id = save(&db, p).unwrap();
    let saved = get(&db, id).unwrap();
    assert_eq!(saved.data.other_domains, ["twitch.tv"]);
    assert_eq!(saved.data.blocked_services, [steam]);
}

#[test]
fn rejects_invalid_input() {
    let db = db();
    assert_eq!(save(&db, custom("  ")), Err(ProfileError::InvalidName));
    let mut p = custom("x");
    p.data.other_domains = vec!["not a domain".into()];
    assert!(matches!(
        save(&db, p),
        Err(ProfileError::InvalidDomain { .. })
    ));
    let mut p = custom("x");
    p.data.blocked_services = vec![9999];
    assert_eq!(save(&db, p), Err(ProfileError::UnknownService { id: 9999 }));
    let mut p = custom("x");
    p.data.timer.focus_ms = 0;
    assert_eq!(save(&db, p), Err(ProfileError::InvalidTimer));
}

#[test]
fn names_are_unique() {
    let db = db();
    assert_eq!(save(&db, custom("讀書")), Err(ProfileError::NameTaken));
}

#[test]
fn update_and_delete_custom_profile() {
    let db = db();
    let id = save(&db, custom("考試")).unwrap();
    let mut p = get(&db, id).unwrap();
    p.data.timer.focus_ms = 25 * 60 * 1000;
    save(&db, p).unwrap();
    assert_eq!(get(&db, id).unwrap().data.timer.focus_ms, 25 * 60 * 1000);
    delete(&db, id).unwrap();
    assert_eq!(get(&db, id), Err(ProfileError::NotFound));
}

#[test]
fn builtins_can_be_edited_but_not_deleted() {
    let db = db();
    let mut study = list(&db).unwrap().remove(0);
    let id = study.id.unwrap();
    study.data.other_domains.push("twitch.tv".into());
    save(&db, study).unwrap();
    assert_eq!(get(&db, id).unwrap().data.other_domains, ["twitch.tv"]);
    assert_eq!(delete(&db, id), Err(ProfileError::BuiltinUndeletable));
}

// ---- migration from the old format ----

fn old_profile(json: &str) -> Value {
    serde_json::from_str(json).unwrap()
}

#[test]
fn old_blocked_sites_become_other_domains() {
    let old = old_profile(
        r#"{"timer":{"focusMs":1500000,"shortBreakMs":300000,"longBreakMs":900000,
            "longBreakEvery":4,"autoStartFocus":true},
            "siteBlock":["youtube.com","twitch.tv"],"siteAllow":[],
            "appBlock":[{"name":"X","exe":"x.exe"}],"appAllow":[],"aiWait":"reviewCards"}"#,
    );
    let new = convert_v1(&old, &services::builtin_templates());
    assert_eq!(new.other_domains, ["youtube.com", "twitch.tv"]);
    assert!(new.blocked_services.is_empty());
    assert_eq!(new.timer.focus_ms, 1_500_000);
    assert!(new.timer.auto_start_focus);
    assert_eq!(new.ai_wait, AiWait::ReviewCards);
}

#[test]
fn old_allowed_sites_matching_a_builtin_service_are_dropped_others_kept_for_review() {
    let old = old_profile(
        r#"{"siteAllow":["open.spotify.com","music.youtube.com","notion.so","bad domain"]}"#,
    );
    let new = convert_v1(&old, &services::builtin_templates());
    assert_eq!(new.review_allow, ["notion.so"]);
}

#[test]
fn unreadable_old_data_falls_back_to_defaults() {
    let new = convert_v1(&Value::Null, &services::builtin_templates());
    assert_eq!(new, ProfileData::default());
}

#[test]
fn migration_rewrites_every_stored_profile() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute(
            "INSERT INTO profiles (name, builtin, data) VALUES
             ('讀書', 1, '{\"siteBlock\":[\"youtube.com\"],\"siteAllow\":[\"open.spotify.com\"],\"aiWait\":\"predict\"}'),
             ('舊', 0, 'not json')",
            [],
        )?;
        let tx = c.transaction()?;
        migrate_v4(&tx)?;
        tx.commit()?;
        Ok(())
    })
    .unwrap();
    let all = list(&db).unwrap();
    assert_eq!(all[0].data.other_domains, ["youtube.com"]);
    assert!(all[0].data.review_allow.is_empty());
    assert_eq!(all[0].data.ai_wait, AiWait::Predict);
    assert_eq!(all[1].data, ProfileData::default());
}
