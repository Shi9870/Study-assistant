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
        at: T0 + 50 * MIN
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
            slept_ms: 60 * MIN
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
        remaining_ms: 35 * MIN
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
