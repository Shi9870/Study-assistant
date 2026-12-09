use super::*;
use crate::services::builtin_templates;

fn proc(exe: &str, path: Option<&str>, pfn: Option<&str>) -> Proc {
    Proc {
        pid: 1,
        exe: exe.into(),
        path: path.map(Into::into),
        package_family_name: pfn.map(Into::into),
    }
}

/// A signer lookup that knows a fixed set of files and counts calls.
fn signers<'a>(
    known: &'a [(&'a str, &'a str)],
    calls: &'a mut u32,
) -> impl FnMut(&str) -> Option<String> + 'a {
    move |path: &str| {
        *calls += 1;
        known
            .iter()
            .find(|(p, _)| p.eq_ignore_ascii_case(path))
            .map(|(_, s)| s.to_string())
    }
}

const STEAM: &str = r"C:\Program Files (x86)\Steam\steam.exe";

#[test]
fn win32_rules_need_the_right_name_and_signer() {
    let rule = AppMatcher::Win32 {
        exe: "steam.exe".into(),
        path: None,
        publisher: Some("Valve Corp.".into()),
    };
    let mut calls = 0;
    let mut signer = signers(&[(STEAM, "Valve Corp.")], &mut calls);
    assert!(matches(
        &rule,
        &proc("Steam.EXE", Some(STEAM), None),
        &mut signer
    ));
    // Same name, different signer (a look-alike): no match.
    let fake = r"D:\Downloads\steam.exe";
    assert!(!matches(
        &rule,
        &proc("steam.exe", Some(fake), None),
        &mut signer
    ));
    // Path unreadable: the signer cannot be checked, so no match.
    assert!(!matches(&rule, &proc("steam.exe", None, None), &mut signer));
}

#[test]
fn the_signer_is_only_read_when_the_name_matches() {
    let rule = AppMatcher::Win32 {
        exe: "steam.exe".into(),
        path: None,
        publisher: Some("Valve Corp.".into()),
    };
    let mut calls = 0;
    {
        let mut signer = signers(&[], &mut calls);
        assert!(!matches(
            &rule,
            &proc("notepad.exe", Some(r"C:\x\notepad.exe"), None),
            &mut signer
        ));
    }
    assert_eq!(calls, 0);
}

#[test]
fn unsigned_rules_match_by_full_path() {
    let rule = AppMatcher::Win32 {
        exe: "game.exe".into(),
        path: Some(r"D:\Games\game.exe".into()),
        publisher: None,
    };
    let mut calls = 0;
    let mut signer = signers(&[], &mut calls);
    assert!(matches(
        &rule,
        &proc("game.exe", Some("d:/games/GAME.exe"), None),
        &mut signer
    ));
    assert!(!matches(
        &rule,
        &proc("game.exe", Some(r"E:\game.exe"), None),
        &mut signer
    ));
    assert!(!matches(&rule, &proc("game.exe", None, None), &mut signer));
}

#[test]
fn store_rules_match_by_package_family_name() {
    let rule = AppMatcher::Store {
        package_family_name: "SpotifyAB.SpotifyMusic_zpdnekdrzrea0".into(),
        publisher: "CN=453637B3-4E12-4CDF-B0D3-2A3C863BF6EF".into(),
    };
    let mut calls = 0;
    let mut signer = signers(&[], &mut calls);
    let spotify = proc(
        "Spotify.exe",
        None,
        Some("SpotifyAB.SpotifyMusic_zpdnekdrzrea0"),
    );
    assert!(matches(&rule, &spotify, &mut signer));
    assert!(!matches(
        &rule,
        &proc("Spotify.exe", None, None),
        &mut signer
    ));
}

#[test]
fn a_program_is_found_in_every_service_that_lists_it() {
    let library = builtin_templates();
    const LAUNCHER: &str = r"C:\Program Files\HoYoPlay\launcher.exe";
    let launcher = LAUNCHER;
    let mut calls = 0;
    let mut signer = signers(&[(LAUNCHER, "COGNOSPHERE PTE. LTD.")], &mut calls);
    let found = services_for(
        &library,
        &proc("launcher.exe", Some(launcher), None),
        &mut signer,
    );
    let names: Vec<_> = found.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["原神"]);
    // Another vendor's launcher.exe is not HoYoPlay.
    let other = r"C:\Games\Other\launcher.exe";
    assert!(
        services_for(
            &library,
            &proc("launcher.exe", Some(other), None),
            &mut signer
        )
        .is_empty()
    );
}

#[test]
fn lists_running_programs_including_this_one() {
    let me = std::process::id();
    let names = list_names().unwrap();
    let (_, exe) = names.iter().find(|(pid, _)| *pid == me).unwrap();
    let p = details(me, exe.clone());
    let path = p.path.unwrap();
    assert!(path.to_lowercase().ends_with(&exe.to_lowercase()), "{path}");
    assert_eq!(p.package_family_name, None);
}

#[test]
fn closes_a_program_it_started() {
    let mut child = std::process::Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    assert_eq!(close(child.id()), CloseResult::Closed);
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(1));
    assert_eq!(close(child.id()), CloseResult::Gone);
}
