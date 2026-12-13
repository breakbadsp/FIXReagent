use fix_session::State;
use fixreagent::{ConnectionId, Outcome, Profile, Version};
use fixreagent_fixtester::History;
use fixtester_desktop::{
    store::Store,
    transport::{Phase, Sessions},
};
use std::time::{Duration, Instant};

fn wait(mut condition: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < end, "loopback deadline");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn saved_and_live_agree_without_advancing_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("session.sqlite")).unwrap();
    let pair = store.create_loopback_pair().unwrap();
    let profiles = store.profiles().unwrap();
    let mut sessions = Sessions::default();
    let id = pair.initiator_id;
    let profile = Profile::standard(Version::Fix44);
    let mut live = profile.analyzer();
    let mut history = History::new(id, ConnectionId(1));
    for side in [pair.acceptor_id, id] {
        let saved = profiles.iter().find(|p| p.id == side).unwrap();
        sessions.start(&store, saved.clone()).unwrap();
        wait(|| {
            sessions
                .status(side)
                .is_some_and(|s| matches!(s.phase, Phase::Listening | Phase::Link(State::Active)))
        });
    }
    for e in history.poll(&store).unwrap() {
        live.push(&e).unwrap();
    }
    sessions.send_test_request(id).unwrap();
    wait(|| {
        for e in history.poll(&store).unwrap() {
            live.push(&e).unwrap();
        }
        live.checks()
            .iter()
            .any(|c| c.finding.rule == "session.test_request" && c.finding.outcome == Outcome::Pass)
    });
    let before = sessions.status(id).unwrap();
    let saved = History::new(id, ConnectionId(1)).poll(&store).unwrap();
    let end = saved.last().unwrap().elapsed_ms;
    let report = profile.analyze(&saved, end).unwrap();
    assert_eq!(live.finish(end).unwrap(), report);
    check_cli(&profile, saved.clone(), end, Outcome::Pass);
    let mut damaged = saved;
    let fixreagent::EventKind::Message(first) = &mut damaged[0].kind else {
        unreachable!()
    };
    first.bytes[0] = b'7';
    check_cli(&profile, damaged, end, Outcome::Fail);
    let after = sessions.status(id).unwrap();
    assert_eq!(before.seq, after.seq);
    assert_eq!(before.phase, after.phase);
    store.clear_history(id).unwrap();
    let missed = history.poll(&store).unwrap();
    assert_eq!(missed.len(), 1);
    assert_eq!(missed[0].kind, fixreagent::EventKind::Gap);
    assert!(history.poll(&store).unwrap().is_empty());
}

fn check_cli(profile: &Profile, events: Vec<fixreagent::Event>, end: u64, expected: Outcome) {
    use fixreagent::{Policy, Recording};
    let recording = Recording::new(profile, Policy::default(), end, events);
    let report = recording.replay(profile).unwrap();
    assert!(report.checks.iter().any(|c| c.finding.outcome == expected));
    let file = tempfile::NamedTempFile::new().unwrap();
    recording.write(file.as_file()).unwrap();
    let output = std::process::Command::new(
        std::env::var_os("FIXREAGENT_BIN").expect("Use tools/check-hosts.sh"),
    )
    .args(["--json", "replay"])
    .arg(file.path())
    .output()
    .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["report"], serde_json::to_value(report).unwrap());
}

#[test]
fn analysis_cannot_change_the_fix_tester_reply() {
    use fix_codec::{Decoder, Encoder, UtcMillis, write_utc_timestamp};
    use fix_session::{Config, Role, SequenceNumbers, Session};
    use fixreagent::Input;

    let now = UtcMillis(1_700_000_000_000);
    let profile = Profile::standard(Version::Fix44);
    let config = Config::new(Role::Acceptor, b"FIX.4.4", b"B", b"A");
    let mut baseline = Session::new(config.clone(), SequenceNumbers::default());
    let mut observed = Session::new(config, SequenceNumbers::default());
    baseline.on_connected(now);
    observed.on_connected(now);
    let mut encoder = Encoder::new(4096);
    let mut decoder = Decoder::new(64);
    let mut stamp = [0; 21];
    for (seq, kind) in [(1, "A"), (2, "1")] {
        let mut body = encoder.start(kind.as_bytes());
        body.field(49, b"A")
            .field(56, b"B")
            .field_u64(34, seq)
            .field(52, write_utc_timestamp(now, &mut stamp));
        if seq == 1 {
            body.field(98, b"0").field(108, b"30");
        } else {
            body.field(112, b"PING");
        }
        let bytes = body.finish(b"FIX.4.4").unwrap();
        let message = decoder.decode(bytes).unwrap();
        baseline.on_message(now, &message);
        let mut expected = vec![];
        baseline.take_output(&mut expected);
        assert_eq!(
            profile.validate(Input::wire(bytes)).outcome(),
            Outcome::Pass
        );
        observed.on_message(now, &message);
        let mut actual = vec![];
        observed.take_output(&mut actual);
        assert!(!expected.is_empty());
        assert_eq!(expected, actual);
        assert_eq!(baseline.state(), observed.state());
        assert_eq!(baseline.sequence_numbers(), observed.sequence_numbers());
    }
}
