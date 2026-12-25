use super::*;

/// Local time is UTC unless a test says otherwise.
fn as_utc(dt: NaiveDateTime) -> Option<Millis> {
    Some(dt.and_utc().timestamp_millis())
}

/// 2027-01-11 is a Monday; the 16th and 17th are the weekend.
fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2027, 1, d).unwrap()
}

fn at(d: u32, h: u32, m: u32) -> Millis {
    day(d)
        .and_hms_opt(h, m, 0)
        .unwrap()
        .and_utc()
        .timestamp_millis()
}

fn w(sh: u16, sm: u16, eh: u16, em: u16) -> Window {
    Window {
        start_min: sh * 60 + sm,
        end_min: eh * 60 + em,
    }
}

/// 25-minute rounds with 5-minute breaks: 1 round 25, 2 rounds 55, 3 rounds
/// 85, 4 rounds 115 minutes.
fn task(id: i64, rounds: u32) -> EngineTask {
    EngineTask {
        id,
        rounds_left: rounds,
        priority: Priority::Medium,
        deadline: None,
        preferred: None,
        created_ms: id,
        focus_ms: 25 * MINUTE,
        short_break_ms: 5 * MINUTE,
    }
}

struct Setup {
    availability: Availability,
    exceptions: BTreeMap<NaiveDate, Vec<Window>>,
    holidays: BTreeSet<NaiveDate>,
    busy: Vec<(Millis, Millis)>,
    planned: Vec<Planned>,
    prefs: Prefs,
    protected: Vec<Protected>,
}

/// Weekdays 19:00-22:00; days off 09:00-12:00 and 14:00-18:00; the default
/// limits (8 a day, 10-minute gaps, 4 in a block, 60 free minutes, 45-minute
/// blocks), but events kept 10 minutes apart like the gap, as before the
/// buffer had its own setting. The buffer's own tests set it.
fn setup() -> Setup {
    Setup {
        availability: Availability::default(),
        exceptions: BTreeMap::new(),
        holidays: BTreeSet::new(),
        busy: vec![],
        planned: vec![],
        prefs: Prefs {
            event_buffer_min: 10,
            ..Prefs::default()
        },
        protected: vec![],
    }
}

impl Setup {
    fn plan_with(
        &self,
        now: Millis,
        today: NaiveDate,
        tasks: &[EngineTask],
        local: &impl Fn(NaiveDateTime) -> Option<Millis>,
    ) -> Proposal {
        plan(
            &Input {
                now,
                today,
                availability: &self.availability,
                exceptions: &self.exceptions,
                holidays: &self.holidays,
                busy: &self.busy,
                planned: &self.planned,
                prefs: self.prefs,
                protected: &self.protected,
                tasks,
            },
            local,
        )
    }

    /// Planned on Monday the 11th at 08:00 unless said otherwise.
    fn plan(&self, tasks: &[EngineTask]) -> Proposal {
        self.plan_with(at(11, 8, 0), day(11), tasks, &as_utc)
    }
}

/// (task, start, end, rounds) of each block.
fn spans(p: &Proposal) -> Vec<(i64, Millis, Millis, u32)> {
    p.blocks
        .iter()
        .map(|b| (b.task_id, b.start_ms, b.end_ms, b.rounds))
        .collect()
}

fn on(p: &Proposal, d: u32) -> Vec<(i64, Millis, Millis, u32)> {
    spans(p)
        .into_iter()
        .filter(|s| s.1 >= at(d, 0, 0) && s.1 < at(d + 1, 0, 0))
        .collect()
}

#[test]
fn nothing_to_plan_gives_an_empty_proposal() {
    assert_eq!(setup().plan(&[]), Proposal::default());
    assert_eq!(setup().plan(&[task(1, 0)]), Proposal::default());
}

#[test]
fn a_block_fills_the_daily_cap_and_keeps_the_free_time() {
    // 180 available minutes - 60 free = 120: 4 rounds (115 minutes).
    let p = setup().plan(&[task(1, 4)]);
    assert_eq!(spans(&p), [(1, at(11, 19, 0), at(11, 20, 55), 4)]);
    assert!(p.shortfalls.is_empty());
}

#[test]
fn rounds_continue_on_the_following_days() {
    // 10 rounds need three blocks of at most 4: 4, then the 6 left as 3 + 3.
    let p = setup().plan(&[task(1, 10)]);
    assert_eq!(
        spans(&p),
        [
            (1, at(11, 19, 0), at(11, 20, 55), 4),
            (1, at(12, 19, 0), at(12, 20, 25), 3),
            (1, at(13, 19, 0), at(13, 20, 25), 3),
        ]
    );
}

#[test]
fn today_starts_at_the_next_whole_five_minutes() {
    let s = setup();
    // 19:02: from 19:05; 175 - 60 = 115 minutes, exactly 4 rounds.
    let p = s.plan_with(at(11, 19, 2), day(11), &[task(1, 4)], &as_utc);
    assert_eq!(spans(&p), [(1, at(11, 19, 5), at(11, 21, 0), 4)]);
    // On the minute: from then.
    let p = s.plan_with(at(11, 19, 0), day(11), &[task(1, 1)], &as_utc);
    assert_eq!(spans(&p), [(1, at(11, 19, 0), at(11, 19, 25), 1)]);
    // Only what is left of today counts: at 21:00, 60 - 60 = nothing today.
    let p = s.plan_with(at(11, 21, 0), day(11), &[task(1, 1)], &as_utc);
    assert_eq!(spans(&p), [(1, at(12, 19, 0), at(12, 19, 25), 1)]);
}

#[test]
fn the_free_time_is_one_total_for_the_day_not_one_per_window() {
    let mut s = setup();
    s.prefs = Prefs {
        daily_max_rounds: 24,
        gap_min: 0,
        event_buffer_min: 0,
        block_max_rounds: 12,
        min_free_min: 60,
        min_block_min: 0,
    };
    let hour = EngineTask {
        focus_ms: 60 * MINUTE,
        short_break_ms: 0,
        ..task(1, 20)
    };
    // Saturday: 180 + 240 = 420 minutes, 360 may be planned.
    let p = s.plan_with(at(16, 8, 0), day(16), &[hour], &as_utc);
    assert_eq!(
        on(&p, 16),
        [
            (1, at(16, 9, 0), at(16, 12, 0), 3),
            (1, at(16, 14, 0), at(16, 17, 0), 3)
        ]
    );
}

#[test]
fn busy_events_and_gaps_shape_the_free_time() {
    let mut s = setup();
    s.busy = vec![(at(11, 19, 30), at(11, 20, 0))];
    let p = s.plan(&[task(1, 4)]);
    // 19:00-19:20 is too short; from 20:10 the cap is 180 - 30 - 60 = 90:
    // 3 rounds. The gap is not taken from the cap again.
    assert_eq!(
        spans(&p),
        [
            (1, at(11, 20, 10), at(11, 21, 35), 3),
            (1, at(12, 19, 0), at(12, 19, 25), 1),
        ]
    );
}

#[test]
fn blocks_of_one_task_keep_the_gap_between_them() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.prefs.block_max_rounds = 2;
    let p = s.plan(&[task(1, 4)]);
    assert_eq!(
        on(&p, 11),
        [
            (1, at(11, 19, 0), at(11, 19, 55), 2),
            (1, at(11, 20, 5), at(11, 21, 0), 2)
        ]
    );
}

#[test]
fn holidays_and_date_exceptions_choose_the_windows() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.holidays.insert(day(13)); // Wednesday: day-off windows
    s.exceptions.insert(day(14), vec![]); // Thursday: nothing
    s.exceptions.insert(day(15), vec![w(6, 0, 7, 0)]); // Friday: early only
    let p = s.plan_with(at(13, 8, 0), day(13), &[task(1, 30)], &as_utc);
    assert_eq!(on(&p, 13)[0].1, at(13, 9, 0));
    assert!(on(&p, 14).is_empty());
    assert_eq!(on(&p, 15), [(1, at(15, 6, 0), at(15, 6, 55), 2)]);
}

#[test]
fn a_preferred_time_comes_first_but_is_not_a_limit() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    let afternoon = EngineTask {
        preferred: Some(Preferred::Afternoon),
        ..task(1, 2)
    };
    let p = s.plan_with(at(16, 8, 0), day(16), &[afternoon], &as_utc);
    assert_eq!(spans(&p), [(1, at(16, 14, 0), at(16, 14, 55), 2)]);
    assert!(p.blocks[0].reasons.contains(&Reason::Preferred {
        preferred: Preferred::Afternoon
    }));

    // Days off have no evening time: it goes to the morning, and says so.
    let evening = EngineTask {
        preferred: Some(Preferred::Evening),
        ..task(1, 2)
    };
    let p = s.plan_with(at(16, 8, 0), day(16), &[evening], &as_utc);
    assert_eq!(spans(&p), [(1, at(16, 9, 0), at(16, 9, 55), 2)]);
    assert!(p.blocks[0].reasons.contains(&Reason::PreferredFull {
        preferred: Preferred::Evening
    }));
}

#[test]
fn a_whole_block_must_end_by_the_deadline() {
    let due = EngineTask {
        deadline: Some(at(11, 20, 0)),
        ..task(1, 4)
    };
    let p = setup().plan(&[due]);
    // 3 rounds would end at 20:25: only 2 fit.
    assert_eq!(spans(&p), [(1, at(11, 19, 0), at(11, 19, 55), 2)]);
    assert_eq!(
        p.shortfalls,
        [Shortfall {
            task_id: 1,
            placed: 2,
            missing: 2,
            by_deadline: true
        }]
    );
    assert!(p.blocks[0].reasons.contains(&Reason::Deadline {
        deadline_ms: at(11, 20, 0)
    }));
}

#[test]
fn higher_priority_goes_first_then_earlier_deadline_then_older() {
    let low_old = EngineTask {
        priority: Priority::Low,
        ..task(1, 4)
    };
    let high_new = EngineTask {
        priority: Priority::High,
        ..task(2, 4)
    };
    let p = setup().plan(&[low_old, high_new]);
    assert_eq!(on(&p, 11)[0].0, 2);
    assert_eq!(on(&p, 12)[0].0, 1);

    let later = EngineTask {
        deadline: Some(at(20, 0, 0)),
        ..task(3, 4)
    };
    let sooner = EngineTask {
        deadline: Some(at(19, 0, 0)),
        ..task(4, 4)
    };
    let none = task(5, 4);
    let p = setup().plan(&[none, later, sooner]);
    let firsts: Vec<i64> = (11..=13).map(|d| on(&p, d)[0].0).collect();
    assert_eq!(firsts, [4, 3, 5]);
}

#[test]
fn a_task_moves_ahead_to_meet_its_deadline() {
    let a = EngineTask {
        priority: Priority::High,
        ..task(1, 4)
    };
    let b = EngineTask {
        deadline: Some(at(11, 23, 59)),
        ..task(2, 2)
    };
    let p = setup().plan(&[a, b]);
    assert_eq!(
        on(&p, 11),
        [
            (2, at(11, 19, 0), at(11, 19, 55), 2),
            (1, at(11, 20, 5), at(11, 21, 0), 2)
        ]
    );
    assert!(
        p.blocks[0]
            .reasons
            .contains(&Reason::AheadForDeadline { passed: vec![1] })
    );
    // The task it passed keeps its own reasons and is planned later.
    assert!(p.blocks.iter().filter(|b| b.task_id == 1).all(|b| {
        !b.reasons
            .iter()
            .any(|r| matches!(r, Reason::AheadForDeadline { .. }))
    }));
    assert!(p.shortfalls.is_empty());
}

#[test]
fn no_move_that_would_break_a_deadline_already_met() {
    // A needs all of Monday and Tuesday to meet its own deadline.
    let a = EngineTask {
        priority: Priority::High,
        deadline: Some(at(12, 23, 59)),
        ..task(1, 8)
    };
    let b = EngineTask {
        deadline: Some(at(11, 23, 59)),
        ..task(2, 2)
    };
    let p = setup().plan(&[a, b]);
    assert!(p.blocks.iter().all(|b| b.task_id == 1));
    assert_eq!(
        p.shortfalls,
        [Shortfall {
            task_id: 2,
            placed: 0,
            missing: 2,
            by_deadline: true
        }]
    );
}

#[test]
fn what_does_not_fit_in_fourteen_days_is_reported() {
    let p = setup().plan(&[task(1, 100)]);
    let placed: u32 = p.blocks.iter().map(|b| b.rounds).sum();
    assert!(p.blocks.iter().all(|b| b.start_ms < at(25, 0, 0)));
    assert_eq!(
        p.shortfalls,
        [Shortfall {
            task_id: 1,
            placed,
            missing: 100 - placed,
            by_deadline: false
        }]
    );
}

#[test]
fn confirmed_blocks_take_room_and_count_against_the_limits() {
    let mut s = setup();
    s.planned = vec![Planned {
        start: at(11, 19, 0),
        end: at(11, 19, 55),
        rounds: 2,
    }];
    // 180 - 55 - 60 = 65 minutes left: 2 rounds, after the gap.
    let p = s.plan(&[task(1, 4)]);
    assert_eq!(on(&p, 11), [(1, at(11, 20, 5), at(11, 21, 0), 2)]);
    // A daily maximum of 3 leaves one round: 25 minutes, shorter than the
    // 45-minute block, so none today. With no minimum it is planned.
    s.prefs.daily_max_rounds = 3;
    let p = s.plan(&[task(1, 4)]);
    assert!(on(&p, 11).is_empty());
    s.prefs.min_block_min = 0;
    let p = s.plan(&[task(1, 4)]);
    assert_eq!(on(&p, 11), [(1, at(11, 20, 5), at(11, 20, 30), 1)]);
}

#[test]
fn a_block_takes_its_own_tasks_lengths() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    let long = EngineTask {
        focus_ms: 50 * MINUTE,
        short_break_ms: 10 * MINUTE,
        ..task(1, 2)
    };
    let p = s.plan(&[long]);
    assert_eq!(spans(&p), [(1, at(11, 19, 0), at(11, 20, 50), 2)]);
}

#[test]
fn a_window_past_midnight_belongs_to_the_day_it_starts() {
    let mut s = setup();
    s.availability.weekday = vec![w(22, 0, 1, 0)];
    s.prefs.daily_max_rounds = 4;
    let p = s.plan(&[task(1, 8)]);
    assert_eq!(
        spans(&p),
        [
            (1, at(11, 22, 0), at(11, 23, 55), 4),
            (1, at(12, 22, 0), at(12, 23, 55), 4)
        ]
    );
}

#[test]
fn days_and_windows_follow_local_time() {
    let s = setup();
    // UTC+8.
    let taipei = |dt: NaiveDateTime| Some((dt - Duration::hours(8)).and_utc().timestamp_millis());
    // 12:00Z is 20:00 on Monday in Taipei: 120 - 60 minutes left today.
    let p = s.plan_with(at(11, 12, 0), day(11), &[task(1, 2)], &taipei);
    assert_eq!(spans(&p), [(1, at(11, 12, 0), at(11, 12, 55), 2)]);
    // 17:00Z on Monday is already 01:00 on Tuesday there: Tuesday's 19:00.
    let p = s.plan_with(at(11, 17, 0), day(12), &[task(1, 1)], &taipei);
    assert_eq!(spans(&p), [(1, at(12, 11, 0), at(12, 11, 25), 1)]);
}

/// Clocks jump from 02:00 to 03:00 on Wednesday the 13th (UTC+0, then
/// UTC+1).
fn spring_forward(dt: NaiveDateTime) -> Option<Millis> {
    let jump = day(13).and_hms_opt(2, 0, 0).unwrap();
    let utc = |dt: NaiveDateTime| dt.and_utc().timestamp_millis();
    if dt < jump {
        Some(utc(dt))
    } else if dt < jump + Duration::hours(1) {
        None
    } else {
        Some(utc(dt - Duration::hours(1)))
    }
}

#[test]
fn a_daylight_saving_jump_shortens_the_window_to_real_time() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.prefs.gap_min = 0;
    let fifty = EngineTask {
        focus_ms: 50 * MINUTE,
        short_break_ms: 10 * MINUTE,
        ..task(1, 3)
    };
    // 01:00-04:00 on the wall is two real hours: 2 rounds (110 minutes), not 3.
    s.exceptions.insert(day(13), vec![w(1, 0, 4, 0)]);
    let p = s.plan_with(
        at(12, 23, 0),
        day(13),
        std::slice::from_ref(&fifty),
        &spring_forward,
    );
    assert_eq!(on(&p, 13)[0], (1, at(13, 1, 0), at(13, 2, 50), 2));
    // A window starting in the missing hour starts at the first real minute.
    s.exceptions.insert(day(13), vec![w(2, 30, 4, 0)]);
    let p = s.plan_with(at(12, 23, 0), day(13), &[fifty], &spring_forward);
    assert_eq!(on(&p, 13)[0], (1, at(13, 2, 0), at(13, 2, 50), 1));
}

#[test]
fn the_same_input_gives_the_same_proposal() {
    let tasks = [
        EngineTask {
            preferred: Some(Preferred::Evening),
            ..task(1, 5)
        },
        EngineTask {
            deadline: Some(at(13, 12, 0)),
            ..task(2, 3)
        },
        task(3, 7),
    ];
    let mut s = setup();
    s.busy = vec![(at(12, 19, 15), at(12, 20, 0))];
    assert_eq!(s.plan(&tasks), s.plan(&tasks));
    // The order the tasks come in does not matter.
    let mut reversed = tasks.to_vec();
    reversed.reverse();
    assert_eq!(s.plan(&tasks), s.plan(&reversed));
}

// ---- the shortest block, even splits, whole blocks first ---------------------

#[test]
fn a_gap_too_short_for_the_shortest_block_is_left_alone() {
    let mut s = setup();
    // 19:00-19:25 is free before the gap: room for one 25-minute round only.
    s.busy = vec![(at(11, 19, 35), at(11, 20, 0))];
    let p = s.plan(&[task(1, 4)]);
    // The cap is 180 - 25 - 60 = 95 minutes: 3 rounds from 20:10. The last
    // round is all that is left, so it goes on its own on Tuesday.
    assert_eq!(
        spans(&p),
        [
            (1, at(11, 20, 10), at(11, 21, 35), 3),
            (1, at(12, 19, 0), at(12, 19, 25), 1),
        ]
    );
    // With no minimum the short gap takes a round, as before.
    s.prefs.min_block_min = 0;
    assert_eq!(
        on(&s.plan(&[task(1, 4)]), 11)[0],
        (1, at(11, 19, 0), at(11, 19, 25), 1)
    );
}

#[test]
fn work_shorter_than_the_shortest_block_is_still_planned() {
    let p = setup().plan(&[task(1, 1)]);
    assert_eq!(spans(&p), [(1, at(11, 19, 0), at(11, 19, 25), 1)]);
    assert!(p.shortfalls.is_empty());
}

#[test]
fn limits_that_rule_out_the_minimum_lower_it() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // One round a block, 25 minutes: never 45, so 25 is the shortest.
    s.prefs.block_max_rounds = 1;
    let p = s.plan(&[task(1, 3)]);
    assert_eq!(
        on(&p, 11),
        [
            (1, at(11, 19, 0), at(11, 19, 25), 1),
            (1, at(11, 19, 35), at(11, 20, 0), 1),
            (1, at(11, 20, 10), at(11, 20, 35), 1),
        ]
    );
}

#[test]
fn rounds_are_split_into_even_blocks() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // 5 rounds at most 4 a block: 3 + 2, not 4 + 1.
    let p = s.plan(&[task(1, 5)]);
    assert_eq!(
        on(&p, 11),
        [
            (1, at(11, 19, 0), at(11, 20, 25), 3),
            (1, at(11, 20, 35), at(11, 21, 30), 2),
        ]
    );
    // 9 rounds on a day off with room for whole blocks: 3 + 3 + 3 (the
    // daily maximum raised, or it would cut the third block).
    s.prefs.daily_max_rounds = 12;
    let rounds: Vec<u32> = s
        .plan_with(at(16, 8, 0), day(16), &[task(1, 9)], &as_utc)
        .blocks
        .iter()
        .map(|b| b.rounds)
        .collect();
    assert_eq!(rounds, [3, 3, 3]);
}

#[test]
fn even_blocks_give_way_to_a_long_shortest_block() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // A 2-hour minimum: at most 4 rounds (115 minutes) is the shortest, so
    // 5 rounds are 4 + 1, the 1 being all that is left.
    s.prefs.min_block_min = 120;
    let p = s.plan(&[task(1, 5)]);
    assert_eq!(
        on(&p, 11),
        [
            (1, at(11, 19, 0), at(11, 20, 55), 4),
            (1, at(11, 21, 5), at(11, 21, 30), 1),
        ]
    );
}

#[test]
fn a_whole_block_goes_before_an_earlier_shorter_one() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // 19:00-19:55 fits 2 rounds, 20:30-22:00 fits all 3.
    s.busy = vec![(at(11, 20, 5), at(11, 20, 20))];
    let p = s.plan(&[task(1, 3)]);
    assert_eq!(spans(&p), [(1, at(11, 20, 30), at(11, 21, 55), 3)]);
}

#[test]
fn a_whole_block_goes_before_the_preferred_time() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // Saturday morning has 09:00-09:50 free: one round, not the whole 4.
    s.busy = vec![(at(16, 10, 0), at(16, 12, 0))];
    let morning = EngineTask {
        preferred: Some(Preferred::Morning),
        ..task(1, 4)
    };
    let p = s.plan_with(at(16, 8, 0), day(16), &[morning], &as_utc);
    assert_eq!(spans(&p), [(1, at(16, 14, 0), at(16, 15, 55), 4)]);
    assert!(p.blocks[0].reasons.contains(&Reason::PreferredFull {
        preferred: Preferred::Morning
    }));
}

#[test]
fn fifty_minute_rounds_meet_the_shortest_block_alone() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // 19:00-19:50 and 20:40-22:00 are free: neither fits 2 rounds (110).
    s.busy = vec![(at(11, 20, 0), at(11, 20, 30))];
    let fifty = EngineTask {
        focus_ms: 50 * MINUTE,
        short_break_ms: 10 * MINUTE,
        ..task(1, 2)
    };
    let p = s.plan(&[fifty]);
    assert_eq!(
        spans(&p),
        [
            (1, at(11, 19, 0), at(11, 19, 50), 1),
            (1, at(11, 20, 40), at(11, 21, 30), 1),
        ]
    );
}

#[test]
fn a_long_minimum_waits_for_room_for_the_longest_block() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // A 2-hour minimum is more than 4 rounds (115 minutes): 4 rounds is the
    // shortest. Monday's 19:00-20:25 fits only 3, so the 4 go to Tuesday.
    s.busy = vec![(at(11, 20, 35), at(11, 22, 0))];
    s.prefs.min_block_min = 120;
    let p = s.plan(&[task(1, 4)]);
    assert_eq!(spans(&p), [(1, at(12, 19, 0), at(12, 20, 55), 4)]);
}

#[test]
fn an_even_block_that_lasts_the_minimum_is_kept() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // A 1-hour minimum: 3 + 2 (85 then 55 minutes) beats 4 + 1; the 2 are
    // all that is left by then.
    let even = [
        (1, at(11, 19, 0), at(11, 20, 25), 3),
        (1, at(11, 20, 35), at(11, 21, 30), 2),
    ];
    s.prefs.min_block_min = 60;
    assert_eq!(on(&s.plan(&[task(1, 5)]), 11), even);
    // Exactly as long as the minimum (3 rounds, 85 minutes) still counts.
    s.prefs.min_block_min = 85;
    assert_eq!(on(&s.plan(&[task(1, 5)]), 11), even);
}

#[test]
fn a_block_exactly_as_long_as_the_minimum_is_allowed() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    // 2 rounds are 55 minutes, the minimum. 19:00-19:55 fits 2, and
    // 20:30-22:00 fits 3.
    s.prefs.min_block_min = 55;
    s.busy = vec![(at(11, 20, 5), at(11, 20, 20))];
    let p = s.plan(&[task(1, 6)]);
    assert_eq!(
        on(&p, 11),
        [
            (1, at(11, 19, 0), at(11, 19, 55), 2),
            (1, at(11, 20, 30), at(11, 21, 55), 3),
        ]
    );
}

// ---- the buffer around events ------------------------------------------------

#[test]
fn events_keep_the_buffer_and_blocks_keep_the_gap() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.prefs.event_buffer_min = 30;
    // A class 19:00-19:30: nothing until 20:00, 30 minutes after it. The two
    // tasks' blocks are then only the 10-minute gap apart.
    s.busy = vec![(at(11, 19, 0), at(11, 19, 30))];
    let p = s.plan(&[task(1, 2), task(2, 2)]);
    assert_eq!(
        on(&p, 11),
        [
            (1, at(11, 20, 0), at(11, 20, 55), 2),
            (2, at(11, 21, 5), at(11, 22, 0), 2),
        ]
    );
}

#[test]
fn the_buffer_is_kept_on_both_sides_of_an_event() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.prefs.event_buffer_min = 20;
    // A class 20:00-20:30: free 19:00-19:40 and 20:50-22:00. 19:00-19:40 is
    // too short for 2 rounds (55 minutes), so the block goes after the class.
    s.busy = vec![(at(11, 20, 0), at(11, 20, 30))];
    let p = s.plan(&[task(1, 2)]);
    assert_eq!(on(&p, 11), [(1, at(11, 20, 50), at(11, 21, 45), 2)]);
    // With 5 minutes, 19:00-19:55 fits it, ending 5 minutes before the class.
    s.prefs.event_buffer_min = 5;
    let p = s.plan(&[task(1, 2)]);
    assert_eq!(on(&p, 11), [(1, at(11, 19, 0), at(11, 19, 55), 2)]);
}

#[test]
fn a_short_break_between_classes_is_used_up_by_both_buffers() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.prefs.event_buffer_min = 15;
    s.prefs.min_block_min = 0;
    // Classes 19:00-19:40 and 20:20-21:00: of the 40 minutes between them,
    // 15 on each side leave 10, too short for a 25-minute round.
    s.busy = vec![
        (at(11, 19, 0), at(11, 19, 40)),
        (at(11, 20, 20), at(11, 21, 0)),
    ];
    let p = s.plan(&[task(1, 1)]);
    assert_eq!(on(&p, 11), [(1, at(11, 21, 15), at(11, 21, 40), 1)]);
}

#[test]
fn no_buffer_lets_a_block_touch_an_event() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.prefs.event_buffer_min = 0;
    s.busy = vec![(at(11, 19, 0), at(11, 19, 30))];
    let p = s.plan(&[task(1, 2)]);
    assert_eq!(on(&p, 11), [(1, at(11, 19, 30), at(11, 20, 25), 2)]);
}

#[test]
fn confirmed_blocks_keep_the_gap_not_the_buffer() {
    let mut s = setup();
    s.prefs.min_free_min = 0;
    s.prefs.event_buffer_min = 60;
    s.planned = vec![Planned {
        start: at(11, 19, 0),
        end: at(11, 19, 55),
        rounds: 2,
    }];
    let p = s.plan(&[task(1, 2)]);
    assert_eq!(on(&p, 11), [(1, at(11, 20, 5), at(11, 21, 0), 2)]);
}

// ---- protected time ------------------------------------------------------------

/// 11:30-13:30, at least 40 minutes in one piece.
fn lunch(days: ProtectedDays) -> Protected {
    Protected {
        name: "午餐".into(),
        days,
        start_min: 11 * 60 + 30,
        end_min: 13 * 60 + 30,
        keep_min: 40,
    }
}

fn kept(p: &Protected) -> Reason {
    Reason::Protected {
        name: p.name.clone(),
        start_min: p.start_min,
        end_min: p.end_min,
        keep_min: p.keep_min,
    }
}

fn protected_reasons(b: &Block) -> Vec<&Reason> {
    b.reasons
        .iter()
        .filter(|r| matches!(r, Reason::Protected { .. }))
        .collect()
}

#[test]
fn a_block_moves_later_to_keep_lunch() {
    let mut s = setup();
    s.availability.weekday = vec![w(10, 0, 18, 0)];
    let dinner = Protected {
        name: "晚餐".into(),
        start_min: 17 * 60 + 30,
        end_min: 19 * 60 + 30,
        ..lunch(ProtectedDays::Every)
    };
    s.protected = vec![lunch(ProtectedDays::Every), dinner];
    let p = s.plan(&[task(1, 4), task(2, 4)]);
    // The first leaves 11:55-13:30. The second could start at 12:05 after
    // the gap, but then only 10 minutes are left; from 12:35 lunch keeps
    // 11:55-12:35, the gap after the first block included.
    assert_eq!(
        spans(&p),
        [
            (1, at(11, 10, 0), at(11, 11, 55), 4),
            (2, at(11, 12, 35), at(11, 14, 30), 4),
        ]
    );
    assert!(protected_reasons(&p.blocks[0]).is_empty());
    // Only the time that moved it is named.
    assert_eq!(
        protected_reasons(&p.blocks[1]),
        [&kept(&lunch(ProtectedDays::Every))]
    );
}

#[test]
fn a_range_as_long_as_its_minutes_is_kept_whole() {
    let mut s = setup();
    s.availability.weekday = vec![w(11, 0, 18, 0)];
    s.protected = vec![Protected {
        name: String::new(),
        days: ProtectedDays::Every,
        start_min: 12 * 60,
        end_min: 13 * 60,
        keep_min: 60,
    }];
    let p = s.plan(&[task(1, 4), task(2, 2)]);
    // 11:00-12:55 would run into it: the first starts at 13:00. The second
    // ends by 12:00, so it fits before.
    assert_eq!(
        spans(&p),
        [
            (2, at(11, 11, 0), at(11, 11, 55), 2),
            (1, at(11, 13, 0), at(11, 14, 55), 4),
        ]
    );
    assert!(protected_reasons(&p.blocks[0]).is_empty());
    assert_eq!(protected_reasons(&p.blocks[1]).len(), 1);
}

#[test]
fn a_protected_time_is_kept_on_its_days() {
    // A block from 11:00 would leave 35 minutes; from 12:10 it leaves 40.
    let monday = |days: ProtectedDays, change: &dyn Fn(&mut Setup)| {
        let mut s = setup();
        s.availability.weekday = vec![w(11, 0, 18, 0)];
        s.availability.day_off = vec![w(11, 0, 18, 0)];
        s.protected = vec![lunch(days)];
        change(&mut s);
        spans(&s.plan(&[task(1, 4)]))[0].1
    };
    let none = |_: &mut Setup| {};
    assert_eq!(monday(ProtectedDays::Every, &none), at(11, 12, 10));
    assert_eq!(monday(ProtectedDays::Weekday, &none), at(11, 12, 10));
    assert_eq!(monday(ProtectedDays::DayOff, &none), at(11, 11, 0));
    // A calendar holiday is a day off.
    let holiday = |s: &mut Setup| {
        s.holidays.insert(day(11));
    };
    assert_eq!(monday(ProtectedDays::DayOff, &holiday), at(11, 12, 10));
    assert_eq!(monday(ProtectedDays::Weekday, &holiday), at(11, 11, 0));
    // A date with other times is still a weekday.
    let other_times = |s: &mut Setup| {
        s.availability.weekday = vec![w(19, 0, 22, 0)];
        s.exceptions.insert(day(11), vec![w(11, 0, 18, 0)]);
    };
    assert_eq!(monday(ProtectedDays::Weekday, &other_times), at(11, 12, 10));

    // Saturday the 16th.
    let saturday = |days: ProtectedDays| {
        let mut s = setup();
        s.availability.day_off = vec![w(11, 0, 18, 0)];
        s.protected = vec![lunch(days)];
        spans(&s.plan_with(at(16, 8, 0), day(16), &[task(1, 4)], &as_utc))[0].1
    };
    assert_eq!(saturday(ProtectedDays::DayOff), at(16, 12, 10));
    assert_eq!(saturday(ProtectedDays::Weekday), at(16, 11, 0));
}

#[test]
fn a_protected_time_already_too_short_takes_no_new_block() {
    let mut s = setup();
    s.availability.weekday = vec![w(9, 0, 18, 0)];
    // With its buffer the class takes 10:50-13:20: lunch has 10 minutes.
    s.busy = vec![(at(11, 11, 0), at(11, 13, 10))];
    s.protected = vec![lunch(ProtectedDays::Every)];
    let p = s.plan(&[task(1, 4), task(2, 3)]);
    // Nothing goes into 13:20-13:30; outside the range is planned as usual.
    assert_eq!(
        spans(&p),
        [
            (2, at(11, 9, 0), at(11, 10, 25), 3),
            (1, at(11, 13, 30), at(11, 15, 25), 4),
        ]
    );
    assert_eq!(protected_reasons(&p.blocks[1]).len(), 1);
}

#[test]
fn today_only_the_rest_of_the_range_counts() {
    let mut s = setup();
    s.availability.weekday = vec![w(9, 0, 18, 0)];
    s.protected = vec![lunch(ProtectedDays::Every)];
    // At 13:00 only 30 minutes are left of it: nothing more goes in.
    let p = s.plan_with(at(11, 13, 0), day(11), &[task(1, 1)], &as_utc);
    assert_eq!(spans(&p), [(1, at(11, 13, 30), at(11, 13, 55), 1)]);
    // At 11:50, 12:15-13:30 is still left after a block.
    let p = s.plan_with(at(11, 11, 50), day(11), &[task(1, 1)], &as_utc);
    assert_eq!(spans(&p), [(1, at(11, 11, 50), at(11, 12, 15), 1)]);
}

#[test]
fn an_events_buffer_is_not_kept_time_but_a_confirmed_blocks_gap_is() {
    let mut s = setup();
    s.availability.weekday = vec![w(9, 0, 18, 0)];
    s.prefs.event_buffer_min = 15;
    s.busy = vec![(at(11, 10, 0), at(11, 11, 30))];
    s.protected = vec![lunch(ProtectedDays::Every)];
    // Free from 11:45; lunch needs 40 minutes after the buffer.
    let p = s.plan(&[task(1, 4)]);
    assert_eq!(spans(&p), [(1, at(11, 12, 25), at(11, 14, 20), 4)]);

    let mut s = setup();
    s.availability.weekday = vec![w(10, 0, 18, 0)];
    s.planned = vec![Planned {
        start: at(11, 10, 0),
        end: at(11, 11, 55),
        rounds: 4,
    }];
    s.protected = vec![lunch(ProtectedDays::Every)];
    // Free from 12:05; lunch counts from 11:55, the gap included.
    let p = s.plan(&[task(1, 4)]);
    assert_eq!(spans(&p), [(1, at(11, 12, 35), at(11, 14, 30), 4)]);
}

#[test]
fn time_outside_the_available_hours_counts_as_kept() {
    let mut s = setup();
    s.availability.weekday = vec![w(12, 0, 18, 0)];
    s.protected = vec![lunch(ProtectedDays::Every)];
    // 11:30-12:10 is lunch, though nothing could be planned before 12:00.
    let p = s.plan(&[task(1, 4)]);
    assert_eq!(spans(&p), [(1, at(11, 12, 10), at(11, 14, 5), 4)]);
}

#[test]
fn a_protected_time_that_kept_a_block_off_a_day_is_named_on_the_next() {
    let mut s = setup();
    s.exceptions.insert(day(11), vec![w(11, 0, 13, 0)]);
    let meeting = Protected {
        name: "社團".into(),
        days: ProtectedDays::Every,
        start_min: 11 * 60,
        end_min: 13 * 60,
        keep_min: 120,
    };
    s.protected = vec![meeting.clone()];
    // Monday has room for 2 rounds, but they would leave too little.
    let p = s.plan(&[task(1, 8)]);
    assert_eq!(
        spans(&p),
        [
            (1, at(12, 19, 0), at(12, 20, 55), 4),
            (1, at(13, 19, 0), at(13, 20, 55), 4),
        ]
    );
    assert_eq!(protected_reasons(&p.blocks[0]), [&kept(&meeting)]);
    // Named once: the block after it was not moved.
    assert!(protected_reasons(&p.blocks[1]).is_empty());
}
