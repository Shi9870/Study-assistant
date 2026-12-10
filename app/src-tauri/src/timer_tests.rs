use super::*;

const MIN: Millis = 60 * 1000;
const T0: Millis = 1_800_000_000_000;

fn cfg() -> TimerConfig {
    TimerConfig {
        focus_ms: 50 * MIN,
        short_break_ms: 10 * MIN,
        long_break_ms: 30 * MIN,
        long_break_every: 4,
        auto_start_focus: false,
    }
}

/// Ticks every second from `from` to `to` inclusive, like the runtime does.
fn run(t: &mut Timer, from: Millis, to: Millis) -> Vec<Event> {
    let mut ev = Vec::new();
    let mut now = from;
    while now <= to {
        ev.extend(t.tick(now));
        now += 1000;
    }
    ev
}

#[test]
fn rejects_invalid_config() {
    assert!(
        Timer::new(TimerConfig {
            focus_ms: 0,
            ..cfg()
        })
        .is_err()
    );
    assert!(
        Timer::new(TimerConfig {
            long_break_every: 0,
            ..cfg()
        })
        .is_err()
    );
}

#[test]
fn focus_then_short_break_then_waits_for_start() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    let ev = run(&mut t, T0, T0 + 60 * MIN);
    assert!(ev.contains(&Event::PhaseCompleted {
        phase: Phase::Focus,
        at: T0 + 50 * MIN,
        length_ms: 50 * MIN
    }));
    assert!(ev.contains(&Event::PhaseStarted {
        phase: Phase::ShortBreak,
        at: T0 + 50 * MIN,
        ends_at: T0 + 60 * MIN
    }));
    assert_eq!(t.state(), State::AwaitingStart);
    // Stays waiting; nothing auto-starts.
    run(&mut t, T0 + 60 * MIN, T0 + 65 * MIN);
    assert_eq!(t.state(), State::AwaitingStart);
    t.start(T0 + 65 * MIN).unwrap();
    assert_eq!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ends_at: T0 + 115 * MIN
        }
    );
}

#[test]
fn auto_start_focus_when_enabled() {
    let mut t = Timer::new(TimerConfig {
        auto_start_focus: true,
        ..cfg()
    })
    .unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 60 * MIN);
    assert_eq!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ends_at: T0 + 110 * MIN
        }
    );
}

#[test]
fn long_break_after_every_fourth_focus() {
    let mut t = Timer::new(cfg()).unwrap();
    let mut now = T0;
    let mut breaks = Vec::new();
    for _ in 0..5 {
        t.start(now).unwrap();
        for e in run(&mut t, now, now + 50 * MIN) {
            if let Event::PhaseStarted { phase, .. } = e {
                breaks.push(phase);
            }
        }
        let State::Running { ends_at, .. } = t.state() else {
            panic!("break should be running")
        };
        run(&mut t, now + 50 * MIN, ends_at);
        now = ends_at;
    }
    use Phase::*;
    assert_eq!(
        breaks,
        vec![ShortBreak, ShortBreak, ShortBreak, LongBreak, ShortBreak]
    );
}

#[test]
fn pause_and_resume_keep_remaining_time() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 20 * MIN);
    t.pause(T0 + 20 * MIN).unwrap();
    assert_eq!(
        t.state(),
        State::Paused {
            remaining: 30 * MIN
        }
    );
    // Paused time does not count down (ticks keep coming, no sleep gap).
    run(&mut t, T0 + 20 * MIN, T0 + 25 * MIN);
    t.resume(T0 + 25 * MIN).unwrap();
    assert_eq!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ends_at: T0 + 55 * MIN
        }
    );
}

#[test]
fn only_focus_can_be_paused() {
    let mut t = Timer::new(cfg()).unwrap();
    assert!(t.pause(T0).is_err());
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 50 * MIN);
    assert!(matches!(
        t.state(),
        State::Running {
            phase: Phase::ShortBreak,
            ..
        }
    ));
    assert!(t.pause(T0 + 50 * MIN).is_err());
}

#[test]
fn sleep_during_focus_interrupts_and_does_not_count() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 10 * MIN);
    // Laptop lid closed for an hour: next tick is long after focus would have ended.
    let ev = t.tick(T0 + 70 * MIN);
    assert_eq!(
        ev,
        vec![Event::FocusInterrupted {
            at: T0 + 70 * MIN,
            slept_ms: 60 * MIN,
            focused_ms: 10 * MIN
        }]
    );
    assert_eq!(t.state(), State::Idle);
    assert_eq!(t.snapshot(T0 + 70 * MIN).cycle_position, 0);
}

#[test]
fn short_sleep_under_threshold_is_not_an_interruption() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 10 * MIN);
    t.tick(T0 + 11 * MIN + 30_000); // 90 s gap
    assert!(matches!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ..
        }
    ));
}

#[test]
fn sleep_through_break_end_waits_even_with_auto_start() {
    let mut t = Timer::new(TimerConfig {
        auto_start_focus: true,
        ..cfg()
    })
    .unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 52 * MIN); // now in the short break
    t.tick(T0 + 120 * MIN); // slept past the break end
    assert_eq!(t.state(), State::AwaitingStart);
}

#[test]
fn stop_during_focus_reports_early_end() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 15 * MIN);
    let ev = t.stop(T0 + 15 * MIN).unwrap();
    assert!(ev.contains(&Event::FocusEndedEarly {
        at: T0 + 15 * MIN,
        remaining_ms: 35 * MIN,
        focused_ms: 15 * MIN
    }));
    assert_eq!(t.state(), State::Idle);
    assert!(t.stop(T0 + 16 * MIN).is_err());
}

#[test]
fn skip_break_is_reported_and_waits_for_start() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 52 * MIN);
    let ev = t.skip_break(T0 + 52 * MIN).unwrap();
    assert!(ev.contains(&Event::BreakSkipped {
        phase: Phase::ShortBreak,
        at: T0 + 52 * MIN,
        remaining_ms: 8 * MIN
    }));
    assert_eq!(t.state(), State::AwaitingStart);
    assert!(t.skip_break(T0 + 53 * MIN).is_err());
}

#[test]
fn snapshot_reports_remaining_and_cycle() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    let s = t.snapshot(T0 + 5 * MIN);
    assert_eq!(s.state, "running");
    assert_eq!(s.phase, Some(Phase::Focus));
    assert_eq!(s.remaining_ms, Some(45 * MIN));
    run(&mut t, T0, T0 + 50 * MIN);
    assert_eq!(t.snapshot(T0 + 50 * MIN).cycle_position, 1);
}

#[test]
fn events_serialize_for_the_ui() {
    let json = serde_json::to_string(&Event::Paused {
        at: 1,
        remaining_ms: 2,
    })
    .unwrap();
    assert_eq!(json, r#"{"type":"paused","at":1,"remainingMs":2}"#);
}

#[test]
fn changing_settings_mid_phase_keeps_the_running_phase_length() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 10 * MIN);
    t.set_config(TimerConfig {
        focus_ms: 90_000,
        ..cfg()
    })
    .unwrap();
    let s = t.snapshot(T0 + 10 * MIN);
    assert_eq!(s.total_ms, 50 * MIN);
    assert_eq!(s.remaining_ms, Some(40 * MIN));
    // The new length applies to the next focus.
    t.stop(T0 + 10 * MIN).unwrap();
    assert_eq!(t.snapshot(T0 + 10 * MIN).total_ms, 90_000);
}

// ---- stepping away (F17) ----

fn away(t: &Timer) -> Away {
    match t.state() {
        State::Away(a) => a,
        s => panic!("not away: {s:?}"),
    }
}

#[test]
fn stepping_away_holds_the_focus_round_and_coming_back_runs_it() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 20 * MIN);
    let ev = t
        .leave(T0 + 20 * MIN, AwayReason::Bathroom, 10 * MIN)
        .unwrap();
    assert!(ev.contains(&Event::AwayStarted {
        at: T0 + 20 * MIN,
        until: T0 + 30 * MIN,
        reason: AwayReason::Bathroom
    }));
    assert_eq!(
        away(&t).back,
        AwayReturn::Focus {
            remaining: 30 * MIN
        }
    );
    // The held round does not run out while away, however long it takes.
    run(&mut t, T0 + 20 * MIN, T0 + 80 * MIN);
    assert!(matches!(t.state(), State::Away(_)));
    let ev = t.come_back(T0 + 80 * MIN).unwrap();
    assert!(ev.contains(&Event::Returned {
        at: T0 + 80 * MIN,
        away_ms: 60 * MIN
    }));
    // Runs again right away, no extra 繼續.
    assert!(ev.contains(&Event::Resumed {
        at: T0 + 80 * MIN,
        ends_at: T0 + 110 * MIN
    }));
    assert_eq!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ends_at: T0 + 110 * MIN
        }
    );
    let ev = run(&mut t, T0 + 80 * MIN, T0 + 110 * MIN);
    assert!(ev.contains(&Event::PhaseCompleted {
        phase: Phase::Focus,
        at: T0 + 110 * MIN,
        length_ms: 50 * MIN
    }));
}

#[test]
fn stepping_away_from_a_paused_round_keeps_its_time_and_runs_on_return() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 10 * MIN);
    t.pause(T0 + 10 * MIN).unwrap();
    t.leave(T0 + 15 * MIN, AwayReason::Meal, 60 * MIN).unwrap();
    assert_eq!(
        away(&t).back,
        AwayReturn::Focus {
            remaining: 40 * MIN
        }
    );
    t.come_back(T0 + 70 * MIN).unwrap();
    assert_eq!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ends_at: T0 + 110 * MIN
        }
    );
}

#[test]
fn no_stepping_away_during_a_break() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 51 * MIN); // focus done, short break running
    assert!(
        t.leave(T0 + 52 * MIN, AwayReason::Shower, 20 * MIN)
            .is_err()
    );
    assert!(matches!(
        t.state(),
        State::Running {
            phase: Phase::ShortBreak,
            ..
        }
    ));
}

#[test]
fn stepping_away_after_a_break_comes_back_to_the_wait_without_touching_the_count() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 61 * MIN); // focus and short break done
    assert_eq!(t.state(), State::AwaitingStart);
    let before = t.snapshot(T0 + 61 * MIN).cycle_position;
    t.leave(T0 + 61 * MIN, AwayReason::Meal, 60 * MIN).unwrap();
    assert_eq!(away(&t).back, AwayReturn::AwaitingStart);
    t.come_back(T0 + 100 * MIN).unwrap();
    assert_eq!(t.state(), State::AwaitingStart);
    assert_eq!(t.snapshot(T0 + 100 * MIN).cycle_position, before);
}

#[test]
fn stepping_away_when_idle_comes_back_idle() {
    let mut t = Timer::new(cfg()).unwrap();
    t.leave(T0, AwayReason::Other, 5 * MIN).unwrap();
    assert_eq!(away(&t).back, AwayReturn::Idle);
    t.come_back(T0 + MIN).unwrap();
    assert_eq!(t.state(), State::Idle);
}

#[test]
fn time_up_is_announced_once_per_deadline() {
    let mut t = Timer::new(cfg()).unwrap();
    t.leave(T0, AwayReason::Bathroom, 10 * MIN).unwrap();
    let ups = |ev: &[Event]| {
        ev.iter()
            .filter(|e| matches!(e, Event::AwayTimeUp { .. }))
            .count()
    };
    assert_eq!(ups(&run(&mut t, T0, T0 + 10 * MIN - 1000)), 0);
    assert_eq!(ups(&run(&mut t, T0 + 10 * MIN, T0 + 15 * MIN)), 1);
    // The clock stays at zero; it does not count the time over.
    let s = t.snapshot(T0 + 15 * MIN);
    assert_eq!(s.state, "away");
    assert_eq!(s.remaining_ms, Some(0));
    assert!(s.away.unwrap().time_up);
    // Extending after the time is up counts from now, and announces again.
    t.extend_away(T0 + 15 * MIN).unwrap();
    assert_eq!(away(&t).until, T0 + 20 * MIN);
    assert!(!t.snapshot(T0 + 16 * MIN).away.unwrap().time_up);
    assert_eq!(ups(&run(&mut t, T0 + 15 * MIN, T0 + 21 * MIN)), 1);
}

#[test]
fn extending_adds_five_minutes_at_most_twice() {
    let mut t = Timer::new(cfg()).unwrap();
    t.leave(T0, AwayReason::Bathroom, 10 * MIN).unwrap();
    assert_eq!(t.snapshot(T0).away.unwrap().extensions_left, 2);
    let ev = t.extend_away(T0 + 2 * MIN).unwrap();
    assert!(ev.contains(&Event::AwayExtended {
        at: T0 + 2 * MIN,
        until: T0 + 15 * MIN
    }));
    t.extend_away(T0 + 3 * MIN).unwrap();
    assert_eq!(away(&t).until, T0 + 20 * MIN);
    assert_eq!(t.snapshot(T0 + 3 * MIN).away.unwrap().extensions_left, 0);
    assert!(t.extend_away(T0 + 4 * MIN).is_err());
    assert_eq!(away(&t).until, T0 + 20 * MIN);
}

#[test]
fn the_ring_starts_full_again_after_extending() {
    let mut t = Timer::new(cfg()).unwrap();
    t.leave(T0, AwayReason::Bathroom, 10 * MIN).unwrap();
    let full = |t: &Timer, at| {
        let s = t.snapshot(at);
        (s.remaining_ms, s.total_ms)
    };
    assert_eq!(full(&t, T0), (Some(10 * MIN), 10 * MIN));
    // Before the time is up: the ring covers what is left from now.
    t.extend_away(T0 + 2 * MIN).unwrap();
    assert_eq!(full(&t, T0 + 2 * MIN), (Some(13 * MIN), 13 * MIN));
    assert_eq!(full(&t, T0 + 3 * MIN), (Some(12 * MIN), 13 * MIN));
    // After the time is up: just the 5 minutes.
    run(&mut t, T0 + 2 * MIN, T0 + 16 * MIN);
    t.extend_away(T0 + 16 * MIN).unwrap();
    assert_eq!(full(&t, T0 + 16 * MIN), (Some(5 * MIN), 5 * MIN));
}

#[test]
fn ending_a_held_round_counts_as_ending_focus_early() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 20 * MIN);
    t.leave(T0 + 20 * MIN, AwayReason::Bathroom, 10 * MIN)
        .unwrap();
    let ev = t.stop(T0 + 25 * MIN).unwrap();
    assert!(ev.contains(&Event::FocusEndedEarly {
        at: T0 + 25 * MIN,
        remaining_ms: 30 * MIN,
        focused_ms: 20 * MIN
    }));
    assert_eq!(t.state(), State::Idle);
}

#[test]
fn sleeping_while_away_does_not_interrupt_the_held_round() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 10 * MIN);
    t.leave(T0 + 10 * MIN, AwayReason::Meal, 60 * MIN).unwrap();
    let ev = t.tick(T0 + 50 * MIN); // a 40-minute gap: the computer slept
    assert!(
        !ev.iter()
            .any(|e| matches!(e, Event::FocusInterrupted { .. }))
    );
    assert_eq!(
        away(&t).back,
        AwayReturn::Focus {
            remaining: 40 * MIN
        }
    );
}

#[test]
fn away_refuses_other_actions_and_bad_lengths() {
    let mut t = Timer::new(cfg()).unwrap();
    assert!(t.leave(T0, AwayReason::Other, 0).is_err());
    assert!(t.leave(T0, AwayReason::Other, AWAY_MAX_MS + 1).is_err());
    assert!(t.extend_away(T0).is_err()); // not away
    assert!(t.come_back(T0).is_err());
    t.leave(T0, AwayReason::Other, AWAY_MAX_MS).unwrap();
    assert!(t.leave(T0 + 1, AwayReason::Bathroom, MIN).is_err());
    assert!(t.start(T0 + 1).is_err());
    assert!(t.pause(T0 + 1).is_err());
    assert!(t.resume(T0 + 1).is_err());
    assert!(t.skip_break(T0 + 1).is_err());
}

// ---- idle during focus ----

#[test]
fn idle_pause_gives_back_the_time_since_the_last_input() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 25 * MIN);
    // Last input at 20 minutes in, noticed at 25.
    let ev = t.pause_idle(T0 + 25 * MIN, T0 + 20 * MIN).unwrap();
    assert!(ev.contains(&Event::IdlePaused {
        at: T0 + 25 * MIN,
        idle_ms: 5 * MIN,
        remaining_ms: 30 * MIN
    }));
    assert_eq!(
        t.state(),
        State::Paused {
            remaining: 30 * MIN
        }
    );
    assert!(t.idle_paused());
    assert!(t.snapshot(T0 + 25 * MIN).idle_paused);
    // 繼續專注 picks up from the last input.
    t.resume(T0 + 40 * MIN).unwrap();
    assert!(!t.idle_paused());
    assert_eq!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ends_at: T0 + 70 * MIN
        }
    );
}

#[test]
fn still_here_undoes_the_idle_pause() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 25 * MIN);
    t.pause_idle(T0 + 25 * MIN, T0 + 20 * MIN).unwrap();
    t.still_here(T0 + 26 * MIN).unwrap();
    // As if it never paused: the original deadline.
    assert_eq!(
        t.state(),
        State::Running {
            phase: Phase::Focus,
            ends_at: T0 + 50 * MIN
        }
    );
    assert!(!t.idle_paused());
    assert!(t.still_here(T0 + 27 * MIN).is_err());
}

#[test]
fn no_time_is_given_back_from_before_focus_ran() {
    let mut t = Timer::new(cfg()).unwrap();
    // No input since long before the round started (it auto-started, or
    // the user clicked with the keyboard untouched for a while).
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 5 * MIN);
    t.pause_idle(T0 + 5 * MIN, T0 - 30 * MIN).unwrap();
    assert_eq!(
        t.state(),
        State::Paused {
            remaining: 50 * MIN
        }
    );
    // After a resume, only from the resume on.
    t.resume(T0 + 10 * MIN).unwrap();
    run(&mut t, T0 + 10 * MIN, T0 + 15 * MIN);
    t.pause_idle(T0 + 15 * MIN, T0 + 6 * MIN).unwrap();
    assert_eq!(
        t.state(),
        State::Paused {
            remaining: 50 * MIN
        }
    );
}

#[test]
fn a_manual_pause_is_not_an_idle_pause() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 25 * MIN);
    t.pause_idle(T0 + 25 * MIN, T0 + 20 * MIN).unwrap();
    t.resume(T0 + 26 * MIN).unwrap();
    t.pause(T0 + 27 * MIN).unwrap();
    assert!(!t.idle_paused());
    assert!(t.still_here(T0 + 28 * MIN).is_err());
}

#[test]
fn only_a_running_focus_round_can_be_idle_paused() {
    let mut t = Timer::new(cfg()).unwrap();
    assert!(t.pause_idle(T0, T0 - MIN).is_err());
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 51 * MIN); // short break
    assert!(t.pause_idle(T0 + 51 * MIN, T0 + 50 * MIN).is_err());
}

#[test]
fn leaving_from_an_idle_pause_keeps_the_given_back_time() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 25 * MIN);
    t.pause_idle(T0 + 25 * MIN, T0 + 20 * MIN).unwrap();
    t.leave(T0 + 26 * MIN, AwayReason::Meal, 60 * MIN).unwrap();
    assert_eq!(
        away(&t).back,
        AwayReturn::Focus {
            remaining: 30 * MIN
        }
    );
    t.come_back(T0 + 50 * MIN).unwrap();
    assert!(!t.idle_paused());
}

#[test]
fn time_given_back_after_an_idle_pause_is_not_counted_as_focus() {
    let mut t = Timer::new(cfg()).unwrap();
    t.start(T0).unwrap();
    run(&mut t, T0, T0 + 25 * MIN);
    // No input since minute 20: 20 minutes focused, 30 left.
    t.pause_idle(T0 + 25 * MIN, T0 + 20 * MIN).unwrap();
    let ev = t.stop(T0 + 40 * MIN).unwrap();
    assert!(ev.contains(&Event::FocusEndedEarly {
        at: T0 + 40 * MIN,
        remaining_ms: 30 * MIN,
        focused_ms: 20 * MIN
    }));
}
