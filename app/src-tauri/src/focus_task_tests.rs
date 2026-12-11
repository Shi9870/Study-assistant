use super::*;
use crate::sessions::{focus_completed_by_task, latest_focus, reassign_latest};
use crate::timer::{AwayReason, Timer, TimerConfig};

const SEC: Millis = 1000;

/// Short rounds so a test can run the timer through them.
fn timer() -> Timer {
    Timer::new(TimerConfig {
        focus_ms: 60 * SEC,
        short_break_ms: 30 * SEC,
        long_break_ms: 45 * SEC,
        long_break_every: 2,
        auto_start_focus: false,
    })
    .unwrap()
}

/// Ticks every second (well under the sleep gap) up to `to`.
fn run(t: &mut Timer, from: Millis, to: Millis) -> Vec<Event> {
    let mut events = Vec::new();
    let mut now = from;
    while now < to {
        now = (now + SEC).min(to);
        events.extend(t.tick(now));
    }
    events
}

fn task(db: &Db, title: &str) -> i64 {
    db.with(|c| {
        c.execute(
            "INSERT INTO tasks (title, rounds, priority, created_ms) VALUES (?1, 4, 'medium', 0)",
            [title],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

fn finish(db: &Db, id: i64) {
    db.with(|c| Ok(c.execute("UPDATE tasks SET done_ms = 1 WHERE id = ?1", [id])?))
        .unwrap();
}

fn delete(db: &Db, id: i64) {
    db.with(|c| Ok(c.execute("DELETE FROM tasks WHERE id = ?1", [id])?))
        .unwrap();
}

/// (kind, task_id) of every session row, in the order written.
fn rows(db: &Db) -> Vec<(String, Option<i64>)> {
    db.with(|c| {
        let mut stmt = c.prepare("SELECT kind, task_id FROM sessions ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
    .unwrap()
}

fn started(phase: Phase) -> Event {
    Event::PhaseStarted {
        phase,
        at: 0,
        ends_at: 1,
    }
}

fn completed(phase: Phase) -> Event {
    Event::PhaseCompleted {
        phase,
        at: 1,
        length_ms: 1,
    }
}

// ---- tagging -----------------------------------------------------------------

#[test]
fn a_round_keeps_the_task_it_started_with() {
    let mut r = Rounds {
        selected: Some(1),
        round: None,
    };
    assert_eq!(r.tag(&[started(Phase::Focus)]), [None]);
    // The choice changes while the round is on: the round still has 1.
    r.selected = Some(2);
    assert_eq!(
        r.tag(&[completed(Phase::Focus), started(Phase::ShortBreak)]),
        [Some(1), None]
    );
    assert_eq!(r.round, None);
    assert_eq!(r.tag(&[started(Phase::Focus)]), [None]);
    assert_eq!(r.round, Some(2));
}

#[test]
fn ended_early_and_interrupted_rounds_carry_their_task() {
    let mut r = Rounds {
        selected: Some(7),
        round: None,
    };
    let early = Event::FocusEndedEarly {
        at: 1,
        remaining_ms: 1,
        focused_ms: 1,
    };
    let slept = Event::FocusInterrupted {
        at: 1,
        slept_ms: 1,
        focused_ms: 1,
    };
    assert_eq!(r.tag(&[started(Phase::Focus), early]), [None, Some(7)]);
    assert_eq!(r.tag(&[started(Phase::Focus), slept]), [None, Some(7)]);
    assert_eq!(r.round, None);
}

#[test]
fn skipped_breaks_and_rounds_without_a_choice_carry_none() {
    let skipped = Event::BreakSkipped {
        phase: Phase::ShortBreak,
        at: 1,
        remaining_ms: 1,
    };
    let mut r = Rounds {
        selected: Some(3),
        round: Some(3),
    };
    assert_eq!(r.tag(std::slice::from_ref(&skipped)), [None]);
    assert_eq!(r.round, Some(3));

    let mut none = Rounds::default();
    assert_eq!(
        none.tag(&[started(Phase::Focus), completed(Phase::Focus), skipped]),
        [None, None, None]
    );
}

#[test]
fn several_rounds_in_one_batch_each_get_their_own_task() {
    let mut r = Rounds {
        selected: Some(2),
        round: Some(1),
    };
    let batch = [
        completed(Phase::Focus),
        started(Phase::ShortBreak),
        completed(Phase::ShortBreak),
        started(Phase::Focus),
        completed(Phase::Focus),
    ];
    assert_eq!(r.tag(&batch), [Some(1), None, None, None, Some(2)]);
}

#[test]
fn pausing_and_stepping_away_keep_the_round() {
    let db = Db::open_in_memory().unwrap();
    let a = task(&db, "讀論文");
    let focus = FocusTask::load(&db);
    focus.lock().selected = Some(a);
    let mut t = timer();
    let mut events = t.start(0).unwrap();
    events.extend(t.pause(10 * SEC).unwrap());
    events.extend(t.resume(20 * SEC).unwrap());
    events.extend(t.leave(30 * SEC, AwayReason::Bathroom, 60 * SEC).unwrap());
    events.extend(t.come_back(40 * SEC).unwrap());
    events.extend(run(&mut t, 40 * SEC, 120 * SEC));
    log_events(&focus, &db, &events).unwrap();
    assert_eq!(rows(&db), [("focusCompleted".to_string(), Some(a))]);
}

// ---- the lock during a round --------------------------------------------------------

#[test]
fn the_task_cannot_change_while_a_round_is_on() {
    let db = Db::open_in_memory().unwrap();
    let a = task(&db, "讀論文");
    let focus = FocusTask::load(&db);
    let mut t = timer();
    // Idle.
    assert!(focus.set(&db, t.state(), Some(a)).is_ok());
    t.start(0).unwrap();
    assert_eq!(
        focus.set(&db, t.state(), None),
        Err(FocusTaskError::InFocus),
        "running"
    );
    t.pause(SEC).unwrap();
    assert_eq!(
        focus.set(&db, t.state(), None),
        Err(FocusTaskError::InFocus),
        "paused"
    );
    t.resume(2 * SEC).unwrap();
    t.leave(3 * SEC, AwayReason::Meal, 60 * SEC).unwrap();
    assert_eq!(
        focus.set(&db, t.state(), None),
        Err(FocusTaskError::InFocus),
        "away"
    );
    t.come_back(4 * SEC).unwrap();
    assert_eq!(focus.lock().selected, Some(a));

    // Short break, then waiting for the next round: allowed.
    run(&mut t, 4 * SEC, 70 * SEC);
    assert!(focus.set(&db, t.state(), None).is_ok(), "short break");
    run(&mut t, 70 * SEC, 110 * SEC);
    assert!(focus.set(&db, t.state(), Some(a)).is_ok(), "awaiting start");
    // Second round ends in a long break: allowed.
    t.start(110 * SEC).unwrap();
    run(&mut t, 110 * SEC, 175 * SEC);
    assert!(focus.set(&db, t.state(), None).is_ok(), "long break");
}

// ---- the current task ----------------------------------------------------------------

#[test]
fn only_open_tasks_can_be_chosen() {
    let db = Db::open_in_memory().unwrap();
    let focus = FocusTask::load(&db);
    let idle = timer().state();
    let done = task(&db, "寫完了");
    finish(&db, done);
    assert_eq!(
        focus.set(&db, idle, Some(done)),
        Err(FocusTaskError::TaskDone)
    );
    assert_eq!(
        focus.set(&db, idle, Some(999)),
        Err(FocusTaskError::UnknownTask)
    );
    let a = task(&db, "讀論文");
    let chosen = focus.set(&db, idle, Some(a)).unwrap().unwrap();
    assert_eq!((chosen.id, chosen.title.as_str()), (a, "讀論文"));
    assert_eq!(focus.set(&db, idle, None), Ok(None));
    assert_eq!(focus.current(&db).unwrap(), None);
    assert_eq!(db.get_setting(SETTING_KEY).unwrap(), None);
}

#[test]
fn the_choice_survives_a_restart_while_its_task_is_open() {
    let db = Db::open_in_memory().unwrap();
    let a = task(&db, "讀論文");
    FocusTask::load(&db)
        .set(&db, timer().state(), Some(a))
        .unwrap();
    assert_eq!(FocusTask::load(&db).lock().selected, Some(a));
    finish(&db, a);
    assert_eq!(FocusTask::load(&db).lock().selected, None);
}

#[test]
fn a_task_done_or_deleted_after_being_chosen_reads_as_none() {
    let db = Db::open_in_memory().unwrap();
    let focus = FocusTask::load(&db);
    let idle = timer().state();
    for gone in [finish as fn(&Db, i64), delete] {
        let a = task(&db, "讀論文");
        focus.set(&db, idle, Some(a)).unwrap();
        gone(&db, a);
        assert_eq!(focus.current(&db).unwrap(), None);
        assert_eq!(focus.lock().selected, None);
        assert_eq!(db.get_setting(SETTING_KEY).unwrap(), None);
    }
}

#[test]
fn forgetting_another_task_keeps_the_choice() {
    let db = Db::open_in_memory().unwrap();
    let focus = FocusTask::load(&db);
    let (a, b) = (task(&db, "A"), task(&db, "B"));
    focus.set(&db, timer().state(), Some(a)).unwrap();
    focus.forget(&db, b).unwrap();
    assert_eq!(focus.lock().selected, Some(a));
    assert_eq!(db.get_setting(SETTING_KEY).unwrap(), Some(a.to_string()));
    focus.forget(&db, a).unwrap();
    assert_eq!(focus.lock().selected, None);
}

// ---- writing rows --------------------------------------------------------------------

#[test]
fn rows_carry_the_round_task_and_only_completions_count() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (task(&db, "A"), task(&db, "B"));
    let focus = FocusTask::load(&db);
    let mut t = timer();
    focus.set(&db, t.state(), Some(a)).unwrap();
    let mut events = t.start(0).unwrap();
    events.extend(run(&mut t, 0, 65 * SEC));
    log_events(&focus, &db, &events).unwrap();
    // Skip the break, choose B, end the next round early.
    log_events(&focus, &db, &t.skip_break(66 * SEC).unwrap()).unwrap();
    focus.set(&db, t.state(), Some(b)).unwrap();
    log_events(&focus, &db, &t.start(67 * SEC).unwrap()).unwrap();
    log_events(&focus, &db, &t.stop(80 * SEC).unwrap()).unwrap();
    // A round with no task.
    focus.set(&db, t.state(), None).unwrap();
    let mut events = t.start(81 * SEC).unwrap();
    events.extend(run(&mut t, 81 * SEC, 145 * SEC));
    log_events(&focus, &db, &events).unwrap();

    assert_eq!(
        rows(&db),
        [
            ("focusCompleted".to_string(), Some(a)),
            ("breakSkipped".to_string(), None),
            ("focusEndedEarly".to_string(), Some(b)),
            ("focusCompleted".to_string(), None),
        ]
    );
    assert_eq!(
        focus_completed_by_task(&db)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        [(a, 1)]
    );
}

#[test]
fn a_task_deleted_during_its_round_leaves_a_row_without_it() {
    let db = Db::open_in_memory().unwrap();
    let a = task(&db, "A");
    let focus = FocusTask::load(&db);
    let mut t = timer();
    focus.set(&db, t.state(), Some(a)).unwrap();
    log_events(&focus, &db, &t.start(0).unwrap()).unwrap();
    delete(&db, a);
    log_events(&focus, &db, &run(&mut t, 0, 65 * SEC)).unwrap();
    assert_eq!(rows(&db), [("focusCompleted".to_string(), None)]);
}

#[test]
fn deleting_a_task_keeps_its_rows_without_it() {
    let db = Db::open_in_memory().unwrap();
    let a = task(&db, "A");
    let focus = FocusTask::load(&db);
    focus.lock().round = Some(a);
    log_events(&focus, &db, &[completed(Phase::Focus)]).unwrap();
    delete(&db, a);
    assert_eq!(rows(&db), [("focusCompleted".to_string(), None)]);
    assert!(focus_completed_by_task(&db).unwrap().is_empty());
}

#[test]
fn rows_pointing_at_a_missing_task_are_not_counted() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO sessions (at_ms, local_date, kind, amount_ms, task_id)
                 VALUES (1, '2027-01-11', 'focusCompleted', 0, 42);
             PRAGMA foreign_keys = ON;",
        )?;
        Ok(())
    })
    .unwrap();
    assert!(focus_completed_by_task(&db).unwrap().is_empty());
    let latest = latest_focus(&db).unwrap().unwrap();
    assert_eq!((latest.task_id, latest.task_title), (None, None));
}

// ---- fixing the latest row's task -------------------------------------------------------

/// Writes one focus row of `kind` for `task`.
fn row(db: &Db, event: Event, task: Option<i64>) {
    let focus = FocusTask::load(db);
    focus.lock().round = task;
    log_events(&focus, db, &[event]).unwrap();
}

fn task_of(db: &Db, session: i64) -> Option<i64> {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT task_id FROM sessions WHERE id = ?1",
            [session],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

#[test]
fn the_latest_row_can_be_moved_to_another_task_and_only_its_task_changes() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (task(&db, "A"), task(&db, "B"));
    row(&db, completed(Phase::Focus), Some(a));
    let before = latest_focus(&db).unwrap().unwrap();
    assert_eq!(reassign_latest(&db, before.id, Some(b)).unwrap(), Ok(()));
    let after = latest_focus(&db).unwrap().unwrap();
    assert_eq!(
        (after.id, after.at_ms, &after.kind, after.focused_ms),
        (before.id, before.at_ms, &before.kind, before.focused_ms)
    );
    assert_eq!(
        (after.task_id, after.task_title.as_deref()),
        (Some(b), Some("B"))
    );
    let counts = focus_completed_by_task(&db).unwrap();
    assert_eq!((counts.get(&a), counts.get(&b)), (None, Some(&1)));
    // And to no task.
    assert_eq!(reassign_latest(&db, before.id, None).unwrap(), Ok(()));
    assert_eq!(task_of(&db, before.id), None);
}

#[test]
fn a_row_that_stopped_being_the_latest_cannot_be_changed() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (task(&db, "A"), task(&db, "B"));
    row(&db, completed(Phase::Focus), Some(a));
    // The window shows A as the latest...
    let shown = latest_focus(&db).unwrap().unwrap();
    // ...then the next round ends before the change is sent.
    row(&db, completed(Phase::Focus), Some(a));
    assert_eq!(
        reassign_latest(&db, shown.id, Some(b)).unwrap(),
        Err(ReassignError::NotLatest)
    );
    assert_eq!(task_of(&db, shown.id), Some(a));
    // Still refused later on.
    assert_eq!(
        reassign_latest(&db, shown.id, None).unwrap(),
        Err(ReassignError::NotLatest)
    );
    assert_eq!(task_of(&db, shown.id), Some(a));
}

#[test]
fn rounds_ended_early_or_interrupted_are_latest_rows_too_but_skipped_breaks_are_not() {
    let db = Db::open_in_memory().unwrap();
    let b = task(&db, "B");
    for event in [
        Event::FocusEndedEarly {
            at: 1,
            remaining_ms: 1,
            focused_ms: 1,
        },
        Event::FocusInterrupted {
            at: 1,
            slept_ms: 1,
            focused_ms: 1,
        },
    ] {
        row(&db, event, None);
        let latest = latest_focus(&db).unwrap().unwrap();
        assert_eq!(reassign_latest(&db, latest.id, Some(b)).unwrap(), Ok(()));
    }
    let focus_row = latest_focus(&db).unwrap().unwrap();
    row(
        &db,
        Event::BreakSkipped {
            phase: Phase::ShortBreak,
            at: 2,
            remaining_ms: 1,
        },
        None,
    );
    assert_eq!(latest_focus(&db).unwrap().unwrap().id, focus_row.id);
    assert_eq!(reassign_latest(&db, focus_row.id, None).unwrap(), Ok(()));
}

#[test]
fn the_new_task_must_exist_and_be_open() {
    let db = Db::open_in_memory().unwrap();
    let a = task(&db, "A");
    let done = task(&db, "寫完了");
    finish(&db, done);
    row(&db, completed(Phase::Focus), Some(a));
    let id = latest_focus(&db).unwrap().unwrap().id;
    assert_eq!(
        reassign_latest(&db, id, Some(done)).unwrap(),
        Err(ReassignError::TaskDone)
    );
    assert_eq!(
        reassign_latest(&db, id, Some(999)).unwrap(),
        Err(ReassignError::UnknownTask)
    );
    assert_eq!(task_of(&db, id), Some(a));
    assert_eq!(
        FocusTaskError::from(ReassignError::NotLatest),
        FocusTaskError::NotLatest
    );
}

#[test]
fn the_previous_row_can_be_fixed_while_the_next_round_runs() {
    let db = Db::open_in_memory().unwrap();
    let (a, b) = (task(&db, "A"), task(&db, "B"));
    let focus = FocusTask::load(&db);
    let mut t = timer();
    focus.set(&db, t.state(), Some(a)).unwrap();
    let mut events = t.start(0).unwrap();
    events.extend(run(&mut t, 0, 65 * SEC));
    log_events(&focus, &db, &events).unwrap();
    log_events(&focus, &db, &t.skip_break(66 * SEC).unwrap()).unwrap();
    log_events(&focus, &db, &t.start(67 * SEC).unwrap()).unwrap();
    assert!(early_end::in_focus(t.state()));

    let previous = latest_focus(&db).unwrap().unwrap();
    assert_eq!(reassign_latest(&db, previous.id, Some(b)).unwrap(), Ok(()));
    assert_eq!(task_of(&db, previous.id), Some(b));
    // The round in progress has no row yet and keeps its own task.
    assert_eq!(focus.lock().round, Some(a));
    log_events(&focus, &db, &run(&mut t, 67 * SEC, 130 * SEC)).unwrap();
    assert_eq!(latest_focus(&db).unwrap().unwrap().task_id, Some(a));
}

#[test]
fn nothing_to_fix_without_focus_rows() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(latest_focus(&db).unwrap(), None);
    assert_eq!(
        reassign_latest(&db, 1, None).unwrap(),
        Err(ReassignError::NotLatest)
    );
}
