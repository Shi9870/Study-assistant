use super::*;

fn cal(events: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\n{}END:VCALENDAR\r\n",
        events.replace('\n', "\r\n")
    )
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> When {
    When::Utc(
        date(y, m, d)
            .and_hms_opt(h, min, 0)
            .unwrap()
            .and_utc()
            .timestamp_millis(),
    )
}

#[test]
fn reads_a_timed_event_in_utc() {
    let p = parse(&cal("BEGIN:VEVENT
UID:a-1@example.com
DTSTART:20270111T074500Z
DTEND:20270111T094500Z
SUMMARY:Algebra. 1AB10\\, Lecture
LOCATION:Room 2.04
DESCRIPTION:Teacher: Someone
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.skipped, Skipped::default());
    assert_eq!(
        p.events,
        vec![Event {
            uid: "a-1@example.com".into(),
            title: "Algebra. 1AB10, Lecture".into(),
            location: "Room 2.04".into(),
            start: utc(2027, 1, 11, 7, 45),
            end: utc(2027, 1, 11, 9, 45),
        }]
    );
}

#[test]
fn unfolds_long_lines_and_unescapes_text() {
    let p = parse(&cal("BEGIN:VEVENT
UID:a-2
DTSTART:20270111T120000Z
SUMMARY:A very long cou
 rse name\\; part two\\\\x
LOCATION:Hall\\, east
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].title, "A very long course name; part two\\x");
    assert_eq!(p.events[0].location, "Hall, east");
}

#[test]
fn keeps_only_the_first_line_of_the_title() {
    // Seen in the wild: a link appended to the title of all-day events.
    let p = parse(&cal("BEGIN:VEVENT
UID:h-1
DTSTART;VALUE=DATE:20261221
DTEND;VALUE=DATE:20261222
SUMMARY:Winter break \\nView this schedule: https:/
 /example.com/x.html
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].title, "Winter break");
}

#[test]
fn imported_titles_lose_bidirectional_marks() {
    let p = parse(&cal("BEGIN:VEVENT
UID:b-1
DTSTART:20270111T120000Z
SUMMARY:Exam \u{202E}txt.exe\u{202C} 期末考
LOCATION:Room \u{2066}A\u{2069}
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].title, "Exam txt.exe 期末考");
    assert_eq!(p.events[0].location, "Room A");
}

#[test]
fn an_all_day_event_ending_on_its_start_day_lasts_one_day() {
    // Seen in the wild: DTEND equal to DTSTART for a one-day event, which
    // RFC 5545 would read as zero length.
    let p = parse(&cal("BEGIN:VEVENT
UID:h-2
DTSTART;VALUE=DATE:20261221
DTEND;VALUE=DATE:20261221
SUMMARY:Holiday
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].start, When::Date(date(2026, 12, 21)));
    assert_eq!(p.events[0].end, When::Date(date(2026, 12, 22)));
}

#[test]
fn all_day_events_without_an_end_last_one_day_and_longer_ones_keep_theirs() {
    let p = parse(&cal("BEGIN:VEVENT
UID:d-1
DTSTART;VALUE=DATE:20270301
END:VEVENT
BEGIN:VEVENT
UID:d-2
DTSTART:20270301
DTEND:20270306
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].end, When::Date(date(2027, 3, 2)));
    assert_eq!(p.events[1].start, When::Date(date(2027, 3, 1)));
    assert_eq!(p.events[1].end, When::Date(date(2027, 3, 6)));
}

#[test]
fn floating_times_stay_wall_clock_times() {
    let p = parse(&cal("BEGIN:VEVENT
UID:f-1
DTSTART:20270111T190000
DTEND:20270111T210000
END:VEVENT
"))
    .unwrap();
    let at = |h| When::Floating(date(2027, 1, 11).and_hms_opt(h, 0, 0).unwrap());
    assert_eq!(p.events[0].start, at(19));
    assert_eq!(p.events[0].end, at(21));
}

#[test]
fn duration_gives_the_end_when_there_is_no_dtend() {
    let p = parse(&cal("BEGIN:VEVENT
UID:du-1
DTSTART:20270111T080000Z
DURATION:PT1H30M
END:VEVENT
BEGIN:VEVENT
UID:du-2
DTSTART;VALUE=DATE:20270111
DURATION:P1W
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].end, utc(2027, 1, 11, 9, 30));
    assert_eq!(p.events[1].end, When::Date(date(2027, 1, 18)));
}

#[test]
fn a_timed_event_without_end_or_duration_is_a_point_in_time() {
    let p = parse(&cal("BEGIN:VEVENT
UID:p-1
DTSTART:20270111T080000Z
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].end, p.events[0].start);
}

#[test]
fn skips_and_counts_what_is_not_supported() {
    let p = parse(&cal("BEGIN:VEVENT
UID:r-1
DTSTART:20270111T080000Z
RRULE:FREQ=WEEKLY;COUNT=10
END:VEVENT
BEGIN:VEVENT
UID:r-1
RECURRENCE-ID:20270118T080000Z
DTSTART:20270118T090000Z
END:VEVENT
BEGIN:VEVENT
UID:z-1
DTSTART;TZID=Europe/Amsterdam:20270111T080000
DTEND;TZID=Europe/Amsterdam:20270111T090000
END:VEVENT
BEGIN:VEVENT
UID:c-1
DTSTART:20270111T080000Z
STATUS:CANCELLED
END:VEVENT
BEGIN:VEVENT
UID:i-1
SUMMARY:No start
END:VEVENT
BEGIN:VEVENT
UID:i-2
DTSTART:20270111T100000Z
DTEND:20270111T090000Z
END:VEVENT
BEGIN:VEVENT
UID:i-3
DTSTART:2027-01-11
END:VEVENT
BEGIN:VEVENT
UID:ok
DTSTART:20270111T080000Z
END:VEVENT
"))
    .unwrap();
    assert_eq!(
        p.skipped,
        Skipped {
            recurring: 2,
            time_zone: 1,
            cancelled: 1,
            invalid: 3,
        }
    );
    assert_eq!(p.skipped.total(), 7);
    assert_eq!(p.events.len(), 1);
    assert_eq!(p.events[0].uid, "ok");
}

#[test]
fn ignores_properties_of_alarms_inside_an_event() {
    let p = parse(&cal("BEGIN:VEVENT
UID:al-1
DTSTART:20270111T080000Z
SUMMARY:Exam
BEGIN:VALARM
ACTION:DISPLAY
SUMMARY:Reminder text
DTSTART:20270101T000000Z
END:VALARM
END:VEVENT
"))
    .unwrap();
    assert_eq!(p.events[0].title, "Exam");
    assert_eq!(p.events[0].start, utc(2027, 1, 11, 8, 0));
}

#[test]
fn ignores_todos_and_time_zone_definitions() {
    let p = parse(&cal("BEGIN:VTIMEZONE
TZID:Europe/Amsterdam
BEGIN:STANDARD
DTSTART:19701025T030000
END:STANDARD
END:VTIMEZONE
BEGIN:VTODO
UID:t-1
DTSTART:20270111T080000Z
END:VTODO
"))
    .unwrap();
    assert!(p.events.is_empty());
    assert_eq!(p.skipped, Skipped::default());
}

#[test]
fn accepts_lf_line_endings_a_bom_and_quoted_parameters() {
    let text = "\u{feff}BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:q-1\nDTSTART:20270111T080000Z\n\
                LOCATION;ALTREP=\"http://example.com/a:b\":Lab\nEND:VEVENT\nEND:VCALENDAR\n";
    let p = parse(text).unwrap();
    assert_eq!(p.events[0].location, "Lab");
}

#[test]
fn derives_a_stable_id_when_the_event_has_none() {
    let text = cal("BEGIN:VEVENT
DTSTART:20270111T080000Z
SUMMARY:Meeting
END:VEVENT
");
    let a = parse(&text).unwrap();
    let b = parse(&text).unwrap();
    assert!(a.events[0].uid.starts_with("no-uid:"));
    assert_eq!(a.events[0].uid, b.events[0].uid);
}

#[test]
fn cuts_long_text_and_drops_control_characters() {
    let long = "x".repeat(MAX_TEXT + 50);
    let p = parse(&cal(&format!(
        "BEGIN:VEVENT\nUID:l-1\nDTSTART:20270111T080000Z\nSUMMARY:{long}\nLOCATION:a\u{7}b\nEND:VEVENT\n"
    )))
    .unwrap();
    assert_eq!(p.events[0].title.chars().count(), MAX_TEXT);
    assert_eq!(p.events[0].location, "ab");
}

#[test]
fn refuses_what_is_not_a_calendar_or_too_large() {
    assert_eq!(parse("hello"), Err(IcsError::NotCalendar));
    assert_eq!(parse(""), Err(IcsError::NotCalendar));
    let big = "x".repeat(MAX_BYTES + 1);
    assert_eq!(parse(&big), Err(IcsError::TooLarge));
}

#[test]
fn durations() {
    assert_eq!(parse_duration("PT1H30M"), Some(Duration::minutes(90)));
    assert_eq!(parse_duration("P1DT2H"), Some(Duration::hours(26)));
    assert_eq!(parse_duration("P2W"), Some(Duration::weeks(2)));
    assert_eq!(parse_duration("PT45S"), Some(Duration::seconds(45)));
    assert_eq!(parse_duration("P"), None);
    assert_eq!(parse_duration("PT"), None);
    assert_eq!(parse_duration("P1H"), None);
    assert_eq!(parse_duration("PT5"), None);
    assert_eq!(parse_duration("P1M"), None);
    assert_eq!(parse_duration("-PT1H"), None);
}

#[test]
fn reads_the_calendar_name() {
    let text = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:Timetable\\, spring\r\nEND:VCALENDAR\r\n";
    assert_eq!(
        parse(text).unwrap().name.as_deref(),
        Some("Timetable, spring")
    );
    assert_eq!(parse(&cal("")).unwrap().name, None);
}
