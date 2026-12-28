use std::cell::RefCell;

use super::*;

const INSTALLED: &str = r"C:\Users\me\AppData\Local\Programs\PomoChibi\pomo-chibi.exe";

fn db() -> Db {
    Db::open_in_memory().unwrap()
}

fn consenting() -> Db {
    let db = db();
    consent::set(&db, Capability::PluginObserve, true).unwrap();
    db
}

#[test]
fn only_a_full_path_to_pomochibis_exe_is_accepted() {
    assert!(is_sprite_exe(Path::new(INSTALLED)));
    assert!(is_sprite_exe(Path::new(r"D:\Tools\POMO-CHIBI.EXE")));
    for other in [
        r"C:\Windows\System32\cmd.exe",
        r"C:\Apps\pomo-chibi.exe.lnk",
        r"C:\Apps\pomo-chibi",
        r"C:\Apps\not-pomo-chibi.exe",
        "pomo-chibi.exe",
        r"..\pomo-chibi.exe",
    ] {
        assert!(!is_sprite_exe(Path::new(other)), "{other}");
    }
}

#[test]
fn the_installers_entry_names_the_exe() {
    let folder = r"C:\Users\me\AppData\Local\Programs\PomoChibi";
    // As PomoChibi's installer writes it, then as other installers do.
    for icon in [
        INSTALLED.to_owned(),
        format!("\"{INSTALLED}\""),
        format!("\"{INSTALLED}\",0"),
        format!("{INSTALLED},-101"),
    ] {
        assert_eq!(
            from_uninstall(Some(&icon), None),
            Some(PathBuf::from(INSTALLED)),
            "{icon}"
        );
    }
    // A comma in a folder name is not an icon index.
    assert_eq!(
        from_uninstall(Some(r"C:\a,b\pomo-chibi.exe"), None),
        Some(PathBuf::from(r"C:\a,b\pomo-chibi.exe"))
    );
    // No icon, or one that is not the exe: the install folder.
    for icon in [None, Some(r"C:\Apps\PomoChibi\icon.ico"), Some("")] {
        assert_eq!(
            from_uninstall(icon, Some(folder)),
            Some(PathBuf::from(INSTALLED)),
            "{icon:?}"
        );
    }
    assert_eq!(from_uninstall(None, None), None);
    assert_eq!(
        from_uninstall(Some(r"C:\Windows\notepad.exe"), Some("")),
        None
    );
}

#[test]
fn the_installed_exe_comes_first_then_the_picked_one_if_it_is_there() {
    let installed = || Some(PathBuf::from(INSTALLED));
    let picked = || Some(PathBuf::from(r"D:\Mine\pomo-chibi.exe"));
    assert_eq!(
        find(installed(), picked(), |_| true),
        Some((PathBuf::from(INSTALLED), Found::Installed))
    );
    // Uninstalled since: the user's pick.
    assert_eq!(
        find(installed(), picked(), |p| p != Path::new(INSTALLED)),
        Some((PathBuf::from(r"D:\Mine\pomo-chibi.exe"), Found::Picked))
    );
    assert_eq!(find(None, picked(), |_| false), None);
    // A saved pick that is not PomoChibi's exe is never started.
    assert_eq!(
        find(
            None,
            Some(PathBuf::from(r"C:\Windows\System32\cmd.exe")),
            |_| true
        ),
        None
    );
}

#[test]
fn the_switch_is_off_until_turned_on() {
    let db = db();
    assert!(!saved_on(&db));
    save_on(&db, true).unwrap();
    assert!(saved_on(&db));
    save_on(&db, false).unwrap();
    assert!(!saved_on(&db));
}

#[test]
fn turning_on_needs_consent_and_the_exe_and_saves_only_once_started() {
    let launched = RefCell::new(Vec::new());
    let launch = |p: &Path| {
        launched.borrow_mut().push(p.to_owned());
        Ok(())
    };
    let exe = || Some(PathBuf::from(INSTALLED));

    let no_consent = db();
    assert_eq!(
        turn_on(&no_consent, exe(), launch),
        Err(SwitchError::NoConsent)
    );
    assert!(!saved_on(&no_consent));

    let db = consenting();
    assert_eq!(turn_on(&db, None, launch), Err(SwitchError::NotFound));
    let failed = turn_on(&db, exe(), |_| Err(io::Error::other("refused")));
    assert_eq!(failed, Err(SwitchError::Launch("refused".into())));
    assert!(!saved_on(&db), "it did not start: the switch stays off");
    assert!(launched.borrow().is_empty());

    assert_eq!(turn_on(&db, exe(), launch), Ok(()));
    assert!(saved_on(&db));
    assert_eq!(*launched.borrow(), [PathBuf::from(INSTALLED)]);
}

#[test]
fn turning_off_asks_the_sprite_to_quit() {
    let db = consenting();
    save_on(&db, true).unwrap();
    let mut asked = 0;
    assert_eq!(turn_off(&db, || asked += 1), Ok(()));
    assert_eq!(asked, 1);
    assert!(!saved_on(&db));
}

#[test]
fn at_start_the_sprite_comes_along_only_if_on_with_consent() {
    let run = |db: &Db, exe: Option<PathBuf>| {
        let mut launched = 0;
        at_start(db, exe, |_| {
            launched += 1;
            Ok(())
        });
        launched
    };
    let exe = || Some(PathBuf::from(INSTALLED));
    let db = consenting();
    assert_eq!(run(&db, exe()), 0, "off");
    save_on(&db, true).unwrap();
    assert_eq!(run(&db, exe()), 1);
    assert_eq!(run(&db, None), 0, "not found");
    consent::set(&db, Capability::PluginObserve, false).unwrap();
    assert_eq!(run(&db, exe()), 0, "consent withdrawn");
    // A start that fails is tried again next time.
    consent::set(&db, Capability::PluginObserve, true).unwrap();
    at_start(&db, exe(), |_| Err(io::Error::other("refused")));
    assert!(saved_on(&db));
}

#[test]
fn the_sprite_is_started_from_its_folder_and_told_who_started_it() {
    let c = command(Path::new(INSTALLED));
    assert_eq!(c.get_program(), INSTALLED);
    assert_eq!(c.get_args().collect::<Vec<_>>(), [WITH_POMODORO_ARG]);
    assert_eq!(
        c.get_current_dir(),
        Some(Path::new(r"C:\Users\me\AppData\Local\Programs\PomoChibi"))
    );
    // PomoChibi looks for exactly this argument.
    assert_eq!(WITH_POMODORO_ARG, "--with-pomodoro");
}

#[test]
fn messages_name_no_internal_codes() {
    for e in [
        SwitchError::NoConsent,
        SwitchError::NotFound,
        SwitchError::Launch("x".into()),
        SwitchError::Storage,
    ] {
        let m = e.message();
        assert!(!m.is_empty());
        assert!(!m.contains("F19") && !m.contains("Sprite"), "{m}");
    }
}

#[cfg(windows)]
#[test]
fn reads_text_from_the_current_users_registry() {
    let key = format!(r"Software\study-assistant-test-{}", std::process::id());
    assert_eq!(registry::read_string(&key, None), None);
    crate::browser_link::registry::set_default(&key, r"C:\Apps\pomo-chibi.exe").unwrap();
    let read = registry::read_string(&key, None);
    let missing = registry::read_string(&key, Some("DisplayIcon"));
    crate::browser_link::registry::delete(&key).unwrap();
    assert_eq!(read.as_deref(), Some(r"C:\Apps\pomo-chibi.exe"));
    assert_eq!(missing, None);
}
