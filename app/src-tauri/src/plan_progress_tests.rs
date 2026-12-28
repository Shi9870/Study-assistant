use super::*;
use crate::sessions::reassign_latest;

fn new_db() -> Db {
    Db::open_in_memory().unwrap()
}

fn task(db: &Db, title: &str) -> i64 {
    db.with(|c| {
        c.execute(
            "INSERT INTO tasks (title, rounds, priority, created_ms) VALUES (?1, 6, 'medium', 0)",
            [title],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

/// A session row of `kind` on 2026-12-07 for `task_id`; returns its id.
fn session(db: &Db, kind: &str, task_id: Option<i64>) -> i64 {
    db.with(|c| {
        c.execute(
            "INSERT INTO sessions (at_ms, local_date, kind, amount_ms, focused_ms, task_id)
             VALUES (1, '2026-12-07', ?1, 0, 1500000, ?2)",
            params![kind, task_id],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

fn count(db: &Db, table: &str) -> i64 {
    db.with(|c| Ok(c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?))
        .unwrap()
}

fn of(db: &Db, id: i64) -> Progress {
    history(db, id).unwrap().unwrap().progress
}

fn p(task_id: i64, focus_rounds: u32, manual_rounds: i64, completed: u32) -> Progress {
    Progress {
        task_id,
        focus_rounds,
        manual_rounds,
        completed,
    }
}

#[test]
fn changes_add_up_with_completed_focus_rounds() {
    let db = new_db();
    let t = task(&db, "讀論文");
    session(&db, "focusCompleted", Some(t));
    session(&db, "focusCompleted", Some(t));
    // Only completed rounds that were for this task count.
    session(&db, "focusEndedEarly", Some(t));
    session(&db, "focusInterrupted", Some(t));
    session(&db, "focusCompleted", None);
    session(&db, "breakSkipped", None);
    assert_eq!(of(&db, t), p(t, 2, 0, 2));

    assert_eq!(adjust(&db, t, 3, "在圖書館沒開計時", 10), Ok(p(t, 2, 3, 5)));
    assert_eq!(adjust(&db, t, -1, "多算了一輪", 20), Ok(p(t, 2, 2, 4)));
    assert_eq!(adjust(&db, t, 1, "補記", 30), Ok(p(t, 2, 3, 5)));
    assert_eq!(of(&db, t), p(t, 2, 3, 5));
}

#[test]
fn progress_all_lists_every_task_in_id_order() {
    let db = new_db();
    let a = task(&db, "a");
    let b = task(&db, "b");
    let c = task(&db, "c");
    session(&db, "focusCompleted", Some(c));
    adjust(&db, a, 2, "r", 1).unwrap();
    db.with(|c| Ok(c.execute("UPDATE tasks SET done_ms = 5 WHERE id = ?1", [b])?))
        .unwrap();
    let all = progress_all(&db).unwrap();
    assert_eq!(
        all.into_values().collect::<Vec<_>>(),
        [p(a, 0, 2, 2), p(b, 0, 0, 0), p(c, 1, 0, 1)]
    );
}

#[test]
fn the_change_must_be_nonzero_and_at_most_100_either_way() {
    let db = new_db();
    let t = task(&db, "t");
    for bad in [0, 101, -101, i64::MAX, i64::MIN] {
        assert_eq!(
            adjust(&db, t, bad, "r", 1),
            Err(ProgressError::InvalidDelta { max: 100 }),
            "{bad}"
        );
    }
    assert_eq!(adjust(&db, t, 100, "r", 1), Ok(p(t, 0, 100, 100)));
    assert_eq!(adjust(&db, t, -100, "r", 2), Ok(p(t, 0, 0, 0)));
    assert_eq!(count(&db, "progress_adjustments"), 2);
}

#[test]
fn reasons_are_cleaned_and_counted_in_code_points() {
    let db = new_db();
    let t = task(&db, "t");
    let bad = Err(ProgressError::InvalidReason { max: 200 });
    for reason in ["", "   ", "\n\t", "\u{202E}\u{2066}"] {
        assert_eq!(adjust(&db, t, 1, reason, 1), bad, "{reason:?}");
    }
    assert_eq!(adjust(&db, t, 1, &"字".repeat(201), 1), bad);
    // 200 emoji (one code point each) fit; 201 do not, though a UTF-16
    // count would already refuse 101 of them.
    assert_eq!(adjust(&db, t, 1, &"🍅".repeat(201), 1), bad);
    assert_eq!(count(&db, "progress_adjustments"), 0);

    adjust(&db, t, 1, &"🍅".repeat(200), 1).unwrap();
    adjust(&db, t, 1, &"字".repeat(200), 2).unwrap();
    adjust(&db, t, 1, "  補\n記\u{202E}一輪\u{7}  ", 3).unwrap();
    let reasons: Vec<String> = history(&db, t)
        .unwrap()
        .unwrap()
        .adjustments
        .into_iter()
        .map(|a| a.reason)
        .collect();
    assert_eq!(reasons, ["補記一輪", &"字".repeat(200), &"🍅".repeat(200)]);
}

#[test]
fn markup_in_a_reason_is_stored_as_typed() {
    let db = new_db();
    let t = task(&db, "t");
    let reason = r#"<script>alert(1)</script><img src=x onerror="alert(2)"> & 'x'"#;
    adjust(&db, t, 1, reason, 1).unwrap();
    assert_eq!(
        history(&db, t).unwrap().unwrap().adjustments[0].reason,
        reason
    );
}

#[test]
fn a_change_cannot_take_completed_rounds_below_zero() {
    let db = new_db();
    let t = task(&db, "t");
    session(&db, "focusCompleted", Some(t));
    assert_eq!(
        adjust(&db, t, -2, "r", 1),
        Err(ProgressError::BelowZero { completed: 1 })
    );
    assert_eq!(count(&db, "progress_adjustments"), 0);
    assert_eq!(adjust(&db, t, -1, "r", 2), Ok(p(t, 1, -1, 0)));
    assert_eq!(
        adjust(&db, t, -1, "r", 3),
        Err(ProgressError::BelowZero { completed: 0 })
    );
    assert_eq!(count(&db, "progress_adjustments"), 1);
}

#[test]
fn moving_a_round_away_never_shows_below_zero() {
    let db = new_db();
    let (t, other) = (task(&db, "t"), task(&db, "other"));
    let s = session(&db, "focusCompleted", Some(t));
    adjust(&db, t, -1, "這輪其實是別的", 1).unwrap();
    reassign_latest(&db, s, Some(other)).unwrap().unwrap();
    assert_eq!(of(&db, t), p(t, 0, -1, 0));
    assert_eq!(of(&db, other), p(other, 1, 0, 1));
    // The stored total is −1, so a further −1 is refused; +1 brings it to 0.
    assert_eq!(
        adjust(&db, t, -1, "r", 2),
        Err(ProgressError::BelowZero { completed: 0 })
    );
    assert_eq!(adjust(&db, t, 1, "r", 3), Ok(p(t, 0, 0, 0)));
}

#[test]
fn unknown_tasks_are_refused_and_done_ones_may_change() {
    let db = new_db();
    assert_eq!(adjust(&db, 99, 1, "r", 1), Err(ProgressError::UnknownTask));
    assert_eq!(history(&db, 99).unwrap(), None);
    let t = task(&db, "t");
    db.with(|c| Ok(c.execute("UPDATE tasks SET done_ms = 5 WHERE id = ?1", [t])?))
        .unwrap();
    assert_eq!(adjust(&db, t, 2, "做完才補記", 1), Ok(p(t, 0, 2, 2)));
}

#[test]
fn deleting_a_task_deletes_its_changes() {
    let db = new_db();
    let (t, keep) = (task(&db, "t"), task(&db, "keep"));
    adjust(&db, t, 1, "r", 1).unwrap();
    adjust(&db, t, 2, "r", 2).unwrap();
    adjust(&db, keep, 1, "r", 3).unwrap();
    db.with(|c| Ok(c.execute("DELETE FROM tasks WHERE id = ?1", [t])?))
        .unwrap();
    assert_eq!(count(&db, "progress_adjustments"), 1);
    assert_eq!(history(&db, keep).unwrap().unwrap().adjustments.len(), 1);
}

#[test]
fn changes_touch_neither_sessions_nor_weekly_stats() {
    use crate::stats::week;
    use chrono::NaiveDate;

    let db = new_db();
    let t = task(&db, "t");
    session(&db, "focusCompleted", Some(t));
    session(&db, "focusEndedEarly", None);
    let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    let before = week(&db, monday).unwrap();
    adjust(&db, t, 5, "r", 1).unwrap();
    adjust(&db, t, -2, "r", 2).unwrap();
    assert_eq!(count(&db, "sessions"), 2);
    assert_eq!(week(&db, monday).unwrap(), before);
}

#[test]
fn history_is_newest_first_with_time_and_reason() {
    let db = new_db();
    let t = task(&db, "t");
    adjust(&db, t, 2, "first", 100).unwrap();
    adjust(&db, t, -1, "second", 200).unwrap();
    let h = history(&db, t).unwrap().unwrap();
    assert_eq!(h.progress, p(t, 0, 1, 1));
    let got: Vec<_> = h
        .adjustments
        .iter()
        .map(|a| (a.task_id, a.delta_rounds, a.reason.as_str(), a.created_ms))
        .collect();
    assert_eq!(got, [(t, -1, "second", 200), (t, 2, "first", 100)]);
    assert!(h.adjustments[0].id > h.adjustments[1].id);
}

#[test]
fn the_table_itself_refuses_what_the_checks_refuse() {
    let db = new_db();
    let t = task(&db, "t");
    let insert = |delta: i64, reason: &str, task_id: i64| {
        db.with(|c| {
            Ok(c.execute(
                "INSERT INTO progress_adjustments (task_id, delta_rounds, reason, created_ms)
                 VALUES (?1, ?2, ?3, 0)",
                params![task_id, delta, reason],
            )?)
        })
    };
    assert!(insert(0, "r", t).is_err());
    assert!(insert(101, "r", t).is_err());
    assert!(insert(-101, "r", t).is_err());
    assert!(insert(1, "", t).is_err());
    assert!(insert(1, "   ", t).is_err());
    assert!(insert(1, "r", 999).is_err());
    assert_eq!(count(&db, "progress_adjustments"), 0);
    assert!(insert(1, "r", t).is_ok());
}

#[test]
fn errors_serialize_for_the_ui() {
    let json = |e: ProgressError| serde_json::to_value(e).unwrap();
    assert_eq!(
        json(ProgressError::BelowZero { completed: 3 }),
        serde_json::json!({ "type": "belowZero", "completed": 3 })
    );
    assert_eq!(
        json(ProgressError::InvalidReason { max: 200 }),
        serde_json::json!({ "type": "invalidReason", "max": 200 })
    );
}
