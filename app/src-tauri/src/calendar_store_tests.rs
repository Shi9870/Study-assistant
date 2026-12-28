use super::*;

/// This machine's time zone does not matter in tests: wall-clock times are
/// read as UTC.
fn as_utc(dt: NaiveDateTime) -> Option<Millis> {
    Some(dt.and_utc().timestamp_millis())
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn at(y: i32, m: u32, d: u32, h: u32) -> NaiveDateTime {
    day(y, m, d).and_hms_opt(h, 0, 0).unwrap()
}

fn ms(dt: NaiveDateTime) -> Millis {
    dt.and_utc().timestamp_millis()
}

fn event(uid: &str, title: &str, start: When, end: When) -> ics::Event {
    ics::Event {
        uid: uid.into(),
        title: title.into(),
        location: String::new(),
        start,
        end,
    }
}

fn parsed(events: Vec<ics::Event>) -> ics::Parsed {
    ics::Parsed {
        name: None,
        events,
        skipped: ics::Skipped::default(),
    }
}

/// (uid, title, start_ms, start_date) of a calendar's events, by uid.
fn rows(db: &Db, id: CalendarId) -> Vec<(String, String, Option<i64>, Option<String>)> {
    db.with(|c| {
        let mut stmt = c.prepare(
            "SELECT uid, title, start_ms, start_date FROM calendar_events
             WHERE calendar_id = ?1 ORDER BY uid",
        )?;
        let rows = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
    .unwrap()
}

#[test]
fn spans_of_utc_floating_and_all_day_events() {
    let utc = event(
        "a",
        "",
        When::Utc(ms(at(2027, 1, 11, 8))),
        When::Utc(ms(at(2027, 1, 11, 10))),
    );
    assert_eq!(
        span(&utc, as_utc),
        Some(Span::Timed {
            start_ms: ms(at(2027, 1, 11, 8)),
            end_ms: ms(at(2027, 1, 11, 10)),
        })
    );

    let floating = event(
        "b",
        "",
        When::Floating(at(2027, 1, 11, 19)),
        When::Floating(at(2027, 1, 11, 21)),
    );
    // A machine one hour ahead of UTC.
    let plus_one = |dt: NaiveDateTime| Some(ms(dt) - 3_600_000);
    assert_eq!(
        span(&floating, plus_one),
        Some(Span::Timed {
            start_ms: ms(at(2027, 1, 11, 18)),
            end_ms: ms(at(2027, 1, 11, 20)),
        })
    );

    let all_day = event(
        "c",
        "",
        When::Date(day(2026, 12, 21)),
        When::Date(day(2026, 12, 22)),
    );
    assert_eq!(
        span(&all_day, as_utc),
        Some(Span::AllDay {
            start: day(2026, 12, 21),
            end: day(2026, 12, 22),
        })
    );
}

#[test]
fn a_wall_clock_time_skipped_by_dst_moves_one_hour_later() {
    let gap = at(2027, 3, 28, 2);
    let local = |dt: NaiveDateTime| (dt != gap).then(|| ms(dt));
    let e = event(
        "g",
        "",
        When::Floating(gap),
        When::Floating(at(2027, 3, 28, 4)),
    );
    assert_eq!(
        span(&e, local),
        Some(Span::Timed {
            start_ms: ms(at(2027, 3, 28, 3)),
            end_ms: ms(at(2027, 3, 28, 4)),
        })
    );
}

#[test]
fn imports_into_a_new_calendar() {
    let db = Db::open_in_memory().unwrap();
    let mut p = parsed(vec![
        event(
            "b",
            "Lecture",
            When::Utc(ms(at(2027, 1, 11, 8))),
            When::Utc(ms(at(2027, 1, 11, 10))),
        ),
        event(
            "a",
            "Holiday",
            When::Date(day(2026, 12, 21)),
            When::Date(day(2026, 12, 22)),
        ),
    ]);
    p.skipped.recurring = 2;
    let s = import(&db, Target::New("  School\u{7} ".into()), &p, 1000, as_utc).unwrap();
    assert_eq!(
        s.calendar,
        Calendar {
            id: s.calendar.id,
            name: "School".into(),
            imported_ms: 1000,
            events: 2,
            manual: false,
        }
    );
    assert_eq!(s.skipped.recurring, 2);
    assert_eq!(
        rows(&db, s.calendar.id),
        vec![
            (
                "a".into(),
                "Holiday".into(),
                None,
                Some("2026-12-21".into())
            ),
            (
                "b".into(),
                "Lecture".into(),
                Some(ms(at(2027, 1, 11, 8))),
                None
            ),
        ]
    );
    assert_eq!(list(&db).unwrap(), vec![s.calendar]);
}

#[test]
fn the_later_of_two_events_with_the_same_id_wins() {
    let db = Db::open_in_memory().unwrap();
    let t = When::Utc(0);
    let p = parsed(vec![event("x", "First", t, t), event("x", "Second", t, t)]);
    let s = import(&db, Target::New("C".into()), &p, 0, as_utc).unwrap();
    assert_eq!(s.calendar.events, 1);
    assert_eq!(rows(&db, s.calendar.id)[0].1, "Second");
}

#[test]
fn reimporting_replaces_every_event_and_keeps_the_name() {
    let db = Db::open_in_memory().unwrap();
    let t = When::Utc(0);
    let first = parsed(vec![
        event("keep", "Old title", t, t),
        event("gone", "Cancelled class", t, t),
    ]);
    let id = import(&db, Target::New("School".into()), &first, 1, as_utc)
        .unwrap()
        .calendar
        .id;
    let other = import(&db, Target::New("Work".into()), &first, 1, as_utc)
        .unwrap()
        .calendar
        .id;

    let second = parsed(vec![
        event("keep", "New title", t, t),
        event("new", "Exam", t, t),
    ]);
    let s = import(&db, Target::Replace(id), &second, 2, as_utc).unwrap();
    assert_eq!(s.calendar.name, "School");
    assert_eq!(s.calendar.imported_ms, 2);
    let titles: Vec<String> = rows(&db, id).into_iter().map(|r| r.1).collect();
    // Ordered by id: "keep", then "new".
    assert_eq!(titles, ["New title", "Exam"]);
    // Other calendars are untouched.
    assert_eq!(rows(&db, other).len(), 2);
}

#[test]
fn replacing_a_calendar_that_is_gone_changes_nothing() {
    let db = Db::open_in_memory().unwrap();
    let p = parsed(vec![event("x", "", When::Utc(0), When::Utc(0))]);
    assert_eq!(
        import(&db, Target::Replace(42), &p, 0, as_utc),
        Err(CalendarError::UnknownCalendar)
    );
    assert!(list(&db).unwrap().is_empty());
}

#[test]
fn events_that_cannot_be_placed_count_as_invalid() {
    let db = Db::open_in_memory().unwrap();
    let p = parsed(vec![
        event("ok", "", When::Utc(0), When::Utc(0)),
        event(
            "lost",
            "",
            When::Floating(at(2027, 1, 1, 0)),
            When::Floating(at(2027, 1, 1, 1)),
        ),
    ]);
    let never = |_: NaiveDateTime| None;
    let s = import(&db, Target::New("C".into()), &p, 0, never).unwrap();
    assert_eq!(s.calendar.events, 1);
    assert_eq!(s.skipped.invalid, 1);
}

#[test]
fn deleting_a_calendar_removes_its_events() {
    let db = Db::open_in_memory().unwrap();
    let p = parsed(vec![event("x", "", When::Utc(0), When::Utc(0))]);
    let id = import(&db, Target::New("C".into()), &p, 0, as_utc)
        .unwrap()
        .calendar
        .id;
    assert!(delete(&db, id).unwrap());
    assert!(!delete(&db, id).unwrap());
    let left: i64 = db
        .with(|c| Ok(c.query_row("SELECT COUNT(*) FROM calendar_events", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn names_are_trimmed_cut_and_never_empty() {
    assert_eq!(clean_name("  Work  "), "Work");
    assert_eq!(clean_name("a\nb"), "ab");
    assert_eq!(clean_name("   "), "行事曆");
    assert_eq!(
        clean_name(&"x".repeat(MAX_NAME + 5)).chars().count(),
        MAX_NAME
    );
}

#[test]
fn reading_files() {
    let dir = std::env::temp_dir().join(format!("sa-ics-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let ok = dir.join("ok.ics");
    std::fs::write(
        &ok,
        "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Mine\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART:20270111T080000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    let p = read_file(&ok).unwrap();
    assert_eq!(p.name.as_deref(), Some("Mine"));
    assert_eq!(p.events.len(), 1);

    let big = dir.join("big.ics");
    std::fs::write(&big, vec![b'x'; ics::MAX_BYTES + 1]).unwrap();
    assert_eq!(read_file(&big), Err(CalendarError::TooLarge { max_mb: 5 }));

    let text = dir.join("notes.txt");
    std::fs::write(&text, "hello").unwrap();
    assert_eq!(read_file(&text), Err(CalendarError::NotCalendar));

    assert_eq!(
        read_file(&dir.join("missing.ics")),
        Err(CalendarError::Unreadable)
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_week_shows_overlapping_events_sorted_by_the_rules() {
    let db = Db::open_in_memory().unwrap();
    let p = parsed(vec![
        // Monday 2027-01-11 to Sunday 2027-01-17.
        event(
            "lecture",
            "Lecture",
            When::Utc(ms(at(2027, 1, 11, 8))),
            When::Utc(ms(at(2027, 1, 11, 10))),
        ),
        event(
            "exam",
            "Final exam",
            When::Utc(ms(at(2027, 1, 15, 13))),
            When::Utc(ms(at(2027, 1, 15, 16))),
        ),
        // Starts the Sunday before and runs into Monday: shown.
        event(
            "night",
            "Night shift",
            When::Utc(ms(at(2027, 1, 10, 22))),
            When::Utc(ms(at(2027, 1, 11, 2))),
        ),
        // Ends exactly at the start of the week: not shown.
        event(
            "before",
            "Before",
            When::Utc(ms(at(2027, 1, 10, 20))),
            When::Utc(ms(at(2027, 1, 11, 0))),
        ),
        // A deadline at a single instant at the start of the week: shown.
        event(
            "deadline",
            "Registration deadline",
            When::Utc(ms(at(2027, 1, 11, 0))),
            When::Utc(ms(at(2027, 1, 11, 0))),
        ),
        // Next Monday: not shown.
        event(
            "next",
            "Lecture",
            When::Utc(ms(at(2027, 1, 18, 8))),
            When::Utc(ms(at(2027, 1, 18, 10))),
        ),
        event(
            "break",
            "Winter break",
            When::Date(day(2027, 1, 4)),
            When::Date(day(2027, 1, 12)),
        ),
        event(
            "after",
            "Spring break",
            When::Date(day(2027, 1, 18)),
            When::Date(day(2027, 1, 19)),
        ),
        event(
            "hidden",
            "Resit exam",
            When::Utc(ms(at(2027, 1, 12, 9))),
            When::Utc(ms(at(2027, 1, 12, 10))),
        ),
    ]);
    import(&db, Target::New("School".into()), &p, 0, as_utc).unwrap();
    calendar_rules::save(
        &db,
        &[
            calendar_rules::Rule {
                keyword: "resit".into(),
                category: Category::Hidden,
            },
            calendar_rules::Rule {
                keyword: "exam".into(),
                category: Category::Exam,
            },
            calendar_rules::Rule {
                keyword: "break".into(),
                category: Category::Holiday,
            },
            calendar_rules::Rule {
                keyword: "deadline".into(),
                category: Category::Deadline,
            },
        ],
    )
    .unwrap();

    let shown = events_between(&db, day(2027, 1, 11), day(2027, 1, 18), as_utc).unwrap();
    let got: Vec<(&str, Category)> = shown
        .iter()
        .map(|e| (e.title.as_str(), e.category))
        .collect();
    assert_eq!(
        got,
        [
            ("Night shift", Category::Busy),
            ("Registration deadline", Category::Deadline),
            ("Lecture", Category::Busy),
            ("Final exam", Category::Exam),
            ("Winter break", Category::Holiday),
        ]
    );
    let holiday = shown.last().unwrap();
    assert!(holiday.all_day && !holiday.editable);
    assert!(!holiday.takes_time);
    assert!(shown[2].takes_time);
    assert_eq!(holiday.start_date.as_deref(), Some("2027-01-04"));
    assert_eq!(holiday.end_date.as_deref(), Some("2027-01-12"));
    assert_eq!(holiday.start_ms, None);
}

#[test]
fn an_import_never_replaces_the_users_own_calendar() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute(
            "INSERT INTO calendars (name, imported_ms, manual) VALUES ('Mine', 0, 1)",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let own = list(&db).unwrap()[0].clone();
    assert!(own.manual);
    let p = parsed(vec![event("x", "", When::Utc(0), When::Utc(0))]);
    assert_eq!(
        import(&db, Target::Replace(own.id), &p, 1, as_utc),
        Err(CalendarError::UnknownCalendar)
    );
}

fn own_timed(title: &str, category: Category, start: Millis, end: Millis) -> OwnEvent {
    OwnEvent {
        title: title.into(),
        location: String::new(),
        category,
        all_day: false,
        start_ms: Some(start),
        end_ms: Some(end),
        start_date: None,
        end_date: None,
    }
}

fn own_all_day(title: &str, start: &str, end: &str) -> OwnEvent {
    OwnEvent {
        title: title.into(),
        location: String::new(),
        category: Category::Busy,
        all_day: true,
        start_ms: None,
        end_ms: None,
        start_date: Some(start.into()),
        end_date: Some(end.into()),
    }
}

const HOUR: Millis = 3_600_000;

#[test]
fn own_events_are_checked() {
    let ok = check(&own_timed("  Trip\u{7} ", Category::Busy, 0, HOUR)).unwrap();
    assert_eq!(ok.title, "Trip");
    assert_eq!(
        ok.span,
        Span::Timed {
            start_ms: 0,
            end_ms: HOUR
        }
    );

    let timed_bad = Err(CalendarError::InvalidTime {
        max_days: MAX_TIMED_DAYS,
    });
    assert_eq!(
        check(&own_timed("x", Category::Busy, HOUR, HOUR)),
        timed_bad
    );
    assert_eq!(check(&own_timed("x", Category::Busy, HOUR, 0)), timed_bad);
    assert_eq!(
        check(&own_timed(
            "x",
            Category::Busy,
            0,
            (MAX_TIMED_DAYS * 24 + 1) * HOUR
        )),
        timed_bad
    );
    // A deadline may be a single instant.
    assert!(check(&own_timed("x", Category::Deadline, HOUR, HOUR)).is_ok());
    let mut missing = own_timed("x", Category::Busy, 0, HOUR);
    missing.end_ms = None;
    assert_eq!(check(&missing), timed_bad);

    assert_eq!(
        check(&own_timed("   ", Category::Busy, 0, HOUR)),
        Err(CalendarError::InvalidTitle { max: MAX_TITLE })
    );
    assert_eq!(
        check(&own_timed(
            &"x".repeat(MAX_TITLE + 1),
            Category::Busy,
            0,
            HOUR
        )),
        Err(CalendarError::InvalidTitle { max: MAX_TITLE })
    );
    let mut far = own_timed("x", Category::Busy, 0, HOUR);
    far.location = "y".repeat(MAX_LOCATION + 1);
    assert_eq!(
        check(&far),
        Err(CalendarError::LocationTooLong { max: MAX_LOCATION })
    );
    assert_eq!(
        check(&own_timed("x", Category::Hidden, 0, HOUR)),
        Err(CalendarError::InvalidCategory)
    );

    let day_bad = Err(CalendarError::InvalidTime {
        max_days: MAX_ALL_DAY_DAYS,
    });
    assert_eq!(
        check(&own_all_day("Trip", "2027-02-01", "2027-02-04"))
            .unwrap()
            .span,
        Span::AllDay {
            start: day(2027, 2, 1),
            end: day(2027, 2, 4),
        }
    );
    assert_eq!(
        check(&own_all_day("x", "2027-02-01", "2027-02-01")),
        day_bad
    );
    assert_eq!(
        check(&own_all_day("x", "2027/02/01", "2027-02-02")),
        day_bad
    );
    assert_eq!(
        check(&own_all_day("x", "2027-01-01", "2028-01-03")),
        day_bad
    );
}

#[test]
fn unknown_fields_and_categories_never_reach_the_database() {
    let bad = r#"{"title":"x","category":"busy'); DROP TABLE calendars;--","allDay":false,"startMs":0,"endMs":1}"#;
    assert!(serde_json::from_str::<OwnEvent>(bad).is_err());
    let good = r#"{"title":"x","category":"busy","allDay":false,"startMs":0,"endMs":1}"#;
    assert!(serde_json::from_str::<OwnEvent>(good).is_ok());
}

#[test]
fn own_events_live_in_their_own_calendar() {
    let db = Db::open_in_memory().unwrap();
    // Text that looks like SQL is stored as text.
    let sneaky = "'); DROP TABLE calendar_events; --";
    let e = check(&own_timed(
        sneaky,
        Category::Busy,
        ms(at(2027, 1, 12, 18)),
        ms(at(2027, 1, 12, 22)),
    ))
    .unwrap();
    let a = add_own(&db, &e).unwrap();
    let b = add_own(
        &db,
        &check(&own_all_day("Trip", "2027-01-16", "2027-01-18")).unwrap(),
    )
    .unwrap();
    assert_ne!(a, b);

    let calendars = list(&db).unwrap();
    assert_eq!(calendars.len(), 1);
    assert!(calendars[0].manual);
    assert_eq!(calendars[0].name, OWN_CALENDAR);
    assert_eq!(calendars[0].events, 2);

    let shown = events_between(&db, day(2027, 1, 11), day(2027, 1, 18), as_utc).unwrap();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].title, sneaky);
    assert!(shown.iter().all(|e| e.editable));
    // Their own category wins over the rules.
    calendar_rules::save(
        &db,
        &[calendar_rules::Rule {
            keyword: "trip".into(),
            category: Category::Hidden,
        }],
    )
    .unwrap();
    let shown = events_between(&db, day(2027, 1, 11), day(2027, 1, 18), as_utc).unwrap();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[1].category, Category::Busy);
}

#[test]
fn only_own_events_can_be_changed_or_deleted() {
    let db = Db::open_in_memory().unwrap();
    let p = parsed(vec![event("x", "Lecture", When::Utc(0), When::Utc(HOUR))]);
    let school = import(&db, Target::New("School".into()), &p, 0, as_utc)
        .unwrap()
        .calendar
        .id;
    let imported_id: i64 = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT id FROM calendar_events WHERE calendar_id = ?1",
                [school],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let edit = check(&own_timed("Changed", Category::Exam, 0, HOUR)).unwrap();
    assert!(!update_own(&db, imported_id, &edit).unwrap());
    assert!(!delete_own(&db, imported_id).unwrap());
    assert_eq!(rows(&db, school)[0].1, "Lecture");

    let own = add_own(
        &db,
        &check(&own_timed("Gym", Category::Busy, 0, HOUR)).unwrap(),
    )
    .unwrap();
    assert!(update_own(&db, own, &edit).unwrap());
    let shown = events_between(&db, day(1970, 1, 1), day(1970, 1, 2), as_utc).unwrap();
    let mine = shown.iter().find(|e| e.id == own).unwrap();
    assert_eq!(
        (mine.title.as_str(), mine.category),
        ("Changed", Category::Exam)
    );
    assert!(delete_own(&db, own).unwrap());
    assert!(!delete_own(&db, own).unwrap());
    assert!(!update_own(&db, 9999, &edit).unwrap());
}

#[test]
fn calendars_can_be_renamed() {
    let db = Db::open_in_memory().unwrap();
    let p = parsed(vec![]);
    let id = import(
        &db,
        Target::New("TimeEdit-2025, Ko-20261210".into()),
        &p,
        0,
        as_utc,
    )
    .unwrap()
    .calendar
    .id;
    assert_eq!(rename(&db, id, "  課表 ").unwrap().as_deref(), Some("課表"));
    assert_eq!(list(&db).unwrap()[0].name, "課表");
    assert_eq!(rename(&db, id, "").unwrap().as_deref(), Some("行事曆"));
    assert_eq!(rename(&db, 999, "x").unwrap(), None);
}

#[test]
fn holidays_are_the_days_of_all_day_holiday_events() {
    let db = Db::open_in_memory().unwrap();
    let p = parsed(vec![
        // Imported, classified by a rule: Wed 13 and Thu 14.
        event(
            "break",
            "Spring break",
            When::Date(day(2027, 1, 13)),
            When::Date(day(2027, 1, 15)),
        ),
        // A timed 假日 event does not make a day off.
        event(
            "party",
            "Break party",
            When::Utc(ms(at(2027, 1, 11, 18))),
            When::Utc(ms(at(2027, 1, 11, 22))),
        ),
        // All day but not a holiday.
        event(
            "fair",
            "Career fair",
            When::Date(day(2027, 1, 12)),
            When::Date(day(2027, 1, 13)),
        ),
    ]);
    import(&db, Target::New("School".into()), &p, 0, as_utc).unwrap();
    calendar_rules::save(
        &db,
        &[calendar_rules::Rule {
            keyword: "break".into(),
            category: Category::Holiday,
        }],
    )
    .unwrap();
    // The user's own, running past the end of the range: Sun 17 to Tue 19.
    let mut own = own_all_day("Trip", "2027-01-17", "2027-01-20");
    own.category = Category::Holiday;
    add_own(&db, &check(&own).unwrap()).unwrap();

    let days = holidays_between(&db, day(2027, 1, 11), day(2027, 1, 19)).unwrap();
    assert_eq!(
        days.into_iter().collect::<Vec<_>>(),
        [
            day(2027, 1, 13),
            day(2027, 1, 14),
            day(2027, 1, 17),
            day(2027, 1, 18)
        ]
    );

    // Hidden by a rule: no longer a day off.
    calendar_rules::save(
        &db,
        &[calendar_rules::Rule {
            keyword: "spring".into(),
            category: Category::Hidden,
        }],
    )
    .unwrap();
    let days = holidays_between(&db, day(2027, 1, 11), day(2027, 1, 19)).unwrap();
    assert_eq!(days.len(), 2);
}

#[test]
fn clean_text_drops_control_and_bidirectional_marks_and_keeps_the_rest() {
    for c in ('\u{202A}'..='\u{202E}').chain('\u{2066}'..='\u{2069}') {
        assert!(is_stripped(c), "{:X}", c as u32);
        assert_eq!(clean_text(&format!("a{c}b"), 10).as_deref(), Some("ab"));
    }
    assert_eq!(
        clean_text(" 行\n事\t曆\u{7} ", 10).as_deref(),
        Some("行事曆")
    );
    // Neighbours of the stripped ranges are ordinary text.
    for c in ['\u{2029}', '\u{202F}', '\u{2065}', '\u{206A}'] {
        assert!(!is_stripped(c), "{:X}", c as u32);
    }
    let kept = "期末考 Exam #2: 讀完 ch.3（重點）！ — “ok”… 🍅👩‍💻";
    assert_eq!(clean_text(kept, 100).as_deref(), Some(kept));
    assert_eq!(clean_name("\u{202E}Work\u{202C}"), "Work");
}

#[test]
fn clean_text_counts_code_points() {
    // 🍅 is one code point; 👍🏽 is two (thumb and skin tone).
    assert_eq!(
        clean_text(&"🍅".repeat(200), 200).map(|s| s.len()),
        Some(800)
    );
    assert_eq!(clean_text(&"🍅".repeat(201), 200), None);
    assert!(clean_text(&"👍🏽".repeat(100), 200).is_some());
    assert_eq!(clean_text(&format!("{}a", "👍🏽".repeat(100)), 200), None);
    // A stripped mark does not count.
    assert!(clean_text(&format!("{}\u{202E}", "a".repeat(200)), 200).is_some());
}

/// The cases the window runs too (app/tests/fixtures/clean-text.json), so
/// both sides clean and count text the same way.
#[test]
fn clean_text_matches_the_shared_cases() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/fixtures/clean-text.json")).unwrap();
    let cases = fixture["cases"].as_array().unwrap();
    assert!(cases.len() > 10);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let times = c["times"].as_u64().unwrap_or(1) as usize;
        let input = c["input"].as_str().unwrap().repeat(times);
        let got = clean_text(&input, c["max"].as_u64().unwrap() as usize);
        if let Some(len) = c["expectLength"].as_u64() {
            assert_eq!(got.map(|s| s.chars().count()), Some(len as usize), "{name}");
        } else {
            assert_eq!(got.as_deref(), c["expect"].as_str(), "{name}");
        }
    }
}
