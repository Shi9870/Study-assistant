use std::cell::Cell;
use std::collections::BTreeSet;

use super::*;
use crate::timer::{Timer, TimerConfig};

const MIN: Millis = 60_000;
const T0: Millis = 1_800_000_000_000;

fn timer() -> Timer {
    Timer::new(TimerConfig {
        focus_ms: 50 * MIN,
        short_break_ms: 10 * MIN,
        long_break_ms: 30 * MIN,
        long_break_every: 2,
        auto_start_focus: false,
    })
    .unwrap()
}

/// Ticks once a minute from `from` to `to`: a longer gap would look
/// like the computer slept.
fn walk(t: &mut Timer, from: Millis, to: Millis) {
    let mut now = from;
    while now < to {
        now = (now + MIN).min(to);
        t.tick(now);
    }
}

fn seen(t: &Timer, now: Millis) -> Observed {
    observe(&t.snapshot(now))
}

fn json(m: &Message) -> serde_json::Value {
    serde_json::from_slice(&m.bytes()).unwrap()
}

fn text(b: &[u8]) -> serde_json::Value {
    serde_json::from_slice(b).unwrap()
}

// ---- what is sent ---------------------------------------------------------------

#[test]
fn each_timer_state_is_seen_as_the_plugin_needs_it() {
    let mut t = timer();
    assert_eq!(seen(&t, T0).state, ObservedState::Idle);
    t.start(T0).unwrap();
    let s = seen(&t, T0 + MIN);
    assert_eq!(s.state, ObservedState::Focus);
    assert_eq!(s.remaining_ms, Some(49 * MIN));
    assert_eq!(s.total_ms, 50 * MIN);
    t.pause(T0 + MIN).unwrap();
    assert_eq!(seen(&t, T0 + 2 * MIN).state, ObservedState::Paused);
    t.resume(T0 + 2 * MIN).unwrap();
    // Focus ends: a short break, then the wait for the next round.
    walk(&mut t, T0 + 2 * MIN, T0 + 52 * MIN);
    assert_eq!(seen(&t, T0 + 52 * MIN).state, ObservedState::ShortBreak);
    walk(&mut t, T0 + 52 * MIN, T0 + 62 * MIN);
    assert_eq!(seen(&t, T0 + 62 * MIN).state, ObservedState::AwaitingStart);
    // The second focus is followed by the long break.
    t.start(T0 + 62 * MIN).unwrap();
    walk(&mut t, T0 + 62 * MIN, T0 + 112 * MIN);
    assert_eq!(seen(&t, T0 + 112 * MIN).state, ObservedState::LongBreak);
}

#[test]
fn away_says_why_and_when_the_time_is_up() {
    let mut t = timer();
    t.start(T0).unwrap();
    t.leave(T0 + MIN, AwayReason::Meal, 30 * MIN).unwrap();
    let s = seen(&t, T0 + 2 * MIN);
    assert_eq!(s.state, ObservedState::Away);
    assert_eq!(
        s.away,
        Some(ObservedAway {
            reason: AwayReason::Meal,
            time_up: false
        })
    );
    walk(&mut t, T0 + MIN, T0 + 32 * MIN);
    assert!(seen(&t, T0 + 32 * MIN).away.unwrap().time_up);
    t.come_back(T0 + 33 * MIN).unwrap();
    assert_eq!(seen(&t, T0 + 33 * MIN).away, None);
}

#[test]
fn an_idle_pause_is_marked() {
    let mut t = timer();
    t.start(T0).unwrap();
    walk(&mut t, T0, T0 + 10 * MIN);
    t.pause_idle(T0 + 10 * MIN, T0 + 5 * MIN).unwrap();
    let s = seen(&t, T0 + 10 * MIN);
    assert_eq!(s.state, ObservedState::Paused);
    assert!(s.idle_paused);
}

#[test]
fn a_state_message_carries_nothing_else() {
    let mut t = timer();
    t.start(T0).unwrap();
    t.leave(T0 + MIN, AwayReason::Bathroom, 10 * MIN).unwrap();
    let v = json(&Message::State(seen(&t, T0 + 2 * MIN)));
    let keys: BTreeSet<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "type",
            "state",
            "remainingMs",
            "totalMs",
            "away",
            "idlePaused"
        ])
    );
    assert_eq!(v["type"], "state");
    assert_eq!(v["state"], "away");
    assert_eq!(
        v["away"],
        serde_json::json!({ "reason": "bathroom", "timeUp": false })
    );
}

#[test]
fn the_other_messages_look_as_the_protocol_says() {
    assert_eq!(
        json(&Message::Hello { protocol: 1 }),
        serde_json::json!({ "type": "hello", "protocol": 1 })
    );
    assert_eq!(
        json(&Message::Disabled {}),
        serde_json::json!({ "type": "disabled" })
    );
    assert_eq!(
        json(&Message::Unsupported { protocol: 1 }),
        serde_json::json!({ "type": "unsupported", "protocol": 1 })
    );
    assert_eq!(
        json(&Message::Busy {}),
        serde_json::json!({ "type": "busy" })
    );
    assert_eq!(
        json(&Message::Error {}),
        serde_json::json!({ "type": "error" })
    );
    assert_eq!(
        json(&Message::Quit {}),
        serde_json::json!({ "type": "quit" })
    );
}

// ---- the hello --------------------------------------------------------------------

#[test]
fn without_consent_even_a_good_hello_gets_disabled() {
    let (m, go_on) = answer_hello(br#"{"type":"hello","protocol":1}"#, false);
    assert_eq!(m, Message::Disabled {});
    assert!(!go_on);
}

#[test]
fn a_good_hello_opens_the_link() {
    let (m, go_on) = answer_hello(br#"{"type":"hello","protocol":1}"#, true);
    assert_eq!(m, Message::Hello { protocol: PROTOCOL });
    assert!(go_on);
}

#[test]
fn another_protocol_version_is_turned_away() {
    let (m, go_on) = answer_hello(br#"{"type":"hello","protocol":2}"#, true);
    assert_eq!(m, Message::Unsupported { protocol: PROTOCOL });
    assert!(!go_on);
}

#[test]
fn nothing_but_a_hello_is_understood() {
    for raw in [
        br#"{"type":"startFocus"}"#.as_slice(),
        br#"{"type":"unlockFinish","serviceId":1,"reason":"x"}"#,
        br#"{"type":"focusEndFinish","code":"x"}"#,
        br#"{"type":"rules"}"#,
        br#"{"type":"hello","protocol":1,"also":"x"}"#,
        br#"{"type":"hello"}"#,
        b"not json",
        b"",
    ] {
        let (m, go_on) = answer_hello(raw, true);
        assert_eq!(m, Message::Error {}, "{}", String::from_utf8_lossy(raw));
        assert!(!go_on);
    }
}

#[test]
fn a_big_hello_is_refused() {
    let mut frame = ((MAX_REQUEST + 1) as u32).to_le_bytes().to_vec();
    frame.extend(vec![b' '; MAX_REQUEST + 1]);
    assert!(read_hello(&mut frame.as_slice()).is_err());
    let mut ok = 2u32.to_le_bytes().to_vec();
    ok.extend(b"{}");
    assert_eq!(read_hello(&mut ok.as_slice()).unwrap(), b"{}");
}

// ---- links --------------------------------------------------------------------------

#[test]
fn a_new_link_starts_from_the_current_state() {
    let obs = Observers::default();
    let t = timer();
    let m = obs.link(seen(&t, T0)).unwrap();
    assert_eq!(text(&m.next().unwrap())["state"], "idle");
}

#[test]
fn a_new_link_gets_the_last_published_state_over_an_older_read() {
    let obs = Observers::default();
    let mut t = timer();
    let idle = seen(&t, T0);
    t.start(T0).unwrap();
    obs.publish(&t.snapshot(T0), || true);
    // `idle` was read before the publish: the link starts from focus.
    let m = obs.link(idle).unwrap();
    assert_eq!(text(&m.next().unwrap())["state"], "focus");
}

#[test]
fn changes_reach_every_link_and_repeats_are_not_sent() {
    let obs = Observers::default();
    let mut t = timer();
    let a = obs.link(seen(&t, T0)).unwrap();
    let b = obs.link(seen(&t, T0)).unwrap();
    a.next();
    b.next();
    obs.publish(&t.snapshot(T0), || true);
    t.start(T0).unwrap();
    obs.publish(&t.snapshot(T0), || true);
    for m in [&a, &b] {
        assert_eq!(text(&m.next().unwrap())["state"], "focus");
    }
    // The same state again sends nothing.
    obs.publish(&t.snapshot(T0), || true);
    assert!(!a.waiting() && !b.waiting());
    obs.close_all();
    assert_eq!(text(&a.next().unwrap())["type"], "disabled");
    assert_eq!(a.next(), None);
}

#[test]
fn consent_is_read_only_when_someone_is_linked() {
    let obs = Observers::default();
    let mut t = timer();
    let asked = Cell::new(0);
    t.start(T0).unwrap();
    obs.publish(&t.snapshot(T0), || {
        asked.set(asked.get() + 1);
        true
    });
    assert_eq!(asked.get(), 0);
    let m = obs.link(seen(&t, T0)).unwrap();
    m.next();
    obs.publish(&t.snapshot(T0 + 1_000), || {
        asked.set(asked.get() + 1);
        true
    });
    assert_eq!(asked.get(), 1);
}

#[test]
fn without_consent_a_publish_closes_every_link() {
    let obs = Observers::default();
    let mut t = timer();
    let m = obs.link(seen(&t, T0)).unwrap();
    m.next();
    t.start(T0).unwrap();
    obs.publish(&t.snapshot(T0), || false);
    assert_eq!(
        text(&m.next().unwrap()),
        serde_json::json!({ "type": "disabled" })
    );
    assert_eq!(m.next(), None);
    assert_eq!(obs.linked(), 0);
}

#[test]
fn a_slow_link_gets_only_the_latest_and_never_holds_the_timer() {
    let obs = Observers::default();
    let mut t = timer();
    let m = obs.link(seen(&t, T0)).unwrap();
    t.start(T0).unwrap();
    // Nobody reads: publishing goes on without waiting.
    for s in 0..1_000 {
        obs.publish(&t.snapshot(T0 + s * 1_000), || true);
    }
    let latest = text(&m.next().unwrap());
    assert_eq!(latest["remainingMs"], 50 * MIN - 999_000);
    m.close();
    assert_eq!(m.next(), None);
}

#[test]
fn links_are_limited_and_closed_ones_free_their_place() {
    let obs = Observers::default();
    let t = timer();
    let links: Vec<_> = (0..MAX_LINKS)
        .map(|_| obs.link(seen(&t, T0)).unwrap())
        .collect();
    assert!(obs.link(seen(&t, T0)).is_none());
    links[0].close();
    assert_eq!(obs.linked(), MAX_LINKS - 1);
    assert!(obs.link(seen(&t, T0)).is_some());
}

#[test]
fn closing_all_sends_disabled_last() {
    let obs = Observers::default();
    let t = timer();
    let m = obs.link(seen(&t, T0)).unwrap();
    obs.close_all();
    // The pending state is replaced: the plugin learns it is off.
    assert_eq!(text(&m.next().unwrap())["type"], "disabled");
    assert_eq!(m.next(), None);
    assert_eq!(obs.linked(), 0);
}

#[test]
fn quitting_sends_quit_last_to_every_link_and_lets_them_link_again() {
    let obs = Observers::default();
    let mut t = timer();
    let a = obs.link(seen(&t, T0)).unwrap();
    let b = obs.link(seen(&t, T0)).unwrap();
    a.next();
    obs.quit_all();
    // b's state not yet written is dropped: quit is all it hears.
    for m in [&a, &b] {
        assert_eq!(
            text(&m.next().unwrap()),
            serde_json::json!({ "type": "quit" })
        );
        assert_eq!(m.next(), None);
    }
    assert_eq!(obs.linked(), 0);
    // Nothing more reaches them, and a plugin may link again (the switch back on).
    t.start(T0).unwrap();
    obs.publish(&t.snapshot(T0), || true);
    assert_eq!(a.next(), None);
    let again = obs.link(seen(&t, T0)).unwrap();
    assert_eq!(text(&again.next().unwrap())["state"], "focus");
}

#[test]
fn quitting_with_nobody_linked_does_nothing() {
    let obs = Observers::default();
    obs.quit_all();
    assert_eq!(obs.linked(), 0);
}

// ---- the real pipe ----------------------------------------------------------------

#[cfg(windows)]
mod pipe {
    use std::fs::{File, OpenOptions};
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::native::{read_frame, write_frame};

    fn unique_name(tag: &str) -> String {
        format!(
            r"\\.\pipe\study-assistant-test-{tag}-{}-{}",
            std::process::id(),
            T0 + std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos() as Millis
        )
    }

    /// Serves one link on `name` in the background.
    fn serve_once(name: &str, enabled: bool, obs: Arc<Observers>) -> std::thread::JoinHandle<()> {
        let name = name.to_string();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let h = std::thread::spawn(move || {
            ready_tx.send(()).unwrap();
            let conn = super::super::server::accept(&name, true).expect("pipe made");
            super::super::server::serve(conn, || enabled, &obs, || seen(&timer(), T0));
        });
        ready_rx.recv().unwrap();
        h
    }

    fn connect(name: &str) -> File {
        for _ in 0..100 {
            if let Ok(f) = OpenOptions::new().read(true).write(true).open(name) {
                return f;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("could not open {name}");
    }

    fn read(f: &mut File) -> serde_json::Value {
        text(&read_frame(f).unwrap().expect("a message"))
    }

    #[test]
    fn a_plugin_says_hello_and_then_hears_each_change() {
        let name = unique_name("ok");
        let obs = Arc::new(Observers::default());
        let server = serve_once(&name, true, obs.clone());
        let mut c = connect(&name);
        write_frame(&mut c, br#"{"type":"hello","protocol":1}"#).unwrap();
        assert_eq!(
            read(&mut c),
            serde_json::json!({ "type": "hello", "protocol": 1 })
        );
        assert_eq!(read(&mut c)["state"], "idle");
        let mut t = timer();
        t.start(T0).unwrap();
        obs.publish(&t.snapshot(T0), || true);
        let v = read(&mut c);
        assert_eq!(v["state"], "focus");
        assert_eq!(v["remainingMs"], 50 * MIN);
        obs.close_all();
        assert_eq!(read(&mut c)["type"], "disabled");
        // Then the app hangs up.
        assert_eq!(read_frame(&mut c).unwrap(), None);
        server.join().unwrap();
    }

    #[test]
    fn quitting_reaches_the_plugin_before_the_app_hangs_up() {
        let name = unique_name("quit");
        let obs = Arc::new(Observers::default());
        let server = serve_once(&name, true, obs.clone());
        let mut c = connect(&name);
        write_frame(&mut c, br#"{"type":"hello","protocol":1}"#).unwrap();
        read(&mut c);
        read(&mut c);
        obs.quit_all();
        assert_eq!(read(&mut c), serde_json::json!({ "type": "quit" }));
        assert_eq!(read_frame(&mut c).unwrap(), None);
        server.join().unwrap();
        assert_eq!(obs.linked(), 0);
    }

    #[test]
    fn without_consent_the_pipe_says_disabled_and_closes() {
        let name = unique_name("off");
        let obs = Arc::new(Observers::default());
        let server = serve_once(&name, false, obs.clone());
        let mut c = connect(&name);
        write_frame(&mut c, br#"{"type":"hello","protocol":1}"#).unwrap();
        assert_eq!(read(&mut c), serde_json::json!({ "type": "disabled" }));
        assert_eq!(read_frame(&mut c).unwrap(), None);
        server.join().unwrap();
        assert_eq!(obs.linked(), 0);
    }

    #[test]
    fn a_request_to_act_is_answered_with_an_error_and_nothing_else() {
        let name = unique_name("act");
        let obs = Arc::new(Observers::default());
        let server = serve_once(&name, true, obs.clone());
        let mut c = connect(&name);
        write_frame(&mut c, br#"{"type":"startFocus"}"#).unwrap();
        assert_eq!(read(&mut c), serde_json::json!({ "type": "error" }));
        assert_eq!(read_frame(&mut c).unwrap(), None);
        server.join().unwrap();
        assert_eq!(obs.linked(), 0);
    }

    #[test]
    fn a_plugin_that_leaves_frees_its_link() {
        let name = unique_name("gone");
        let obs = Arc::new(Observers::default());
        let server = serve_once(&name, true, obs.clone());
        let mut c = connect(&name);
        write_frame(&mut c, br#"{"type":"hello","protocol":1}"#).unwrap();
        read(&mut c);
        read(&mut c);
        drop(c);
        // The next change finds the pipe closed and ends the link.
        let mut t = timer();
        t.start(T0).unwrap();
        obs.publish(&t.snapshot(T0), || true);
        server.join().unwrap();
        assert_eq!(obs.linked(), 0);
    }
}
