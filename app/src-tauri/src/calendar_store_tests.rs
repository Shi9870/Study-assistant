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
