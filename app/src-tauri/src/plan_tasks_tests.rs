use super::*;

fn input(title: &str, rounds: u32) -> TaskInput {
    TaskInput {
        title: title.into(),
        rounds,
        priority: Priority::Medium,
        deadline_date: None,
        deadline_time: None,
        profile_id: None,
        preferred: None,
    }
}

/// A profile the user made (not built in), so it can be deleted.
fn own_profile(db: &Db) -> i64 {
    db.with(|c| {
        c.execute(
            "INSERT INTO profiles (name, builtin, data) VALUES ('考試週', 0, '{}')",
            [],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

fn add_ok(db: &Db, t: TaskInput, now: Millis) -> i64 {
    add(db, &check(db, &t).unwrap(), now).unwrap()
}

#[test]
fn titles_are_cleaned_and_limited() {
    let db = Db::open_in_memory().unwrap();
    let t = check(&db, &input("  讀\u{7}論文 \n", 2)).unwrap();
    assert_eq!(t.title, "讀論文");
    assert_eq!(
        check(&db, &input("   ", 2)),
        Err(TaskError::InvalidTitle { max: MAX_TITLE })
    );
    assert!(check(&db, &input(&"字".repeat(100), 2)).is_ok());
    assert_eq!(
        check(&db, &input(&"字".repeat(101), 2)),
        Err(TaskError::InvalidTitle { max: MAX_TITLE })
    );
}

#[test]
fn rounds_are_one_to_a_hundred() {
    let db = Db::open_in_memory().unwrap();
    for bad in [0, 101] {
        assert_eq!(
            check(&db, &input("x", bad)),
            Err(TaskError::InvalidRounds { max: MAX_ROUNDS })
        );
    }
    assert!(check(&db, &input("x", 1)).is_ok());
    assert!(check(&db, &input("x", 100)).is_ok());
}

#[test]
fn deadlines_need_a_real_date_and_a_time_only_with_it() {
    let db = Db::open_in_memory().unwrap();
    let with = |date: Option<&str>, time: Option<&str>| {
        check(
            &db,
            &TaskInput {
                deadline_date: date.map(Into::into),
                deadline_time: time.map(Into::into),
                ..input("x", 1)
            },
        )
        .map(|t| (t.deadline_date, t.deadline_time))
    };
    assert_eq!(
        with(Some("2027-01-20"), Some("23:59")),
        Ok((Some("2027-01-20".into()), Some("23:59".into())))
    );
    assert_eq!(with(Some(" "), Some("")), Ok((None, None))); // empty means none
    assert_eq!(
        with(Some("2027-02-30"), None),
        Err(TaskError::InvalidDeadline)
    );
    assert_eq!(
        with(Some("20/1/2027"), None),
        Err(TaskError::InvalidDeadline)
    );
    assert_eq!(
        with(Some("2027-01-20"), Some("24:00")),
        Err(TaskError::InvalidDeadline)
    );
    assert_eq!(with(None, Some("09:00")), Err(TaskError::InvalidDeadline));
}

#[test]
fn a_profile_must_exist_and_deleting_it_clears_the_task_field() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(
        check(
            &db,
            &TaskInput {
                profile_id: Some(999),
                ..input("x", 1)
            }
        ),
        Err(TaskError::UnknownProfile)
    );
    let p = own_profile(&db);
    let id = add_ok(
        &db,
        TaskInput {
            profile_id: Some(p),
            preferred: Some(Preferred::Evening),
            priority: Priority::High,
            ..input("報告", 3)
        },
        5,
    );
    let t = get(&db, id).unwrap().unwrap();
    assert_eq!(t.profile_id, Some(p));
    assert_eq!(t.preferred, Some(Preferred::Evening));
    assert_eq!(t.priority, Priority::High);
    assert_eq!(t.created_ms, 5);

    crate::profiles::delete(&db, p).unwrap();
    assert_eq!(get(&db, id).unwrap().unwrap().profile_id, None);
}

#[test]
fn tasks_can_be_edited_marked_done_reopened_and_deleted() {
    let db = Db::open_in_memory().unwrap();
    let id = add_ok(&db, input("作業三", 2), 1);
    let edited = check(
        &db,
        &TaskInput {
            deadline_date: Some("2027-01-20".into()),
            ..input("作業三（含附錄）", 4)
        },
    )
    .unwrap();
    assert!(update(&db, id, &edited).unwrap());
    let t = get(&db, id).unwrap().unwrap();
    assert_eq!((t.title.as_str(), t.rounds), ("作業三（含附錄）", 4));
    assert_eq!(t.created_ms, 1); // editing keeps when it was made

    assert!(set_done(&db, id, true, 10).unwrap());
    assert!(set_done(&db, id, true, 20).unwrap());
    assert_eq!(get(&db, id).unwrap().unwrap().done_ms, Some(10)); // first time kept
    assert!(set_done(&db, id, false, 30).unwrap());
    assert_eq!(get(&db, id).unwrap().unwrap().done_ms, None);

    assert!(delete(&db, id).unwrap());
    assert_eq!(get(&db, id).unwrap(), None);
    // Gone: nothing to change.
    assert!(!update(&db, id, &edited).unwrap());
    assert!(!set_done(&db, id, true, 40).unwrap());
    assert!(!delete(&db, id).unwrap());
}

#[test]
fn the_list_puts_open_and_pressing_tasks_first() {
    let db = Db::open_in_memory().unwrap();
    let low = add_ok(
        &db,
        TaskInput {
            priority: Priority::Low,
            ..input("low", 1)
        },
        1,
    );
    let late = add_ok(
        &db,
        TaskInput {
            deadline_date: Some("2027-02-01".into()),
            ..input("late", 1)
        },
        2,
    );
    let soon = add_ok(
        &db,
        TaskInput {
            deadline_date: Some("2027-01-20".into()),
            ..input("soon", 1)
        },
        3,
    );
    let none = add_ok(&db, input("none", 1), 4);
    let high = add_ok(
        &db,
        TaskInput {
            priority: Priority::High,
            ..input("high", 1)
        },
        5,
    );
    let done_first = add_ok(&db, input("done first", 1), 6);
    let done_later = add_ok(&db, input("done later", 1), 7);
    set_done(&db, done_first, true, 100).unwrap();
    set_done(&db, done_later, true, 200).unwrap();

    let order: Vec<i64> = list(&db).unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(order, [high, soon, late, none, low, done_later, done_first]);
}

#[test]
fn the_database_refuses_what_check_would() {
    let db = Db::open_in_memory().unwrap();
    let bad = [
        "INSERT INTO tasks (title, rounds, priority, created_ms) VALUES ('x', 0, 'low', 0)",
        "INSERT INTO tasks (title, rounds, priority, created_ms) VALUES ('x', 1, 'urgent', 0)",
        "INSERT INTO tasks (title, rounds, priority, preferred, created_ms)
         VALUES ('x', 1, 'low', 'night', 0)",
        "INSERT INTO tasks (title, rounds, priority, deadline_time, created_ms)
         VALUES ('x', 1, 'low', '09:00', 0)",
    ];
    for sql in bad {
        assert!(db.with(|c| Ok(c.execute(sql, [])?)).is_err(), "{sql}");
    }
}

#[test]
fn unknown_fields_are_refused() {
    let json = r#"{"title":"x","rounds":1,"doneMs":5}"#;
    assert!(serde_json::from_str::<TaskInput>(json).is_err());
    let json = r#"{"title":"x","rounds":1,"priority":"urgent"}"#;
    assert!(serde_json::from_str::<TaskInput>(json).is_err());
    let json = r#"{"title":"x","rounds":1}"#;
    let t: TaskInput = serde_json::from_str(json).unwrap();
    assert_eq!(t.priority, Priority::Medium);
}
