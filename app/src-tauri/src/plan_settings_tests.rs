use super::*;

fn w(start_h: u16, start_m: u16, end_h: u16, end_m: u16) -> Window {
    Window {
        start_min: start_h * 60 + start_m,
        end_min: end_h * 60 + end_m,
    }
}

fn day(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, m, d).unwrap()
}

#[test]
fn defaults_are_the_agreed_ones() {
    let db = Db::open_in_memory().unwrap();
    let a = availability(&db).unwrap();
    assert_eq!(a.weekday, [w(19, 0, 22, 0)]);
    assert_eq!(a.day_off, [w(9, 0, 12, 0), w(14, 0, 18, 0)]);
    assert_eq!(
        prefs(&db).unwrap(),
        Prefs {
            daily_max_rounds: 8,
            gap_min: 10,
            event_buffer_min: 15,
            block_max_rounds: 4,
            min_free_min: 60,
            min_block_min: 45,
        }
    );
    assert!(check_availability(&a).is_ok());
    assert!(check_prefs(&Prefs::default()).is_ok());
}

#[test]
fn windows_are_sorted_and_may_cross_midnight() {
    let sorted = check_windows(&[w(14, 0, 18, 0), w(9, 0, 12, 0)]).unwrap();
    assert_eq!(sorted, [w(9, 0, 12, 0), w(14, 0, 18, 0)]);
    assert!(check_windows(&[w(22, 0, 1, 0)]).is_ok()); // 22:00 to 01:00 the next day
    assert!(check_windows(&[w(0, 0, 24, 0)]).is_ok()); // the whole day
    assert!(check_windows(&[w(9, 0, 12, 0), w(12, 0, 13, 0)]).is_ok()); // touching is fine
    assert!(check_windows(&[]).is_ok()); // no time that day
}

#[test]
fn broken_or_overlapping_windows_are_refused() {
    let bad = [
        vec![w(9, 0, 9, 0)],                   // ends where it starts
        vec![w(24, 0, 1, 0)],                  // starts at 24:00
        vec![w(9, 0, 24, 5)],                  // ends after 24:00
        vec![w(9, 0, 12, 0), w(11, 0, 13, 0)], // overlap
        vec![w(9, 0, 12, 0), w(10, 0, 11, 0)], // one inside another
        vec![w(1, 0, 3, 0), w(22, 0, 2, 0)],   // runs into the next day's 01:00
    ];
    for ws in bad {
        assert_eq!(
            check_windows(&ws),
            Err(PlanSettingsError::InvalidWindows),
            "{ws:?}"
        );
    }
    let many: Vec<Window> = (0..7).map(|h| w(h * 2, 0, h * 2 + 1, 0)).collect();
    assert_eq!(
        check_windows(&many),
        Err(PlanSettingsError::TooManyWindows { max: MAX_WINDOWS })
    );
}

#[test]
fn every_preference_has_a_range_and_zero_free_time_is_allowed() {
    let ok = Prefs {
        daily_max_rounds: 24,
        gap_min: 0,
        event_buffer_min: 0,
        block_max_rounds: 12,
        min_free_min: 0,
        min_block_min: 0,
    };
    assert_eq!(check_prefs(&ok), Ok(ok));
    let longest = Prefs {
        min_block_min: 240,
        ..Prefs::default()
    };
    assert_eq!(check_prefs(&longest), Ok(longest));
    let out = |p: Prefs, field: &str, min: u32, max: u32| {
        assert_eq!(
            check_prefs(&p),
            Err(PlanSettingsError::OutOfRange {
                field: field.into(),
                min,
                max
            })
        );
    };
    let d = Prefs::default();
    out(
        Prefs {
            daily_max_rounds: 0,
            ..d
        },
        "dailyMaxRounds",
        1,
        24,
    );
    out(Prefs { gap_min: 121, ..d }, "gapMin", 0, 120);
    out(
        Prefs {
            event_buffer_min: 121,
            ..d
        },
        "eventBufferMin",
        0,
        120,
    );
    out(
        Prefs {
            block_max_rounds: 13,
            ..d
        },
        "blockMaxRounds",
        1,
        12,
    );
    out(
        Prefs {
            min_free_min: 721,
            ..d
        },
        "minFreeMin",
        0,
        720,
    );
    out(
        Prefs {
            min_block_min: 241,
            ..d
        },
        "minBlockMin",
        0,
        240,
    );
}

#[test]
fn settings_saved_before_the_newer_fields_keep_their_values() {
    let db = Db::open_in_memory().unwrap();
    db.set_setting(
        PREFS_KEY,
        r#"{"dailyMaxRounds":6,"gapMin":25,"blockMaxRounds":3,"minFreeMin":30}"#,
    )
    .unwrap();
    assert_eq!(
        prefs(&db).unwrap(),
        Prefs {
            daily_max_rounds: 6,
            gap_min: 25,
            // The gap, which kept events apart too, not the default 15.
            event_buffer_min: 25,
            block_max_rounds: 3,
            min_free_min: 30,
            min_block_min: 45,
        }
    );
    // Once saved, they are written out with the rest.
    let saved = save_prefs(&db, &prefs(&db).unwrap()).unwrap();
    let stored = db.get_setting(PREFS_KEY).unwrap().unwrap();
    assert!(stored.contains(r#""minBlockMin":45"#), "{stored}");
    assert!(stored.contains(r#""eventBufferMin":25"#), "{stored}");
    assert_eq!(prefs(&db).unwrap(), saved);
}

#[test]
fn the_event_buffer_is_its_own_setting_once_saved() {
    let db = Db::open_in_memory().unwrap();
    let p = Prefs {
        gap_min: 25,
        event_buffer_min: 5,
        ..Prefs::default()
    };
    save_prefs(&db, &p).unwrap();
    assert_eq!(prefs(&db).unwrap(), p);
    // Changing the gap later leaves the buffer as it is.
    let p = Prefs { gap_min: 0, ..p };
    save_prefs(&db, &p).unwrap();
    assert_eq!(prefs(&db).unwrap().event_buffer_min, 5);
    // Sent with the field, it is taken as sent, 0 included.
    let sent: Prefs = serde_json::from_str(
        r#"{"dailyMaxRounds":8,"gapMin":10,"eventBufferMin":0,"blockMaxRounds":4,"minFreeMin":60,"minBlockMin":45}"#,
    )
    .unwrap();
    assert_eq!(sent.event_buffer_min, 0);
}

#[test]
fn settings_are_saved_and_read_back() {
    let db = Db::open_in_memory().unwrap();
    let a = Availability {
        weekday: vec![w(20, 0, 1, 0), w(7, 0, 8, 0)],
        day_off: vec![],
    };
    let saved = save_availability(&db, &a).unwrap();
    assert_eq!(saved.weekday, [w(7, 0, 8, 0), w(20, 0, 1, 0)]);
    assert_eq!(availability(&db).unwrap(), saved);

    let p = Prefs {
        min_free_min: 0,
        ..Prefs::default()
    };
    save_prefs(&db, &p).unwrap();
    assert_eq!(prefs(&db).unwrap(), p);

    // Refused: nothing changes.
    let broken = Availability {
        weekday: vec![w(9, 0, 9, 0)],
        day_off: vec![],
    };
    assert!(save_availability(&db, &broken).is_err());
    assert_eq!(availability(&db).unwrap(), saved);
}

#[test]
fn a_damaged_stored_value_falls_back_to_the_default() {
    let db = Db::open_in_memory().unwrap();
    db.set_setting(AVAILABILITY_KEY, "not json").unwrap();
    assert_eq!(availability(&db).unwrap(), Availability::default());
    db.set_setting(
        PREFS_KEY,
        r#"{"dailyMaxRounds":0,"gapMin":10,"blockMaxRounds":4,"minFreeMin":60}"#,
    )
    .unwrap();
    assert_eq!(prefs(&db).unwrap(), Prefs::default());
}

#[test]
fn unknown_fields_are_refused() {
    let json = r#"{"dailyMaxRounds":8,"gapMin":10,"blockMaxRounds":4,"minFreeMin":60,"x":1}"#;
    assert!(serde_json::from_str::<Prefs>(json).is_err());
    let json = r#"{"weekday":[],"dayOff":[],"holiday":[]}"#;
    assert!(serde_json::from_str::<Availability>(json).is_err());
}

#[test]
fn exceptions_can_be_set_replaced_and_deleted() {
    let db = Db::open_in_memory().unwrap();
    let today = day(1, 14);
    let off = Exception {
        date: "2027-01-20".into(),
        windows: vec![],
    };
    assert_eq!(set_exception(&db, &off, today).unwrap(), off);
    let other = Exception {
        date: "2027-01-21".into(),
        windows: vec![w(15, 0, 17, 0), w(10, 0, 12, 0)],
    };
    let saved = set_exception(&db, &other, today).unwrap();
    assert_eq!(saved.windows, [w(10, 0, 12, 0), w(15, 0, 17, 0)]);
    // Setting the same date again replaces it.
    let replaced = Exception {
        date: "2027-01-20".into(),
        windows: vec![w(13, 0, 14, 0)],
    };
    set_exception(&db, &replaced, today).unwrap();
    assert_eq!(exceptions(&db, today).unwrap(), [replaced, saved]);

    assert!(delete_exception(&db, "2027-01-20").unwrap());
    assert!(!delete_exception(&db, "2027-01-20").unwrap());
    assert_eq!(exceptions(&db, today).unwrap().len(), 1);
}

#[test]
fn exception_dates_must_be_from_today_to_a_year_ahead() {
    let db = Db::open_in_memory().unwrap();
    let today = day(1, 14);
    let at = |date: &str| Exception {
        date: date.into(),
        windows: vec![],
    };
    let bad = PlanSettingsError::InvalidDate {
        max_days: MAX_DAYS_AHEAD,
    };
    assert!(set_exception(&db, &at("2027-01-14"), today).is_ok()); // today
    assert_eq!(set_exception(&db, &at("2027-01-13"), today), Err(bad));
    assert!(set_exception(&db, &at("2028-01-15"), today).is_ok()); // 366 days
    assert_eq!(
        set_exception(&db, &at("2028-01-16"), today),
        Err(PlanSettingsError::InvalidDate {
            max_days: MAX_DAYS_AHEAD
        })
    );
    assert!(set_exception(&db, &at("2027-02-30"), today).is_err());
    assert!(
        set_exception(
            &db,
            &Exception {
                date: "2027-01-20".into(),
                windows: vec![w(9, 0, 9, 0)],
            },
            today
        )
        .is_err()
    );
}

#[test]
fn past_exceptions_are_cleaned_up() {
    let db = Db::open_in_memory().unwrap();
    for date in ["2027-01-14", "2027-01-16"] {
        set_exception(
            &db,
            &Exception {
                date: date.into(),
                windows: vec![],
            },
            day(1, 14),
        )
        .unwrap();
    }
    let later = exceptions(&db, day(1, 15)).unwrap();
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].date, "2027-01-16");
    let stored: i64 = db
        .with(|c| Ok(c.query_row("SELECT COUNT(*) FROM plan_exceptions", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(stored, 1);
}

// ---- protected time ------------------------------------------------------------

fn lunch() -> Protected {
    Protected {
        name: "午餐".into(),
        days: ProtectedDays::Every,
        start_min: 11 * 60 + 30,
        end_min: 13 * 60 + 30,
        keep_min: 40,
    }
}

#[test]
fn there_is_no_protected_time_unless_the_user_adds_it() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(protected(&db).unwrap(), []);
}

#[test]
fn protected_times_keep_their_order_and_names_are_cleaned() {
    let db = Db::open_in_memory().unwrap();
    let dinner = Protected {
        name: " 晚餐\u{202E}\n".into(),
        days: ProtectedDays::DayOff,
        start_min: 17 * 60,
        end_min: 19 * 60,
        keep_min: 120,
    };
    let saved = save_protected(&db, &[dinner.clone(), lunch()]).unwrap();
    assert_eq!(saved[0].name, "晚餐");
    assert_eq!(saved[1], lunch());
    assert_eq!(protected(&db).unwrap(), saved);
    let stored = db.get_setting(PROTECTED_KEY).unwrap().unwrap();
    assert!(
        stored.contains(r#""days":"dayOff","startMin":1020"#),
        "{stored}"
    );
    // No name is fine.
    let unnamed = Protected {
        name: "  ".into(),
        ..lunch()
    };
    assert_eq!(check_protected(&[unnamed]).unwrap()[0].name, "");
}

#[test]
fn broken_protected_times_are_refused() {
    let invalid = Err(PlanSettingsError::InvalidProtected { min_keep: 5 });
    let with = |start_min: u16, end_min: u16, keep_min: u16| {
        check_protected(&[Protected {
            start_min,
            end_min,
            keep_min,
            ..lunch()
        }])
    };
    assert_eq!(with(720, 720, 5), invalid); // ends where it starts
    assert_eq!(with(780, 720, 5), invalid); // across midnight
    assert_eq!(with(1380, 1441, 5), invalid); // past 24:00
    assert_eq!(with(720, 780, 4), invalid); // too few minutes
    assert_eq!(with(720, 780, 61), invalid); // more than the range
    assert!(with(720, 780, 5).is_ok());
    assert!(with(720, 780, 60).is_ok());
    assert!(with(1380, 1440, 60).is_ok()); // up to 24:00

    let name = |n: usize| {
        check_protected(&[Protected {
            name: "午".repeat(n),
            ..lunch()
        }])
    };
    assert!(name(20).is_ok());
    assert_eq!(
        name(21),
        Err(PlanSettingsError::ProtectedNameTooLong { max: 20 })
    );
    assert!(check_protected(&vec![lunch(); 6]).is_ok());
    assert_eq!(
        check_protected(&vec![lunch(); 7]),
        Err(PlanSettingsError::TooManyProtected { max: 6 })
    );
    let json = r#"[{"name":"","days":"every","startMin":0,"endMin":60,"keepMin":5,"x":1}]"#;
    assert!(serde_json::from_str::<Vec<Protected>>(json).is_err());
    let json = r#"[{"name":"","days":"holiday","startMin":0,"endMin":60,"keepMin":5}]"#;
    assert!(serde_json::from_str::<Vec<Protected>>(json).is_err());
}

#[test]
fn nothing_is_saved_if_a_protected_time_is_broken() {
    let db = Db::open_in_memory().unwrap();
    let a = Availability {
        weekday: vec![w(9, 0, 18, 0)],
        day_off: vec![],
    };
    let p = Prefs {
        gap_min: 20,
        ..Prefs::default()
    };
    let broken = Protected {
        keep_min: 0,
        ..lunch()
    };
    assert!(save_settings(&db, &a, &p, &[broken]).is_err());
    assert_eq!(availability(&db).unwrap(), Availability::default());
    assert_eq!(prefs(&db).unwrap(), Prefs::default());
    assert_eq!(protected(&db).unwrap(), []);

    let saved = save_settings(&db, &a, &p, &[lunch()]).unwrap();
    assert_eq!(saved.protected, [lunch()]);
    assert_eq!(protected(&db).unwrap(), [lunch()]);
    assert_eq!(prefs(&db).unwrap(), p);
}

#[test]
fn a_damaged_or_unclean_stored_protected_time_is_dropped() {
    let db = Db::open_in_memory().unwrap();
    db.set_setting(PROTECTED_KEY, "not json").unwrap();
    assert_eq!(protected(&db).unwrap(), []);
    let unclean = r#"[{"name":" 午餐","days":"every","startMin":690,"endMin":810,"keepMin":40}]"#;
    db.set_setting(PROTECTED_KEY, unclean).unwrap();
    assert_eq!(protected(&db).unwrap(), []);
    let clean = r#"[{"name":"午餐","days":"every","startMin":690,"endMin":810,"keepMin":40}]"#;
    db.set_setting(PROTECTED_KEY, clean).unwrap();
    assert_eq!(protected(&db).unwrap(), [lunch()]);
}
