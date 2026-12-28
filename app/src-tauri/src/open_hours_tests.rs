use super::*;
use crate::services::MIDNIGHT;

// 2025-01-03 is a Friday.
fn t(day: u32, h: u32, m: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2025, 1, day)
        .unwrap()
        .and_hms_opt(h, m, 0)
        .unwrap()
}

fn window(start_h: u16, end_h: u16) -> Window {
    Window {
        start_min: start_h * 60,
        end_min: (end_h * 60).min(MIDNIGHT),
    }
}

fn hours(weekday: DayRule, weekend: DayRule) -> OpenHours {
    OpenHours { weekday, weekend }
}

fn evenings() -> OpenHours {
    let d = DayRule::Windows(vec![window(18, 24)]);
    hours(d.clone(), d)
}

fn game(hours: OpenHours) -> Service {
    Service {
        id: Some(1),
        name: "遊戲".into(),
        template_key: None,
        kind: crate::services::ServiceKind::Both,
        apps: vec![],
        domains: vec![],
        exceptions: vec![],
        hours,
    }
}

fn ctx<'a>(now: NaiveDateTime, unlocks: &'a [Unlock]) -> Context<'a> {
    Context {
        now,
        focus_active: false,
        ticked: &[],
        unlocks,
        rounds_today: 0,
        early_open: EarlyOpen::default(),
        holidays: &NO_HOLIDAYS,
    }
}

#[test]
fn saturday_and_sunday_are_the_weekend() {
    let weekend: Vec<bool> = (3..=9).map(|d| is_weekend(t(d, 12, 0).date())).collect();
    // Fri Sat Sun Mon Tue Wed Thu
    assert_eq!(weekend, [false, true, true, false, false, false, false]);
}

#[test]
fn weekday_and_weekend_rules_are_used_on_their_own_days() {
    let h = hours(
        DayRule::Windows(vec![window(18, 24)]),
        DayRule::Windows(vec![window(10, 24)]),
    );
    assert!(!is_open(&h, &NO_HOLIDAYS, t(3, 12, 0))); // Friday noon
    assert!(is_open(&h, &NO_HOLIDAYS, t(4, 12, 0))); // Saturday noon
    assert!(is_open(&h, &NO_HOLIDAYS, t(3, 18, 0))); // start is inclusive
    assert!(is_open(&h, &NO_HOLIDAYS, t(3, 23, 59)));
    assert!(!is_open(&h, &NO_HOLIDAYS, t(6, 17, 59))); // Monday
}

#[test]
fn unrestricted_is_always_open_and_an_empty_list_is_closed_all_day() {
    let h = hours(DayRule::Unrestricted, DayRule::Windows(vec![]));
    assert!(is_open(&h, &NO_HOLIDAYS, t(3, 3, 0)));
    assert!(!is_open(&h, &NO_HOLIDAYS, t(4, 20, 0)));
    assert!(is_open(&OpenHours::default(), &NO_HOLIDAYS, t(4, 20, 0)));
}

#[test]
fn a_window_crossing_midnight_belongs_to_the_day_it_starts() {
    // Weekdays 18:00–02:00, weekends closed.
    let h = hours(
        DayRule::Windows(vec![window(18, 2)]),
        DayRule::Windows(vec![]),
    );
    assert!(is_open(&h, &NO_HOLIDAYS, t(3, 23, 0))); // Friday night
    assert!(is_open(&h, &NO_HOLIDAYS, t(4, 1, 59))); // early Saturday: Friday's window
    assert!(!is_open(&h, &NO_HOLIDAYS, t(4, 2, 0))); // end is exclusive
    assert!(!is_open(&h, &NO_HOLIDAYS, t(4, 20, 0))); // Saturday's own rule: closed
    assert!(!is_open(&h, &NO_HOLIDAYS, t(6, 1, 0))); // early Monday: Sunday had no window
    assert!(is_open(&h, &NO_HOLIDAYS, t(7, 1, 0))); // early Tuesday: Monday's window
}

#[test]
fn next_open_start_finds_the_next_window() {
    let h = evenings();
    assert_eq!(
        next_open_start(&h, &NO_HOLIDAYS, t(3, 10, 0)),
        Some(t(3, 18, 0))
    );
    assert_eq!(
        next_open_start(&h, &NO_HOLIDAYS, t(3, 18, 0)),
        Some(t(4, 18, 0))
    );
    let closed = hours(DayRule::Windows(vec![]), DayRule::Windows(vec![]));
    assert_eq!(next_open_start(&closed, &NO_HOLIDAYS, t(3, 10, 0)), None);
    let weekends_only = hours(DayRule::Windows(vec![]), DayRule::Unrestricted);
    assert_eq!(
        next_open_start(&weekends_only, &NO_HOLIDAYS, t(6, 10, 0)),
        Some(t(11, 0, 0))
    );
}

#[test]
fn focus_blocking_stacks_with_open_hours() {
    let s = game(evenings());
    let ticked = [1];
    let at = |now, focus_active, ticked: &[i64]| {
        verdict(
            &s,
            &Context {
                focus_active,
                ticked,
                ..ctx(now, &[])
            },
        )
    };
    // Outside open hours: blocked by hours whether or not focus is on.
    assert_eq!(
        at(t(3, 10, 0), false, &ticked),
        Verdict {
            focus: false,
            hours: true
        }
    );
    assert_eq!(
        at(t(3, 10, 0), true, &ticked),
        Verdict {
            focus: true,
            hours: true
        }
    );
    // Inside open hours: still blocked during focus if the profile ticks it.
    assert_eq!(
        at(t(3, 20, 0), true, &ticked),
        Verdict {
            focus: true,
            hours: false
        }
    );
    assert!(!at(t(3, 20, 0), true, &[]).blocked());
    assert!(!at(t(3, 20, 0), false, &ticked).blocked());
}

#[test]
fn unlock_levels_ask_for_increasing_friction() {
    use UnlockLevel::*;
    assert_eq!(
        unlock_ready(Lenient, 9_000, ""),
        Err(UnlockError::TooSoon {
            remaining_ms: 1_000
        })
    );
    assert_eq!(unlock_ready(Lenient, 10_000, ""), Ok(()));

    assert!(matches!(
        unlock_ready(Standard, 59_999, ""),
        Err(UnlockError::TooSoon { .. })
    ));
    assert_eq!(unlock_ready(Standard, 60_000, ""), Ok(()));

    assert!(matches!(
        unlock_ready(Strict, 60_000, "朋友找我"),
        Err(UnlockError::TooSoon { .. })
    ));
    assert_eq!(
        unlock_ready(Strict, 300_000, "  "),
        Err(UnlockError::ReasonRequired)
    );
    assert_eq!(unlock_ready(Strict, 300_000, "朋友找我"), Ok(()));
    assert_eq!(UnlockLevel::default(), Lenient);
}

#[test]
fn an_unlock_holds_until_the_next_open_window_and_is_not_asked_again() {
    let s = game(evenings());
    let at = t(3, 10, 0);
    let unlocks = [Unlock {
        service_id: 1,
        at,
        valid_until: unlock_until(&s.hours, &NO_HOLIDAYS, at),
    }];
    assert_eq!(unlocks[0].valid_until, t(3, 18, 0));
    for now in [t(3, 10, 0), t(3, 12, 30), t(3, 17, 59)] {
        assert!(!verdict(&s, &ctx(now, &unlocks)).blocked(), "{now}");
    }
    assert!(!verdict(&s, &ctx(t(3, 20, 0), &unlocks)).blocked()); // open anyway
    assert!(verdict(&s, &ctx(t(4, 10, 0), &unlocks)).hours); // next day: asks again
    assert!(verdict(&s, &ctx(t(3, 9, 0), &unlocks)).hours); // not before it was made
}

#[test]
fn an_unlock_is_per_service_and_does_not_lift_focus_blocking() {
    let s = game(evenings());
    let other = [Unlock {
        service_id: 2,
        at: t(3, 10, 0),
        valid_until: t(3, 18, 0),
    }];
    assert!(verdict(&s, &ctx(t(3, 11, 0), &other)).hours);

    let mine = [Unlock {
        service_id: 1,
        ..other[0].clone()
    }];
    let v = verdict(
        &s,
        &Context {
            focus_active: true,
            ticked: &[1],
            ..ctx(t(3, 11, 0), &mine)
        },
    );
    assert_eq!(
        v,
        Verdict {
            focus: true,
            hours: false
        }
    );
}

#[test]
fn an_unlock_for_a_service_that_never_opens_lasts_until_midnight() {
    let closed = hours(DayRule::Windows(vec![]), DayRule::Windows(vec![]));
    assert_eq!(unlock_until(&closed, &NO_HOLIDAYS, t(3, 10, 0)), t(4, 0, 0));
}

#[test]
fn weekends_can_open_early_after_enough_focus_rounds() {
    let s = game(evenings());
    let with = |now, rounds_today, enabled| {
        verdict(
            &s,
            &Context {
                rounds_today,
                early_open: EarlyOpen { enabled, rounds: 3 },
                ..ctx(now, &[])
            },
        )
        .hours
    };
    let saturday = t(4, 14, 0);
    assert!(with(saturday, 3, false)); // off by default
    assert!(with(saturday, 2, true));
    assert!(!with(saturday, 3, true));
    assert!(with(t(3, 14, 0), 5, true)); // weekdays are not affected
}

// ---- holidays from the calendar ----

#[test]
fn a_holiday_follows_the_day_off_rules() {
    let h = hours(
        DayRule::Windows(vec![window(18, 24)]),
        DayRule::Unrestricted,
    );
    let friday = t(3, 12, 0).date();
    let holidays = Holidays::new([friday]);
    assert!(is_day_off(friday, &holidays));
    assert!(!is_day_off(friday, &NO_HOLIDAYS));
    assert!(is_day_off(t(4, 12, 0).date(), &NO_HOLIDAYS)); // Saturday is still off
    assert!(is_open(&h, &holidays, t(3, 12, 0)));
    assert!(!is_open(&h, &NO_HOLIDAYS, t(3, 12, 0)));
    // Monday the 6th is a weekday again.
    assert!(!is_open(&h, &holidays, t(6, 12, 0)));
}

#[test]
fn a_window_crossing_into_a_holiday_still_belongs_to_the_day_before() {
    // Weekdays 18:00-02:00; days off closed.
    let h = hours(
        DayRule::Windows(vec![Window {
            start_min: 18 * 60,
            end_min: 2 * 60,
        }]),
        DayRule::Windows(vec![]),
    );
    let thursday = t(2, 12, 0).date();
    let friday = t(3, 12, 0).date();
    // Friday is a holiday: Thursday's window still spills into early Friday,
    assert!(is_open(&h, &Holidays::new([friday]), t(3, 1, 0)));
    // but Friday has no window of its own.
    assert!(!is_open(&h, &Holidays::new([friday]), t(3, 20, 0)));
    // Thursday a holiday: nothing spills into Friday.
    assert!(!is_open(&h, &Holidays::new([thursday]), t(3, 1, 0)));
}

#[test]
fn the_next_opening_skips_holidays_that_stay_closed() {
    // Weekdays from 18:00; days off closed.
    let h = hours(
        DayRule::Windows(vec![window(18, 24)]),
        DayRule::Windows(vec![]),
    );
    let holidays = Holidays::new([t(3, 0, 0).date(), t(6, 0, 0).date()]);
    // Friday and Monday off, the weekend too: Tuesday 18:00.
    assert_eq!(
        next_open_start(&h, &holidays, t(3, 10, 0)),
        Some(t(7, 18, 0))
    );
    assert_eq!(unlock_until(&h, &holidays, t(3, 10, 0)), t(7, 18, 0));
}

#[test]
fn holidays_open_early_after_enough_focus_rounds() {
    let s = game(evenings());
    let friday = t(3, 14, 0);
    let holidays = Holidays::new([friday.date()]);
    let with = |holidays: &Holidays| {
        verdict(
            &s,
            &Context {
                rounds_today: 3,
                early_open: EarlyOpen {
                    enabled: true,
                    rounds: 3,
                },
                holidays,
                ..ctx(friday, &[])
            },
        )
        .hours
    };
    assert!(!with(&holidays));
    assert!(with(&NO_HOLIDAYS));
}
