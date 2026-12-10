use super::*;
use crate::calendar_rules::{self, Category, Rule};
use crate::calendar_store::{OwnEvent, Target, add_own, check, delete, delete_own, import};
use crate::ics::{self, When};

/// Local time is UTC unless a test says otherwise.
fn as_utc(dt: NaiveDateTime) -> Option<Millis> {
    Some(dt.and_utc().timestamp_millis())
}

fn day(d: u32) -> NaiveDate {
    // 2027-01-11 is a Monday.
    NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
}

/// An instant, as UTC wall-clock time on 2027-01-`d`.
fn at(d: u32, h: u32, m: u32) -> Millis {
    day(d)
        .and_hms_opt(h, m, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

/// What happens at `now` (UTC): `sync` runs, as after every calendar change.
fn changed(db: &Db, now: Millis) {
    let today = chrono::DateTime::from_timestamp_millis(now)
        .unwrap()
        .date_naive();
    sync(db, today, now).unwrap();
}

fn eligible(db: &Db) -> Vec<NaiveDate> {
    eligible_between(db, day(10), day(25), as_utc)
        .unwrap()
        .into_iter()
        .collect()
}

/// The user's own all-day holiday from `first` to `last`, inclusive.
fn own_holiday(db: &Db, first: u32, last: u32) -> i64 {
    let e = OwnEvent {
        title: "Trip".into(),
        location: String::new(),
        category: Category::Holiday,
        all_day: true,
        start_ms: None,
        end_ms: None,
        start_date: Some(ymd(day(first))),
        end_date: Some(ymd(day(last + 1))),
    };
    add_own(db, &check(&e).unwrap()).unwrap()
}

/// An imported calendar with one all-day event per (uid, title, day).
fn school(events: &[(&str, &str, u32)]) -> ics::Parsed {
    ics::Parsed {
        name: Some("School".into()),
        events: events
            .iter()
            .map(|(uid, title, d)| ics::Event {
                uid: (*uid).into(),
                title: (*title).into(),
                location: String::new(),
                start: When::Date(day(*d)),
                end: When::Date(day(*d + 1)),
            })
            .collect(),
        skipped: ics::Skipped::default(),
    }
}

fn rule(keyword: &str, category: Category) -> Rule {
    Rule {
        keyword: keyword.into(),
        category,
    }
}

#[test]
fn a_holiday_set_before_its_day_counts() {
    let db = Db::open_in_memory().unwrap();
    own_holiday(&db, 15, 15);
    changed(&db, at(14, 23, 59));
    assert_eq!(eligible(&db), [day(15)]);
}

#[test]
fn a_holiday_set_on_its_day_counts_only_from_the_next_day() {
    let db = Db::open_in_memory().unwrap();
    own_holiday(&db, 15, 17);
    changed(&db, at(15, 0, 0)); // the very start of the 15th is too late for it
    assert_eq!(eligible(&db), [day(16), day(17)]);
}

#[test]
fn taking_a_holiday_away_restores_the_limits_at_once() {
    let db = Db::open_in_memory().unwrap();
    let id = own_holiday(&db, 15, 15);
    changed(&db, at(13, 12, 0));
    assert_eq!(eligible(&db), [day(15)]);
    // Gone from the calendar: no longer eligible, even before any sync.
    delete_own(&db, id).unwrap();
    assert!(eligible(&db).is_empty());
    changed(&db, at(15, 10, 0));
    assert!(eligible(&db).is_empty());
}

#[test]
fn deleting_and_adding_again_on_the_day_does_not_count_that_day() {
    let db = Db::open_in_memory().unwrap();
    let id = own_holiday(&db, 15, 16);
    changed(&db, at(13, 12, 0));
    delete_own(&db, id).unwrap();
    changed(&db, at(15, 10, 0));
    own_holiday(&db, 15, 16);
    changed(&db, at(15, 10, 1));
    assert_eq!(eligible(&db), [day(16)]);
}

#[test]
fn importing_the_same_calendar_again_keeps_the_first_time() {
    let db = Db::open_in_memory().unwrap();
    calendar_rules::save(&db, &[rule("break", Category::Holiday)]).unwrap();
    let p = school(&[("b1", "Spring break", 15), ("b2", "Spring break", 16)]);
    let id = import(&db, Target::New(String::new()), &p, 0, as_utc)
        .unwrap()
        .calendar
        .id;
    changed(&db, at(13, 12, 0));
    // Updated on the 15th with the same file: every event is replaced.
    import(&db, Target::Replace(id), &p, at(15, 9, 0), as_utc).unwrap();
    changed(&db, at(15, 9, 0));
    assert_eq!(eligible(&db), [day(15), day(16)]);

    // Deleting the calendar and importing it as a new one starts over.
    delete(&db, id).unwrap();
    changed(&db, at(15, 9, 30));
    import(&db, Target::New(String::new()), &p, at(15, 9, 31), as_utc).unwrap();
    changed(&db, at(15, 9, 31));
    assert_eq!(eligible(&db), [day(16)]);
}

#[test]
fn a_new_keyword_rule_counts_only_from_the_next_day() {
    let db = Db::open_in_memory().unwrap();
    let p = school(&[("l1", "Lecture", 15), ("l2", "Lecture", 16)]);
    import(&db, Target::New(String::new()), &p, 0, as_utc).unwrap();
    changed(&db, at(13, 12, 0));
    assert!(eligible(&db).is_empty()); // all-day without a rule: 其他

    // On the 15th the user turns every lecture into a holiday.
    calendar_rules::save(&db, &[rule("lecture", Category::Holiday)]).unwrap();
    changed(&db, at(15, 8, 0));
    assert_eq!(eligible(&db), [day(16)]);

    // Taking the rule back works at once.
    calendar_rules::save(&db, &[]).unwrap();
    assert!(eligible(&db).is_empty());

    // A rule hiding the event also takes it away at once.
    calendar_rules::save(&db, &[rule("lecture", Category::Holiday)]).unwrap();
    changed(&db, at(15, 8, 1));
    calendar_rules::save(
        &db,
        &[
            rule("lecture", Category::Hidden),
            rule("lecture", Category::Holiday),
        ],
    )
    .unwrap();
    assert!(eligible(&db).is_empty());
}

#[test]
fn the_day_begins_at_local_midnight() {
    let db = Db::open_in_memory().unwrap();
    own_holiday(&db, 15, 15);
    // 2027-01-14 20:00 UTC.
    changed(&db, at(14, 20, 0));
    let utc = eligible_between(&db, day(10), day(25), as_utc).unwrap();
    assert!(utc.contains(&day(15))); // UTC: still the 14th
    // UTC+8: it was already 04:00 on the 15th.
    let taipei = |dt: NaiveDateTime| Some((dt - Duration::hours(8)).and_utc().timestamp_millis());
    let local = eligible_between(&db, day(10), day(25), taipei).unwrap();
    assert!(!local.contains(&day(15)));
    // UTC-5: it was 15:00 on the 14th.
    let new_york = |dt: NaiveDateTime| Some((dt + Duration::hours(5)).and_utc().timestamp_millis());
    let local = eligible_between(&db, day(10), day(25), new_york).unwrap();
    assert!(local.contains(&day(15)));
}

/// UTC-3 until the 15th begins, when clocks jump from 00:00 to 01:00
/// (UTC-2): 00:xx on the 15th never happens.
fn skips_midnight(dt: NaiveDateTime) -> Option<Millis> {
    let jump = day(15).and_hms_opt(0, 0, 0).unwrap();
    let offset = if dt < jump {
        3
    } else if dt < jump + Duration::hours(1) {
        return None;
    } else {
        2
    };
    Some((dt + Duration::hours(offset)).and_utc().timestamp_millis())
}

#[test]
fn when_daylight_saving_skips_midnight_the_day_begins_at_the_first_real_minute() {
    // The day begins at 01:00 local, 03:00 UTC.
    let db = Db::open_in_memory().unwrap();
    own_holiday(&db, 15, 15);
    changed(&db, at(15, 2, 59)); // 23:59 on the 14th, local
    let set = eligible_between(&db, day(10), day(25), skips_midnight).unwrap();
    assert!(set.contains(&day(15)));

    let db = Db::open_in_memory().unwrap();
    own_holiday(&db, 15, 15);
    changed(&db, at(15, 3, 0)); // 01:00 on the 15th, local
    let set = eligible_between(&db, day(10), day(25), skips_midnight).unwrap();
    assert!(!set.contains(&day(15)));
}

#[test]
fn only_recent_and_coming_days_are_kept() {
    let db = Db::open_in_memory().unwrap();
    own_holiday(&db, 12, 12);
    own_holiday(&db, 20, 20);
    changed(&db, at(11, 12, 0));
    // Later: the 12th has passed and is dropped; the 20th keeps its time.
    changed(&db, at(16, 12, 0));
    let kept: Vec<String> = db
        .with(|c| {
            let mut stmt = c.prepare("SELECT date FROM holiday_marks ORDER BY date")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(kept, ["2027-01-20"]);
    assert_eq!(eligible(&db), [day(20)]);
}
