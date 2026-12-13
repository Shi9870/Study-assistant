use super::*;

fn rule(keyword: &str, category: Category) -> Rule {
    Rule {
        keyword: keyword.into(),
        category,
    }
}

#[test]
fn first_matching_rule_wins_ignoring_case() {
    let rules = [
        rule("resit", Category::Hidden),
        rule("EXAMINATION", Category::Exam),
        rule("holiday", Category::Holiday),
    ];
    assert_eq!(
        classify("Algebra, Written examination", false, &rules),
        Category::Exam
    );
    assert_eq!(
        classify("Algebra, Resit Written examination", false, &rules),
        Category::Hidden
    );
    assert_eq!(classify("Summer Holiday", true, &rules), Category::Holiday);
    assert_eq!(matching_rule("Summer Holiday", &rules), Some(2));
}

#[test]
fn unmatched_events_take_time_unless_they_are_all_day() {
    let rules = [rule("exam", Category::Exam)];
    assert_eq!(classify("Lecture", false, &rules), Category::Busy);
    assert_eq!(classify("Kingsday", true, &rules), Category::Other);
    assert_eq!(matching_rule("Lecture", &rules), None);
    assert!(Category::Busy.takes_time() && Category::Exam.takes_time());
    assert!(!Category::Deadline.takes_time() && !Category::Holiday.takes_time());
    assert!(!Category::Other.takes_time() && !Category::Hidden.takes_time());
}

#[test]
fn matches_non_latin_text_and_ignores_empty_keywords() {
    let rules = [rule("", Category::Hidden), rule("考試", Category::Exam)];
    assert_eq!(classify("期中考試", false, &rules), Category::Exam);
    assert_eq!(matching_rule("期中考試", &rules), Some(1));
}

#[test]
fn categories_round_trip_and_unknown_ones_are_refused() {
    for c in [
        Category::Busy,
        Category::Exam,
        Category::Deadline,
        Category::Holiday,
        Category::Other,
        Category::Hidden,
    ] {
        assert_eq!(Category::parse(c.as_str()), Some(c));
        let json = serde_json::to_string(&c).unwrap();
        assert_eq!(json, format!("\"{}\"", c.as_str()));
    }
    assert_eq!(Category::parse("party"), None);
    assert!(serde_json::from_str::<Category>("\"party\"").is_err());
    assert!(
        serde_json::from_str::<Rule>(r#"{"keyword":"x","category":"'; DROP TABLE x;--"}"#).is_err()
    );
}

#[test]
fn validation_trims_and_refuses_bad_rules() {
    assert_eq!(
        validate(vec![rule("  exam\u{7} ", Category::Exam)]),
        Ok(vec![rule("exam", Category::Exam)])
    );
    assert_eq!(
        validate(vec![rule("\u{202E}期末\u{2069}", Category::Exam)]),
        Ok(vec![rule("期末", Category::Exam)])
    );
    assert_eq!(
        validate(vec![
            rule("ok", Category::Busy),
            rule("   ", Category::Busy)
        ]),
        Err(RuleError::EmptyKeyword { index: 1 })
    );
    assert_eq!(
        validate(vec![rule(&"x".repeat(MAX_KEYWORD + 1), Category::Busy)]),
        Err(RuleError::KeywordTooLong {
            index: 0,
            max: MAX_KEYWORD
        })
    );
    assert_eq!(
        validate(vec![rule("x", Category::Busy); MAX_RULES + 1]),
        Err(RuleError::TooMany { max: MAX_RULES })
    );
}

#[test]
fn rules_are_stored_in_order_and_replaced_as_a_whole() {
    let db = Db::open_in_memory().unwrap();
    assert!(load(&db).unwrap().is_empty());
    let first = vec![rule("b", Category::Exam), rule("a", Category::Holiday)];
    save(&db, &first).unwrap();
    assert_eq!(load(&db).unwrap(), first);
    let second = vec![rule("'); DROP TABLE calendar_rules; --", Category::Hidden)];
    save(&db, &second).unwrap();
    assert_eq!(load(&db).unwrap(), second);
}

#[test]
fn preview_groups_imported_titles_and_says_which_rule_decided() {
    use crate::calendar_store::{Target, import};
    use crate::ics::{Event, Parsed, Skipped, When};
    let db = Db::open_in_memory().unwrap();
    let ev = |uid: &str, title: &str, all_day: bool| Event {
        uid: uid.into(),
        title: title.into(),
        location: String::new(),
        start: if all_day {
            When::Date(chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap())
        } else {
            When::Utc(0)
        },
        end: if all_day {
            When::Date(chrono::NaiveDate::from_ymd_opt(2027, 1, 2).unwrap())
        } else {
            When::Utc(0)
        },
    };
    let parsed = Parsed {
        name: None,
        events: vec![
            ev("1", "Lecture", false),
            ev("2", "Lecture", false),
            ev("3", "Final exam", false),
            ev("4", "Holiday", true),
        ],
        skipped: Skipped::default(),
    };
    import(&db, Target::New("C".into()), &parsed, 0, |_| None).unwrap();
    let rules = [rule("exam", Category::Exam)];
    assert_eq!(
        preview(&db, &rules).unwrap(),
        vec![
            TitleGroup {
                title: "Lecture".into(),
                all_day: false,
                count: 2,
                category: Category::Busy,
                rule: None,
            },
            TitleGroup {
                title: "Final exam".into(),
                all_day: false,
                count: 1,
                category: Category::Exam,
                rule: Some(0),
            },
            TitleGroup {
                title: "Holiday".into(),
                all_day: true,
                count: 1,
                category: Category::Other,
                rule: None,
            },
        ]
    );
}
