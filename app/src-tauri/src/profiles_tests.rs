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
fn study_template_blocks_youtube_and_allows_spotify() {
    let study = list(&db())
        .unwrap()
        .into_iter()
        .find(|p| p.name == "讀書")
        .unwrap();
    assert_eq!(study.data.site_block, ["youtube.com"]);
    assert_eq!(study.data.site_allow, ["open.spotify.com"]);
    assert_eq!(study.data.app_allow[0].exe, "Spotify.exe");
    assert_eq!(study.data.timer.focus_ms, 50 * 60 * 1000);
}

#[test]
fn normalizes_domains() {
    assert_eq!(
        normalize_domain("https://www.YouTube.com/watch?v=1").as_deref(),
        Some("youtube.com")
    );
    assert_eq!(
        normalize_domain(" m.youtube.com ").as_deref(),
        Some("m.youtube.com")
    );
    assert_eq!(
        normalize_domain("example.com.").as_deref(),
        Some("example.com")
    );
    for bad in [
        "",
        "localhost",
        "exa mple.com",
        "-bad.com",
        "a.b.c1",
        "javascript:alert(1)",
        "*.com",
    ] {
        assert_eq!(normalize_domain(bad), None, "{bad:?} should be rejected");
    }
}

#[test]
fn save_normalizes_and_dedupes_lists() {
    let db = db();
    let mut p = custom("考試");
    p.data.site_block = vec![
        "YouTube.com".into(),
        "https://youtube.com/".into(),
        "  ".into(),
    ];
    let id = save(&db, p).unwrap();
    assert_eq!(get(&db, id).unwrap().data.site_block, ["youtube.com"]);
}

#[test]
fn rejects_invalid_input() {
    let db = db();
    assert_eq!(save(&db, custom("  ")), Err(ProfileError::InvalidName));
    let mut p = custom("x");
    p.data.site_block = vec!["not a domain".into()];
    assert!(matches!(
        save(&db, p),
        Err(ProfileError::InvalidDomain { .. })
    ));
    let mut p = custom("x");
    p.data.site_block = vec!["a.com".into()];
    p.data.site_allow = vec!["www.a.com".into()];
    assert_eq!(
        save(&db, p),
        Err(ProfileError::BlockedAndAllowed {
            domain: "a.com".into()
        })
    );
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
    study.data.site_block.push("twitch.tv".into());
    save(&db, study).unwrap();
    assert!(
        get(&db, id)
            .unwrap()
            .data
            .site_block
            .contains(&"twitch.tv".to_string())
    );
    assert_eq!(delete(&db, id), Err(ProfileError::BuiltinUndeletable));
}

#[test]
fn older_rows_missing_new_fields_still_load() {
    let db = db();
    db.with(|c| {
        c.execute("INSERT INTO profiles (name, builtin, data) VALUES ('舊', 0, '{\"siteBlock\":[\"a.com\"]}')", [])?;
        Ok(())
    })
    .unwrap();
    let old = list(&db)
        .unwrap()
        .into_iter()
        .find(|p| p.name == "舊")
        .unwrap();
    assert_eq!(old.data.site_block, ["a.com"]);
    assert_eq!(old.data.timer, TimerConfig::default());
}
