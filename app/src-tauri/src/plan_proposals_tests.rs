use super::*;
use crate::plan_settings::{Exception, Prefs, Protected, ProtectedDays};
use crate::plan_tasks::{Priority, TaskInput};
use crate::services::Window;

/// A Monday. Times are on this machine's clock, as the app's are.
fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 1, 11).unwrap()
}

fn morning() -> Millis {
    local_midnight(today(), &local_instant)
}

/// A database with the built-in profiles, as the app has after starting.
fn new_db() -> Db {
    let db = Db::open_in_memory().unwrap();
    profiles::seed_builtins(&db).unwrap();
    db
}

fn task(db: &Db, title: &str, rounds: u32) -> i64 {
    let t = TaskInput {
        title: title.into(),
        rounds,
        priority: Priority::Medium,
        deadline_date: None,
        deadline_time: None,
        profile_id: None,
        preferred: None,
    };
    plan_tasks::add(db, &plan_tasks::check(db, &t).unwrap(), 1).unwrap()
}

fn setup(rounds: u32) -> (Db, PendingProposal, i64) {
    let db = new_db();
    let id = task(&db, "讀論文", rounds);
    (db, PendingProposal::default(), id)
}

fn stored_rounds(db: &Db) -> u32 {
    blocks(db).unwrap().iter().map(|b| b.rounds).sum()
}

/// A session row of `kind` for `task`; returns its id.
fn session(db: &Db, kind: &str, task: Option<i64>) -> i64 {
    db.with(|c| {
        c.execute(
            "INSERT INTO sessions (at_ms, local_date, kind, amount_ms, focused_ms, task_id)
             VALUES (1, '2027-01-10', ?1, 0, 1500000, ?2)",
            params![kind, task],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

fn block(id: i64, task_id: i64, start_ms: Millis, end_ms: Millis, rounds: u32) -> PlanBlock {
    PlanBlock {
        id,
        task_id,
        start_ms,
        end_ms,
        rounds,
    }
}

/// (task, rounds left) of each task the planner would get at `now`.
fn rounds_left(db: &Db, planned: &[PlanBlock], now: Millis) -> Vec<(i64, u32)> {
    let progress = plan_progress::progress_all(db).unwrap();
    engine_tasks(
        db,
        &plan_tasks::list(db).unwrap(),
        planned,
        &progress,
        now,
        &local_instant,
    )
    .iter()
    .map(|t| (t.id, t.rounds_left))
    .collect()
}

fn store_block(db: &Db, task_id: i64, start_ms: Millis, end_ms: Millis) {
    db.with(|c| {
        Ok(c.execute(
            "INSERT INTO plan_blocks (task_id, start_ms, end_ms, rounds, reasons, confirmed_ms)
             VALUES (?1, ?2, ?3, 1, '[]', 0)",
            params![task_id, start_ms, end_ms],
        )?)
    })
    .unwrap();
}

/// Every day kept whole: nothing can be planned.
fn whole_day() -> Protected {
    Protected {
        name: "休息".into(),
        days: ProtectedDays::Every,
        start_min: 0,
        end_min: 24 * 60,
        keep_min: 24 * 60,
    }
}

#[test]
fn the_planner_keeps_the_saved_protected_times() {
    let (db, _, id) = setup(2);
    assert!(!propose(&db, morning(), today()).unwrap().blocks.is_empty());
    plan_settings::save_protected(&db, &[whole_day()]).unwrap();
    let p = propose(&db, morning(), today()).unwrap();
    assert!(p.blocks.is_empty(), "{p:?}");
    assert_eq!(p.shortfalls[0].task_id, id);
}

#[test]
fn accepting_every_block_stores_them_and_clears_the_proposal() {
    let (db, pending, id) = setup(6);
    let p = make(&db, &pending, morning(), today()).unwrap();
    assert!(p.blocks.len() >= 2, "{p:?}");
    let all: Vec<usize> = (0..p.blocks.len()).collect();
    assert_eq!(
        accept(&db, &pending, &all, morning(), today()),
        Ok(p.blocks.len())
    );

    let stored = blocks(&db).unwrap();
    assert_eq!(stored.len(), p.blocks.len());
    for (s, b) in stored.iter().zip(&p.blocks) {
        assert_eq!(
            (s.task_id, s.start_ms, s.end_ms, s.rounds),
            (id, b.start_ms, b.end_ms, b.rounds)
        );
    }
    assert_eq!(stored_rounds(&db), 6);
    // Nothing waits any more.
    assert_eq!(
        accept(&db, &pending, &[0], morning(), today()),
        Err(PlanError::NoProposal)
    );
    assert!(!reject(&pending));
    // The task is fully planned, so the next proposal has nothing for it.
    let again = make(&db, &pending, morning(), today()).unwrap();
    assert!(
        again.blocks.is_empty() && again.shortfalls.is_empty(),
        "{again:?}"
    );
}

#[test]
fn reasons_are_kept_with_the_block() {
    let (db, pending, _) = setup(2);
    let p = make(&db, &pending, morning(), today()).unwrap();
    accept(&db, &pending, &[0], morning(), today()).unwrap();
    let reasons: String = db
        .with(|c| Ok(c.query_row("SELECT reasons FROM plan_blocks", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(
        reasons,
        serde_json::to_string(&p.blocks[0].reasons).unwrap()
    );
}

#[test]
fn only_the_chosen_blocks_are_accepted() {
    let (db, pending, _) = setup(8);
    let p = make(&db, &pending, morning(), today()).unwrap();
    assert!(p.blocks.len() >= 2, "{p:?}");
    accept(&db, &pending, &[1], morning(), today()).unwrap();
    let stored = blocks(&db).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        (stored[0].start_ms, stored[0].rounds),
        (p.blocks[1].start_ms, p.blocks[1].rounds)
    );
    // The rest is planned again around the accepted block.
    let again = make(&db, &pending, morning(), today()).unwrap();
    let planned: u32 = again.blocks.iter().map(|b| b.rounds).sum();
    let missing: u32 = again.shortfalls.iter().map(|s| s.missing).sum();
    assert_eq!(planned + missing, 8 - p.blocks[1].rounds);
    assert!(
        again
            .blocks
            .iter()
            .all(|b| b.end_ms <= stored[0].start_ms || b.start_ms >= stored[0].end_ms)
    );
}

#[test]
fn a_bad_choice_writes_nothing() {
    for chosen in [vec![], vec![0, 0], vec![99]] {
        let (db, pending, _) = setup(4);
        make(&db, &pending, morning(), today()).unwrap();
        assert_eq!(
            accept(&db, &pending, &chosen, morning(), today()),
            Err(PlanError::InvalidSelection),
            "{chosen:?}"
        );
        assert!(blocks(&db).unwrap().is_empty());
        // The proposal is gone too; a new one has to be made.
        assert_eq!(
            accept(&db, &pending, &[0], morning(), today()),
            Err(PlanError::NoProposal)
        );
    }
}

#[test]
fn rejecting_drops_the_proposal() {
    let (db, pending, _) = setup(4);
    assert!(!reject(&pending));
    make(&db, &pending, morning(), today()).unwrap();
    assert!(reject(&pending));
    assert_eq!(
        accept(&db, &pending, &[0], morning(), today()),
        Err(PlanError::NoProposal)
    );
    assert!(blocks(&db).unwrap().is_empty());
}

/// A change made to the stored data after a proposal.
type Change = fn(&Db, i64);

/// Each change to what the proposal was made from makes it stale.
#[test]
fn any_change_makes_the_proposal_stale() {
    let changes: Vec<(&str, Change)> = vec![
        ("new task", |db, _| {
            task(db, "寫報告", 2);
        }),
        ("task edited", |db, id| {
            db.with(|c| Ok(c.execute("UPDATE tasks SET rounds = 5 WHERE id = ?1", [id])?))
                .unwrap();
        }),
        ("task done", |db, id| {
            plan_tasks::set_done(db, id, true, 2).unwrap();
        }),
        ("calendar event", |db, _| {
            db.with(|c| {
                c.execute(
                    "INSERT INTO calendars (name, imported_ms, manual) VALUES ('課表', 0, 1)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO calendar_events (calendar_id, uid, title, location, start_ms, end_ms)
                     VALUES (?1, 'u', '上課', '', 0, 1)",
                    [c.last_insert_rowid()],
                )?;
                Ok(())
            })
            .unwrap();
        }),
        ("calendar rule", |db, _| {
            db.with(|c| {
                Ok(c.execute(
                    "INSERT INTO calendar_rules (position, keyword, category) VALUES (0, '上課', 'busy')",
                    [],
                )?)
            })
            .unwrap();
        }),
        ("available time", |db, _| {
            let mut a = plan_settings::availability(db).unwrap();
            a.weekday = vec![Window {
                start_min: 18 * 60,
                end_min: 22 * 60,
            }];
            plan_settings::save_availability(db, &a).unwrap();
        }),
        ("limits", |db, _| {
            let p = Prefs {
                gap_min: 5,
                ..plan_settings::prefs(db).unwrap()
            };
            plan_settings::save_prefs(db, &p).unwrap();
        }),
        ("protected time", |db, _| {
            plan_settings::save_protected(db, &[whole_day()]).unwrap();
        }),
        ("date exception", |db, _| {
            let e = Exception {
                date: "2027-01-12".into(),
                windows: vec![],
            };
            plan_settings::set_exception(db, &e, today()).unwrap();
        }),
        ("confirmed plan", |db, id| {
            db.with(|c| {
                Ok(c.execute(
                    "INSERT INTO plan_blocks (task_id, start_ms, end_ms, rounds, reasons, confirmed_ms)
                     VALUES (?1, 1, 2, 1, '[]', 0)",
                    [id],
                )?)
            })
            .unwrap();
        }),
        ("active profile", |db, _| {
            db.set_setting(ACTIVE_KEY, "2").unwrap();
        }),
        ("profile timer", |db, _| {
            db.with(|c| Ok(c.execute("UPDATE profiles SET data = data || ' '", [])?))
                .unwrap();
        }),
        ("focus round for the task", |db, id| {
            session(db, "focusCompleted", Some(id));
        }),
        ("manual progress", |db, id| {
            plan_progress::adjust(db, id, 1, "補記", 2).unwrap();
        }),
    ];
    for (what, change) in changes {
        let (db, pending, id) = setup(4);
        make(&db, &pending, morning(), today()).unwrap();
        change(&db, id);
        let before = blocks(&db).unwrap().len();
        assert_eq!(
            accept(&db, &pending, &[0], morning(), today()),
            Err(PlanError::Stale),
            "{what}"
        );
        assert_eq!(blocks(&db).unwrap().len(), before, "{what}");
        assert_eq!(
            accept(&db, &pending, &[0], morning(), today()),
            Err(PlanError::NoProposal),
            "{what}"
        );
    }
}

#[test]
fn unrelated_settings_do_not_make_it_stale() {
    let (db, pending, _) = setup(4);
    make(&db, &pending, morning(), today()).unwrap();
    db.set_setting("theme", "dark").unwrap();
    assert_eq!(accept(&db, &pending, &[0], morning(), today()), Ok(1));
}

#[test]
fn a_proposal_from_another_day_is_stale() {
    let (db, pending, _) = setup(4);
    make(&db, &pending, morning(), today()).unwrap();
    let tomorrow = today() + Duration::days(1);
    assert_eq!(
        accept(&db, &pending, &[0], morning(), tomorrow),
        Err(PlanError::Stale)
    );
    assert!(blocks(&db).unwrap().is_empty());
}

#[test]
fn a_block_that_has_started_is_refused() {
    let (db, pending, _) = setup(8);
    let p = make(&db, &pending, morning(), today()).unwrap();
    let later = p.blocks[0].start_ms + 1;
    assert_eq!(
        accept(&db, &pending, &[0, 1], later, today()),
        Err(PlanError::Stale)
    );
    // All or nothing: the later block was not written either.
    assert!(blocks(&db).unwrap().is_empty());
}

#[test]
fn past_exceptions_do_not_make_every_proposal_stale() {
    let (db, pending, _) = setup(4);
    let yesterday = Exception {
        date: "2027-01-10".into(),
        windows: vec![],
    };
    plan_settings::set_exception(&db, &yesterday, today() - Duration::days(1)).unwrap();
    make(&db, &pending, morning(), today()).unwrap();
    assert_eq!(accept(&db, &pending, &[0], morning(), today()), Ok(1));
}

#[test]
fn deleting_a_task_removes_its_blocks() {
    let (db, pending, id) = setup(4);
    make(&db, &pending, morning(), today()).unwrap();
    accept(&db, &pending, &[0], morning(), today()).unwrap();
    assert!(plan_tasks::delete(&db, id).unwrap());
    assert!(blocks(&db).unwrap().is_empty());
}

#[test]
fn rounds_left_subtract_completed_rounds_and_blocks_not_yet_ended() {
    let db = new_db();
    let a = task(&db, "讀論文", 10);
    let b = task(&db, "寫報告", 2);
    plan_tasks::set_done(&db, b, true, 2).unwrap();
    // 2 completed rounds for the task and a manual +1: 3 completed. The
    // others do not count: an early end, and rounds that were for no task.
    session(&db, "focusCompleted", Some(a));
    session(&db, "focusCompleted", Some(a));
    session(&db, "focusEndedEarly", Some(a));
    session(&db, "focusCompleted", None);
    plan_progress::adjust(&db, a, 1, "補記", 5).unwrap();
    let now = 1_000;
    let planned = [
        // Ended (exactly now): holds nothing back.
        block(1, a, 0, now, 3),
        // Under way: all its rounds.
        block(2, a, now - 10, now + 10, 2),
        // Still to come.
        block(3, a, now + 100, now + 200, 1),
    ];
    // The done task is left out.
    assert_eq!(rounds_left(&db, &planned, now), [(a, 10 - 3 - 2 - 1)]);
    // Once the block under way has ended, its rounds are free again.
    assert_eq!(rounds_left(&db, &planned, now + 10), [(a, 10 - 3 - 1)]);
    assert_eq!(rounds_left(&db, &planned, now + 200), [(a, 10 - 3)]);
}

#[test]
fn rounds_left_never_go_below_zero() {
    let db = new_db();
    let full = task(&db, "讀論文", 4);
    for _ in 0..3 {
        session(&db, "focusCompleted", Some(full));
    }
    let over = task(&db, "寫報告", 2);
    plan_progress::adjust(&db, over, 5, "早就做完", 1).unwrap();
    let planned = [block(1, full, 100, 200, 2)];
    assert_eq!(rounds_left(&db, &planned, 0), [(full, 0), (over, 0)]);
}

#[test]
fn a_stored_total_below_zero_counts_as_nothing_done() {
    let db = new_db();
    let (t, other) = (task(&db, "讀論文", 4), task(&db, "寫報告", 2));
    let s = session(&db, "focusCompleted", Some(t));
    plan_progress::adjust(&db, t, -1, "算錯", 1).unwrap();
    crate::sessions::reassign_latest(&db, s, Some(other))
        .unwrap()
        .unwrap();
    // t: focus 0, manual −1, so 0 completed (not −1, which would give 5).
    assert_eq!(rounds_left(&db, &[], 0), [(t, 4), (other, 1)]);
}

#[test]
fn proposals_plan_only_what_is_left() {
    let (db, pending, id) = setup(4);
    session(&db, "focusCompleted", Some(id));
    plan_progress::adjust(&db, id, 1, "在圖書館沒開計時", 1).unwrap();
    let p = make(&db, &pending, morning(), today()).unwrap();
    assert_eq!(p.blocks.iter().map(|b| b.rounds).sum::<u32>(), 2);
    assert!(p.shortfalls.is_empty(), "{p:?}");
}

#[test]
fn a_round_moved_to_the_task_makes_it_stale() {
    let (db, pending, id) = setup(4);
    let s = session(&db, "focusCompleted", None);
    make(&db, &pending, morning(), today()).unwrap();
    crate::sessions::reassign_latest(&db, s, Some(id))
        .unwrap()
        .unwrap();
    assert_eq!(
        accept(&db, &pending, &[0], morning(), today()),
        Err(PlanError::Stale)
    );
}

#[test]
fn rounds_that_do_not_count_leave_it_valid() {
    let (db, pending, id) = setup(4);
    make(&db, &pending, morning(), today()).unwrap();
    session(&db, "focusCompleted", None);
    session(&db, "focusEndedEarly", Some(id));
    session(&db, "focusInterrupted", Some(id));
    session(&db, "breakSkipped", None);
    assert_eq!(accept(&db, &pending, &[0], morning(), today()), Ok(1));
}

#[test]
fn a_block_ending_after_the_proposal_makes_it_stale() {
    let minute = 60_000;
    for (accept_at, expected) in [
        (morning() + minute / 2, Ok(1)),
        (morning() + 2 * minute, Err(PlanError::Stale)),
    ] {
        let (db, pending, id) = setup(4);
        // Under way at the proposal, ends a minute later.
        store_block(&db, id, morning() - minute, morning() + minute);
        make(&db, &pending, morning(), today()).unwrap();
        assert_eq!(
            accept(&db, &pending, &[0], accept_at, today()),
            expected,
            "{accept_at}"
        );
    }
}

#[test]
fn tasks_use_their_own_profile_timer_or_the_active_one() {
    let db = new_db();
    let plain = task(&db, "讀論文", 2);
    let mut profile = profiles::list(&db).unwrap()[1].clone();
    profile.data.timer.focus_ms = 50 * 60_000;
    profile.data.timer.short_break_ms = 10 * 60_000;
    let data = serde_json::to_string(&profile.data).unwrap();
    db.with(|c| {
        Ok(c.execute(
            "UPDATE profiles SET data = ?1 WHERE id = ?2",
            params![data, profile.id],
        )?)
    })
    .unwrap();
    let other = TaskInput {
        title: "寫報告".into(),
        rounds: 2,
        priority: Priority::Medium,
        deadline_date: None,
        deadline_time: None,
        profile_id: profile.id,
        preferred: None,
    };
    let own = plan_tasks::add(&db, &plan_tasks::check(&db, &other).unwrap(), 1).unwrap();
    let active = profile_commands::active(&db).unwrap().data.timer;
    let tasks = engine_tasks(
        &db,
        &plan_tasks::list(&db).unwrap(),
        &[],
        &BTreeMap::new(),
        0,
        &local_instant,
    );
    let find = |id| tasks.iter().find(|t| t.id == id).unwrap();
    assert_eq!(find(plain).focus_ms, active.focus_ms);
    assert_eq!(find(own).focus_ms, profile.data.timer.focus_ms);
    assert_eq!(find(own).short_break_ms, profile.data.timer.short_break_ms);
}

#[test]
fn a_date_only_deadline_is_the_end_of_that_day() {
    let db = new_db();
    let id = task(&db, "讀論文", 2);
    let mut t = plan_tasks::get(&db, id).unwrap().unwrap();
    assert_eq!(deadline_ms(&t, &local_instant), None);
    t.deadline_date = Some("2027-01-12".into());
    assert_eq!(
        deadline_ms(&t, &local_instant),
        Some(local_midnight(today() + Duration::days(2), &local_instant))
    );
    t.deadline_time = Some("09:30".into());
    let wall = NaiveDate::from_ymd_opt(2027, 1, 12)
        .unwrap()
        .and_hms_opt(9, 30, 0)
        .unwrap();
    assert_eq!(deadline_ms(&t, &local_instant), local_instant(wall));
}

#[test]
fn a_deadline_in_a_skipped_hour_moves_to_the_next_real_time() {
    // Clocks jump from 02:00 to 03:00.
    let local = |dt: chrono::NaiveDateTime| {
        let skipped = dt.date() == NaiveDate::from_ymd_opt(2027, 3, 14).unwrap()
            && (2..3).contains(&chrono::Timelike::hour(&dt));
        (!skipped).then(|| dt.and_utc().timestamp_millis())
    };
    let db = new_db();
    let id = task(&db, "讀論文", 2);
    let mut t = plan_tasks::get(&db, id).unwrap().unwrap();
    t.deadline_date = Some("2027-03-14".into());
    t.deadline_time = Some("02:30".into());
    let three = NaiveDate::from_ymd_opt(2027, 3, 14)
        .unwrap()
        .and_hms_opt(3, 0, 0)
        .unwrap();
    assert_eq!(deadline_ms(&t, &local), local(three));
}

#[test]
fn the_week_shows_blocks_that_overlap_it_with_their_task() {
    let db = new_db();
    let a = task(&db, "讀論文", 4);
    let b = task(&db, "寫報告", 2);
    let insert = |task: i64, start: Millis, end: Millis| {
        db.with(|c| {
            Ok(c.execute(
                "INSERT INTO plan_blocks (task_id, start_ms, end_ms, rounds, reasons, confirmed_ms)
                 VALUES (?1, ?2, ?3, 1, '[]', 0)",
                params![task, start, end],
            )?)
        })
        .unwrap();
    };
    insert(a, 50, 100); // ends where the range starts
    insert(a, 90, 120); // runs into it
    insert(b, 150, 160);
    insert(b, 200, 260); // starts where it ends
    plan_tasks::set_done(&db, b, true, 2).unwrap();
    let shown = blocks_between(&db, 100, 200).unwrap();
    assert_eq!(
        shown
            .iter()
            .map(|v| (v.title.as_str(), v.start_ms, v.task_done))
            .collect::<Vec<_>>(),
        [("讀論文", 90, false), ("寫報告", 150, true)]
    );
}

#[test]
fn the_week_shows_why_each_block_is_there() {
    let (db, pending, _) = setup(2);
    let p = make(&db, &pending, morning(), today()).unwrap();
    assert!(!p.blocks[0].reasons.is_empty());
    accept(&db, &pending, &[0], morning(), today()).unwrap();
    let shown = blocks_between(&db, morning(), morning() + 14 * 86_400_000).unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].reasons, p.blocks[0].reasons);
}

#[test]
fn reasons_that_do_not_read_back_hide_nothing_else() {
    let db = new_db();
    let a = task(&db, "讀論文", 4);
    for (start, reasons) in [
        (100, "not json"),
        (200, r#"[{"type":"noSuchReason"}]"#),
        (300, r#"[{"type":"priority","priority":"high"}]"#),
    ] {
        db.with(|c| {
            Ok(c.execute(
                "INSERT INTO plan_blocks (task_id, start_ms, end_ms, rounds, reasons, confirmed_ms)
                 VALUES (?1, ?2, ?3, 1, ?4, 0)",
                params![a, start, start + 50, reasons],
            )?)
        })
        .unwrap();
    }
    let shown = blocks_between(&db, 0, 1_000).unwrap();
    assert_eq!(
        shown.iter().map(|v| v.reasons.clone()).collect::<Vec<_>>(),
        [
            vec![],
            vec![],
            vec![Reason::Priority {
                priority: Priority::High
            }],
        ]
    );
}

#[test]
fn every_reason_reads_back_as_it_was_written() {
    let all = vec![
        Reason::Priority {
            priority: Priority::Low,
        },
        Reason::Deadline { deadline_ms: 1_234 },
        Reason::Preferred {
            preferred: plan_tasks::Preferred::Evening,
        },
        Reason::PreferredFull {
            preferred: plan_tasks::Preferred::Morning,
        },
        Reason::AheadForDeadline { passed: vec![3, 4] },
    ];
    assert_eq!(stored_reasons(&serde_json::to_string(&all).unwrap()), all);
}

// ---- deleting a confirmed block --------------------------------------------------

#[test]
fn a_block_still_to_come_can_be_deleted_and_its_rounds_planned_again() {
    let (db, pending, id) = setup(6);
    let p = make(&db, &pending, morning(), today()).unwrap();
    let all: Vec<usize> = (0..p.blocks.len()).collect();
    accept(&db, &pending, &all, morning(), today()).unwrap();
    let before = blocks(&db).unwrap();
    assert!(before.len() >= 2);
    assert_eq!(rounds_left(&db, &before, morning()), [(id, 0)]);

    let gone = &before[0];
    assert_eq!(delete_block(&db, gone.id, morning()), Ok(()));
    let after = blocks(&db).unwrap();
    assert_eq!(after, before[1..]);
    // Its rounds are left to plan again; the task is untouched.
    assert_eq!(rounds_left(&db, &after, morning()), [(id, gone.rounds)]);
    assert_eq!(plan_tasks::list(&db).unwrap()[0].rounds, 6);
    // Gone already.
    assert_eq!(
        delete_block(&db, gone.id, morning()),
        Err(PlanError::UnknownBlock)
    );
}

#[test]
fn a_block_under_way_can_be_deleted_but_an_ended_one_stays() {
    let (db, _, id) = setup(2);
    let t = morning();
    store_block(&db, id, t, t + 1_500_000);
    store_block(&db, id, t + 3_600_000, t + 5_100_000);
    let ids: Vec<i64> = blocks(&db).unwrap().iter().map(|b| b.id).collect();
    // The first has ended at its end; the second is under way.
    assert_eq!(
        delete_block(&db, ids[0], t + 1_500_000),
        Err(PlanError::BlockEnded)
    );
    assert_eq!(delete_block(&db, ids[1], t + 3_600_000 + 1), Ok(()));
    let left: Vec<i64> = blocks(&db).unwrap().iter().map(|b| b.id).collect();
    assert_eq!(left, [ids[0]]);
    // One that has not begun can go, up to its last moment.
    store_block(&db, id, t + 7_200_000, t + 8_700_000);
    let third = blocks(&db).unwrap()[1].id;
    assert_eq!(delete_block(&db, third, t + 8_700_000 - 1), Ok(()));
}

#[test]
fn deleting_a_block_makes_a_waiting_proposal_stale() {
    let (db, pending, id) = setup(2);
    let t = morning();
    store_block(&db, id, t + 3_600_000, t + 5_100_000);
    let block = blocks(&db).unwrap()[0].id;
    make(&db, &pending, t, today()).unwrap();
    delete_block(&db, block, t).unwrap();
    assert_eq!(
        accept(&db, &pending, &[0], t, today()),
        Err(PlanError::Stale)
    );
}
