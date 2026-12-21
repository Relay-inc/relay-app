use relay_protocol::*;
use serde_json::{json, Value};

fn hello(epoch: Option<u64>, cursor: Option<u64>) -> Frame {
    Frame::Hello { version: VERSION, caps: vec![], device: "a".into(), epoch, cursor, passive: false }
}

fn ev(n: u64) -> Value {
    json!({ "k": n })
}

fn host_with(events: u64, cap: usize) -> Host {
    let mut h = Host::new(7, json!({ "n": 0 }), cap);
    for i in 1..=events {
        h.append(ev(i), json!({ "n": i }));
    }
    h
}

fn no_apply(_: &str, _: &Value) -> Outcome {
    panic!("must not apply")
}

#[test]
fn resume_inside_the_ring_replays_exactly_the_missing_events() {
    let mut h = host_with(3, 16);
    let mut s = Subscriber::new("a", false, 1);
    for f in h.receive("a", s.connect().remove(0), 0, no_apply) {
        s.receive(f);
    }
    assert_eq!((s.epoch(), s.cursor()), (Some(7), 3));
    h.drop_subscriber("a");
    h.append(ev(4), json!({ "n": 4 }));
    h.append(ev(5), json!({ "n": 5 }));
    let out = h.receive("a", s.connect().remove(0), 1, no_apply);
    assert_eq!(out, vec![Frame::Event { seq: 4, payload: ev(4) }, Frame::Event { seq: 5, payload: ev(5) }]);
}

#[test]
fn foreign_epoch_or_cursor_outside_the_ring_gives_reset_then_state() {
    let mut h = host_with(5, 2);
    let state = Frame::State { epoch: 7, seq: 5, state: json!({ "n": 5 }) };
    let reset = |reason: &str| Frame::Reset { epoch: 7, reason: reason.into() };
    let out = h.receive("a", hello(Some(99), Some(5)), 0, no_apply);
    assert_eq!(out, vec![reset("epoch changed"), state.clone()]);
    // ring holds 4..=5, so cursor 1 is gone
    let out = h.receive("a", hello(Some(7), Some(1)), 0, no_apply);
    assert_eq!(out, vec![reset("cursor out of range"), state.clone()]);
    let out = h.receive("a", hello(None, None), 0, no_apply);
    assert_eq!(out, vec![state]);
}

#[test]
fn duplicate_command_id_returns_the_stored_result() {
    let mut h = host_with(0, 8);
    let cmd = Frame::Cmd { id: "c1".into(), kind: "add".into(), body: json!({}), epoch: 7 };
    let mut applied = 0;
    let a = h.receive("a", cmd.clone(), 0, |_, _| {
        applied += 1;
        Outcome::Rejected("nope".into())
    });
    let b = h.receive("a", cmd, 0, no_apply);
    assert_eq!(applied, 1);
    assert_eq!(a, vec![Frame::Result { id: "c1".into(), outcome: Outcome::Rejected("nope".into()) }]);
    assert_eq!(a, b);
}

#[test]
fn command_for_another_epoch_is_rejected_unapplied() {
    let mut h = host_with(0, 8);
    let cmd = Frame::Cmd { id: "c1".into(), kind: "add".into(), body: json!({}), epoch: 6 };
    let out = h.receive("a", cmd, 0, no_apply);
    assert!(matches!(&out[..], [Frame::Result { outcome: Outcome::Rejected(_), .. }]));
}

#[test]
fn unknown_frame_kind_is_skipped() {
    let f = Frame::decode(r#"{"t":"from_the_future","x":1}"#).unwrap();
    assert_eq!(f, Frame::Unknown);
    let mut s = Subscriber::new("a", false, 1);
    let step = s.receive(f);
    assert!(step.update.is_none() && step.reply.is_empty() && step.done.is_empty() && !step.reconnect);
}

#[test]
fn frames_round_trip_as_single_lines() {
    let f = Frame::Cmd { id: "c".into(), kind: "k".into(), body: json!({ "a": [1, 2] }), epoch: 3 };
    let line = f.encode();
    assert!(!line.contains('\n'));
    assert_eq!(Frame::decode(&line).unwrap(), f);
}

#[test]
fn silent_subscriber_is_dead_after_two_missed_heartbeats() {
    let mut h = host_with(0, 8);
    h.receive("a", hello(None, None), 0, no_apply);
    assert!(h.dead(2 * HEARTBEAT_MS).is_empty());
    assert_eq!(h.dead(2 * HEARTBEAT_MS + 1), vec!["a".to_string()]);
    h.receive("a", Frame::Pong { ts: 0 }, 2 * HEARTBEAT_MS, no_apply);
    assert!(h.dead(2 * HEARTBEAT_MS + 1).is_empty());
    assert!(h.pings(HEARTBEAT_MS - 1).is_empty());
    assert_eq!(h.pings(HEARTBEAT_MS).len(), 1);
    assert!(h.pings(HEARTBEAT_MS + 1).is_empty());
}

#[test]
fn subscriber_ignores_duplicates_and_asks_to_reconnect_on_a_gap() {
    let mut s = Subscriber::new("a", false, 1);
    s.receive(Frame::State { epoch: 7, seq: 2, state: json!({}) });
    let dup = s.receive(Frame::Event { seq: 2, payload: ev(2) });
    assert!(dup.update.is_none() && !dup.reconnect);
    assert_eq!(dup.reply, vec![Frame::Ack { seq: 2 }]);
    let gap = s.receive(Frame::Event { seq: 4, payload: ev(4) });
    assert!(gap.update.is_none() && gap.reconnect && s.cursor() == 2);
    let ok = s.receive(Frame::Event { seq: 3, payload: ev(3) });
    assert_eq!(ok.update, Some(Update::Event(3, ev(3))));
    assert_eq!(ok.reply, vec![Frame::Ack { seq: 3 }]);
}

#[test]
fn outbox_resends_same_ids_after_reconnect_and_reports_each_outcome_once() {
    let mut s = Subscriber::new("a", false, 1);
    s.receive(Frame::State { epoch: 7, seq: 0, state: json!({}) });
    let (id1, _) = s.command("add", json!({ "v": 1 }));
    let (id2, _) = s.command("add", json!({ "v": 2 }));
    let ids = |frames: &[Frame]| {
        frames.iter().filter_map(|f| if let Frame::Cmd { id, .. } = f { Some(id.clone()) } else { None }).collect::<Vec<_>>()
    };
    assert_eq!(ids(&s.connect()), vec![id1.clone(), id2.clone()]);
    let res = Frame::Result { id: id1.clone(), outcome: Outcome::Applied };
    assert_eq!(s.receive(res.clone()).done, vec![(id1, Outcome::Applied)]);
    assert!(s.receive(res).done.is_empty());
    assert_eq!(ids(&s.connect()), vec![id2]);
}

#[test]
fn trim_follows_the_lowest_ack_of_non_passive_subscribers() {
    let mut h = host_with(4, 16);
    let passive = Frame::Hello { version: VERSION, caps: vec![], device: "p".into(), epoch: None, cursor: None, passive: true };
    h.receive("a", hello(None, None), 0, no_apply);
    h.receive("p", passive, 0, no_apply);
    assert_eq!(h.min_acked(), Some(4));
    h.append(ev(5), json!({}));
    h.append(ev(6), json!({}));
    h.receive("a", Frame::Ack { seq: 5 }, 0, no_apply);
    assert_eq!(h.min_acked(), Some(5));
    h.trim(5);
    // a subscriber at cursor 4 can no longer resume
    let out = h.receive("b", hello(Some(7), Some(4)), 0, no_apply);
    assert!(matches!(&out[0], Frame::Reset { .. }));
}

#[test]
fn a_restarted_subscriber_does_not_reuse_command_ids() {
    let mut h = Host::new(7, json!({}), 8);
    let mut applied = 0;
    for nonce in [1, 2] {
        let mut s = Subscriber::new("a", false, nonce);
        s.receive(Frame::State { epoch: 7, seq: 0, state: json!({}) });
        let (_, cmd) = s.command("add", json!({}));
        h.receive("a", cmd, 0, |_, _| {
            applied += 1;
            Outcome::Applied
        });
    }
    assert_eq!(applied, 2);
}

#[test]
fn a_withdrawn_command_is_not_resent_and_reports_no_outcome() {
    let mut s = Subscriber::new("a", false, 1);
    s.receive(Frame::State { epoch: 7, seq: 0, state: json!({}) });
    let (keep, _) = s.command("input", json!({"line": "keep"}));
    let (gone, _) = s.command("input", json!({"line": "gone"}));
    s.withdraw(&gone);
    assert_eq!(s.pending(), 1);
    // hello, then only the command that is still wanted
    let sent: Vec<_> = s.connect().into_iter().skip(1).map(|f| match f { Frame::Cmd { id, .. } => id, f => panic!("{f:?}") }).collect();
    assert_eq!(sent, [keep.clone()]);
    // a result that was on its way anyway is nobody's any more
    assert!(s.receive(Frame::Result { id: gone, outcome: Outcome::Applied }).done.is_empty());
    assert_eq!(s.receive(Frame::Result { id: keep.clone(), outcome: Outcome::Applied }).done, [(keep, Outcome::Applied)]);
}

// a new instance of a device (an app restart) that asks for its backlog gets what it had not acknowledged
fn left_after(h: &mut Host, acked_up_to: u64) {
    let mut s = Subscriber::new("a", false, 1);
    for f in h.receive("a", s.connect().remove(0), 0, no_apply) { s.receive(f); }
    assert_eq!(s.cursor(), acked_up_to);
    h.drop_subscriber("a");
}

#[test]
fn a_returning_device_with_the_capability_gets_the_events_after_its_last_ack() {
    let mut h = host_with(3, 16);
    left_after(&mut h, 3);
    h.append(ev(4), json!({ "n": 4 }));
    h.append(ev(5), json!({ "n": 5 }));
    let mut s = Subscriber::new("a", false, 2).with_caps(&[CAP_BACKLOG]);
    let out = h.receive("a", s.connect().remove(0), 2, no_apply);
    assert_eq!(out.len(), 3);
    let Frame::State { seq, state, .. } = &out[0] else { panic!("{out:?}") };
    assert_eq!((*seq, state["n"].clone(), state[REPLAY_TO].clone()), (3, json!(5), json!(5)));
    assert_eq!(out[1..], [Frame::Event { seq: 4, payload: ev(4) }, Frame::Event { seq: 5, payload: ev(5) }]);
    // the subscriber takes it as an ordinary stream: no gap, no reset
    for f in out { assert!(!s.receive(f).reconnect); }
    assert_eq!(s.cursor(), 5);
}

#[test]
fn without_the_capability_a_new_instance_gets_a_fresh_state_only() {
    let mut h = host_with(3, 16);
    left_after(&mut h, 3);
    h.append(ev(4), json!({ "n": 4 }));
    let mut s = Subscriber::new("a", false, 2);
    let out = h.receive("a", s.connect().remove(0), 2, no_apply);
    assert_eq!(out, vec![Frame::State { epoch: 7, seq: 4, state: json!({ "n": 4 }) }]);
}

#[test]
fn a_backlog_the_ring_no_longer_holds_is_a_fresh_state() {
    let mut h = host_with(3, 2);
    left_after(&mut h, 3);
    for n in 4..=6 { h.append(ev(n), json!({ "n": n })); }
    let mut s = Subscriber::new("a", false, 2).with_caps(&[CAP_BACKLOG]);
    let out = h.receive("a", s.connect().remove(0), 2, no_apply);
    assert_eq!(out, vec![Frame::State { epoch: 7, seq: 6, state: json!({ "n": 6 }) }]);
}
