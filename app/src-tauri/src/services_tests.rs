use super::*;

const WIN: &str = r"C:\Windows";

fn named(name: &str) -> Service {
    Service {
        id: None,
        name: name.into(),
        template_key: None,
        kind: crate::services::ServiceKind::Both,
        apps: vec![],
        domains: vec![],
        exceptions: vec![],
        hours: OpenHours::default(),
    }
}

#[test]
fn every_builtin_template_is_valid_and_unique() {
    let all = builtin_templates();
    let mut keys: Vec<_> = all.iter().map(|s| s.template_key.clone()).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), all.len());
    for s in all {
        let checked = validate(s.clone(), WIN).unwrap();
        assert_eq!(checked, s, "{} should already be normalized", s.name);
    }
}

#[test]
fn games_default_to_evenings_and_other_services_are_unrestricted() {
    for s in builtin_templates() {
        let game = matches!(s.template_key.as_deref(), Some("genshin" | "steam"));
        if game {
            assert_eq!(s.hours, evenings(), "{}", s.name);
        } else {
            assert_eq!(s.hours, OpenHours::default(), "{}", s.name);
        }
    }
}

#[test]
fn restore_default_brings_back_the_template_and_keeps_the_id() {
    let yt = builtin_templates().remove(0);
    let edited = Service {
        id: Some(7),
        name: "影片".into(),
        domains: vec!["example.com".into()],
        ..yt.clone()
    };
    let restored = restore_default(&edited).unwrap();
    assert_eq!(restored, Service { id: Some(7), ..yt });
    assert_eq!(restore_default(&named("自訂")), None);
}

#[test]
fn validation_normalizes_domains_and_reports_bad_ones() {
    let s = Service {
        domains: vec![
            "https://www.Example.com/x".into(),
            "example.com".into(),
            " ".into(),
        ],
        ..named("  測試 ")
    };
    let s = validate(s, WIN).unwrap();
    assert_eq!(s.name, "測試");
    assert_eq!(s.domains, vec!["example.com"]);

    let bad = Service {
        domains: vec!["*.example.com".into()],
        ..named("x")
    };
    assert_eq!(
        validate(bad, WIN),
        Err(ServiceError::InvalidDomain {
            value: "*.example.com".into(),
            reason: DomainError::Wildcard
        })
    );
}

#[test]
fn same_domain_blocked_and_excepted_is_an_error() {
    let s = Service {
        domains: vec!["youtube.com".into()],
        exceptions: vec!["www.youtube.com".into()],
        ..named("x")
    };
    assert_eq!(
        validate(s, WIN),
        Err(ServiceError::BlockedAndAllowed {
            domain: "youtube.com".into()
        })
    );
}

#[test]
fn exceptions_inside_a_service_are_honoured() {
    let s = Service {
        domains: vec!["youtube.com".into()],
        exceptions: vec!["music.youtube.com".into()],
        ..named("x")
    };
    assert!(s.blocks_host("www.youtube.com"));
    assert!(!s.blocks_host("music.youtube.com"));
    assert!(!s.blocks_host("notyoutube.com"));
}

#[test]
fn names_must_be_present_and_short() {
    assert_eq!(validate(named(" "), WIN), Err(ServiceError::InvalidName));
    assert_eq!(
        validate(named(&"字".repeat(31)), WIN),
        Err(ServiceError::InvalidName)
    );
}

#[test]
fn win32_programs_need_a_signer_or_a_full_path() {
    let app = |exe: &str, path: Option<&str>, publisher: Option<&str>| Service {
        apps: vec![AppMatcher::Win32 {
            exe: exe.into(),
            path: path.map(Into::into),
            publisher: publisher.map(Into::into),
        }],
        ..named("x")
    };
    assert!(validate(app("game.exe", None, Some("Studio")), WIN).is_ok());
    assert!(validate(app("game.exe", Some(r"D:\Games\game.exe"), None), WIN).is_ok());
    let invalid = |s: Service| {
        assert!(matches!(
            validate(s, WIN),
            Err(ServiceError::InvalidApp { .. })
        ))
    };
    invalid(app("game.exe", None, None));
    invalid(app("game.exe", Some(" "), Some(" ")));
    invalid(app("game", None, Some("Studio")));
    invalid(app(r"D:\game.exe", None, Some("Studio")));
    invalid(app("", None, Some("Studio")));
}

#[test]
fn store_apps_need_a_family_name_and_publisher() {
    let s = |pfn: &str, publisher: &str| Service {
        apps: vec![AppMatcher::Store {
            package_family_name: pfn.into(),
            publisher: publisher.into(),
        }],
        ..named("x")
    };
    assert!(validate(s("Vendor.App_abc123", "CN=Vendor"), WIN).is_ok());
    assert!(validate(s("NoUnderscore", "CN=Vendor"), WIN).is_err());
    assert!(validate(s("Vendor.App_abc123", ""), WIN).is_err());
}

#[test]
fn system_programs_and_this_app_cannot_be_added() {
    let protected = |exe: &str, path: Option<&str>, publisher: Option<&str>| {
        let s = Service {
            apps: vec![AppMatcher::Win32 {
                exe: exe.into(),
                path: path.map(Into::into),
                publisher: publisher.map(Into::into),
            }],
            ..named("x")
        };
        assert_eq!(
            validate(s, WIN),
            Err(ServiceError::ProtectedApp { exe: exe.into() }),
            "{exe}"
        );
    };
    protected("explorer.exe", None, Some("Microsoft Windows"));
    protected("Explorer.EXE", Some(r"D:\elsewhere\Explorer.EXE"), None);
    protected("taskmgr.exe", None, Some("anyone"));
    protected(
        "study-assistant.exe",
        Some(r"D:\x\study-assistant.exe"),
        None,
    );
    protected(
        "notepad.exe",
        Some(r"c:/windows/System32/notepad.exe"),
        None,
    );
    protected("tool.exe", None, Some("Microsoft Windows Publisher"));
    protected("msedgewebview2.exe", None, Some("Microsoft Corporation"));
}

#[test]
fn ordinary_programs_outside_windows_are_not_protected() {
    let app = AppMatcher::Win32 {
        exe: "steam.exe".into(),
        path: Some(r"C:\WindowsApps2\steam.exe".into()),
        publisher: Some("Valve Corp.".into()),
    };
    assert!(!is_protected(&app, WIN));
}

#[test]
fn open_hours_windows_must_be_in_range() {
    let with = |start_min, end_min| Service {
        hours: OpenHours {
            weekday: DayRule::Windows(vec![Window { start_min, end_min }]),
            weekend: DayRule::Unrestricted,
        },
        ..named("x")
    };
    assert!(validate(with(18 * 60, MIDNIGHT), WIN).is_ok());
    assert!(validate(with(18 * 60, 2 * 60), WIN).is_ok()); // crosses midnight
    assert_eq!(
        validate(with(600, 600), WIN),
        Err(ServiceError::InvalidHours)
    );
    assert_eq!(
        validate(with(MIDNIGHT, 60), WIN),
        Err(ServiceError::InvalidHours)
    );
    assert_eq!(
        validate(with(60, MIDNIGHT + 1), WIN),
        Err(ServiceError::InvalidHours)
    );
}

#[test]
fn warns_when_ai_sites_would_be_blocked() {
    let google = Service {
        domains: vec!["google.com".into()],
        ..named("Google")
    };
    let yt = builtin_templates().remove(0);
    assert_eq!(blocked_ai_sites(&[&yt], &[]), Vec::<&str>::new());
    assert_eq!(
        blocked_ai_sites(&[&yt, &google], &[]),
        vec!["gemini.google.com"]
    );
    assert_eq!(
        blocked_ai_sites(&[], &["claude.ai".into(), "chatgpt.com".into()]),
        vec!["claude.ai", "chatgpt.com"]
    );

    let google_but_gemini = Service {
        exceptions: vec!["gemini.google.com".into()],
        ..google
    };
    assert_eq!(
        blocked_ai_sites(&[&google_but_gemini], &[]),
        Vec::<&str>::new()
    );
}

#[test]
fn service_json_round_trips() {
    for s in builtin_templates() {
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Service>(&json).unwrap(), s);
    }
}

#[test]
fn templates_get_the_kind_that_fits_their_contents() {
    let kind = |key: &str| {
        builtin_templates()
            .into_iter()
            .find(|s| s.template_key.as_deref() == Some(key))
            .unwrap()
            .kind
    };
    for key in ["youtube", "instagram", "threads"] {
        assert_eq!(kind(key), ServiceKind::Web, "{key}");
    }
    for key in ["genshin", "steam"] {
        assert_eq!(kind(key), ServiceKind::App, "{key}");
    }
    for key in ["whatsapp", "discord", "spotify"] {
        assert_eq!(kind(key), ServiceKind::Both, "{key}");
    }
}

#[test]
fn lists_the_kind_does_not_show_are_dropped_on_save() {
    let discord = builtin_templates()
        .into_iter()
        .find(|s| s.template_key.as_deref() == Some("discord"))
        .unwrap();
    let app_only = validate(
        Service {
            kind: ServiceKind::App,
            exceptions: vec!["status.discord.com".into()],
            ..discord.clone()
        },
        WIN,
    )
    .unwrap();
    assert!(app_only.domains.is_empty() && app_only.exceptions.is_empty());
    assert_eq!(app_only.apps, discord.apps);

    let web_only = validate(
        Service {
            kind: ServiceKind::Web,
            ..discord.clone()
        },
        WIN,
    )
    .unwrap();
    assert!(web_only.apps.is_empty());
    assert_eq!(web_only.domains, discord.domains);
}

#[test]
fn kind_is_inferred_from_contents() {
    let app = vec![AppMatcher::Win32 {
        exe: "a.exe".into(),
        path: None,
        publisher: Some("A".into()),
    }];
    let web = vec!["a.com".to_string()];
    assert_eq!(ServiceKind::infer(&app, &[]), ServiceKind::App);
    assert_eq!(ServiceKind::infer(&[], &web), ServiceKind::Web);
    assert_eq!(ServiceKind::infer(&app, &web), ServiceKind::Both);
    assert_eq!(ServiceKind::infer(&[], &[]), ServiceKind::Web);
}

#[test]
fn windows_packages_from_the_store_are_protected() {
    let pkg = |publisher: &str| AppMatcher::Store {
        package_family_name: "Microsoft.Windows.Photos_8wekyb3d8bbwe".into(),
        publisher: publisher.into(),
    };
    assert!(is_protected(
        &pkg("CN=Microsoft Windows, O=Microsoft Corporation, L=Redmond, S=Washington, C=US"),
        WIN
    ));
    assert!(!is_protected(
        &pkg("CN=453637B3-4E12-4CDF-B0D3-2A3C863BF6EF"),
        WIN
    ));
}
