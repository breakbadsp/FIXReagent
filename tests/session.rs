mod common;
use fixreagent::*;

fn event(id: u64, ms: u64, kind: EventKind) -> Event {
    Event {
        id: EventId(id),
        session: "A".into(),
        connection: ConnectionId(1),
        elapsed_ms: ms,
        kind,
    }
}
fn message(version: Version, id: u64, ms: u64, flow: Flow, body: &str) -> Event {
    let bytes = common::frame(version.begin_string(), body);
    event(
        id,
        ms,
        EventKind::Message(RecordedMessage::wire(flow, bytes)),
    )
}
fn probe(version: Version, flow: Flow) -> Event {
    message(
        version,
        1,
        0,
        flow,
        "35=1|49=A|56=B|34=1|52=20261213-10:00:00|112=PING|",
    )
}
fn reply(version: Version, id: u64, ms: u64, value: &str) -> Event {
    message(
        version,
        id,
        ms,
        Flow::Received,
        &format!("35=0|49=B|56=A|34={id}|52=20261213-10:00:01|112={value}|"),
    )
}

fn verdict(version: Version, events: &[Event], end: u64) -> Outcome {
    let profile = Profile::standard(version);
    let report = profile.analyze(events, end).unwrap();
    let mut live = profile.analyzer();
    for e in events {
        live.push(e).unwrap();
    }
    assert_eq!(live.finish(end).unwrap(), report);
    report
        .checks
        .iter()
        .find(|c| c.finding.rule == "session.test_request")
        .unwrap()
        .finding
        .outcome
}
#[test]
fn deadlines_and_capture_evidence() {
    use Outcome::*;
    for v in Version::ALL {
        let start = probe(v, Flow::Sent);
        for (ms, outcome) in [(1000, Pass), (2000, Pass), (2001, Fail)] {
            assert_eq!(
                verdict(v, &[start.clone(), reply(v, 2, ms, "PING")], 3000),
                outcome
            );
        }
        assert_eq!(
            verdict(
                v,
                &[
                    start.clone(),
                    reply(v, 2, 500, "OTHER"),
                    reply(v, 3, 800, "PING")
                ],
                2000
            ),
            Pass
        );
        assert_eq!(
            verdict(v, &[start.clone(), reply(v, 2, 500, "OTHER")], 2000),
            Fail
        );
        assert_eq!(verdict(v, std::slice::from_ref(&start), 1000), Inconclusive);
        assert_eq!(verdict(v, std::slice::from_ref(&start), 2000), Fail);
        assert_eq!(
            verdict(v, &[start.clone(), event(2, 500, EventKind::Gap)], 2000),
            Inconclusive
        );
        assert_eq!(verdict(v, &[probe(v, Flow::Failed)], 2000), TestError);
        assert_eq!(verdict(v, &[probe(v, Flow::Partial)], 2000), Inconclusive);
        let mut wrong = reply(v, 3, 1000, "PING");
        wrong.connection = ConnectionId(2);
        assert_eq!(
            verdict(v, &[start, event(2, 200, EventKind::Close), wrong], 2000),
            Inconclusive
        );
    }
}
#[test]
fn sequence_gap_is_independent_of_reply() {
    for v in Version::ALL {
        let events = [
            reply(v, 1, 0, "OTHER"),
            message(
                v,
                2,
                100,
                Flow::Sent,
                "35=1|49=A|56=B|34=1|52=20261213-10:00:00|112=PING|",
            ),
            reply(v, 3, 300, "PING"),
        ];
        assert_eq!(verdict(v, &events, 2000), Outcome::Pass);
        let report = Profile::standard(v).analyze(&events, 2000).unwrap();
        assert!(
            report
                .checks
                .iter()
                .any(|c| c.finding.rule == "sequence.gap")
        );
    }
}
#[test]
fn rejects_reference_the_original_error() {
    for v in Version::ALL {
        let order = message(
            v,
            1,
            1,
            Flow::Sent,
            "35=D|49=A|56=B|34=11|52=20261213-10:00:00|54=Z|",
        );
        let reject = message(
            v,
            2,
            2,
            Flow::Received,
            "35=3|49=B|56=A|34=4|52=20261213-10:00:00|45=11|371=54|372=D|373=5|",
        );
        let report = Profile::standard(v).analyze(&[order, reject], 2).unwrap();
        let check = report
            .checks
            .iter()
            .find(|c| c.finding.rule == "session.reject")
            .unwrap();
        assert_eq!(check.finding.outcome, Outcome::Pass);
        assert_eq!(check.events, [EventId(1), EventId(2)]);
    }
}

#[test]
fn recovery_and_recording_round_trip() {
    for v in Version::ALL {
        let profile = Profile::standard(v);
        let events = vec![
            reply(v, 1, 0, "A"),
            reply(v, 4, 10, "B"),
            reply(v, 2, 20, "C"),
            message(
                v,
                5,
                30,
                Flow::Received,
                "35=4|49=B|56=A|34=3|52=20261213-10:00:01|123=Y|36=3|",
            ),
            message(
                v,
                6,
                40,
                Flow::Received,
                "35=4|49=B|56=A|34=3|52=20261213-10:00:01|123=Y|36=4|",
            ),
        ];
        let recording = Recording::new(&profile, Policy::default(), 100, events);
        let mut encoded = vec![];
        recording.write(&mut encoded).unwrap();
        let replay = Recording::read(encoded.as_slice()).unwrap();
        assert_eq!(recording, replay);
        let other = if v == Version::Fix42 {
            Version::Fix44
        } else {
            Version::Fix42
        };
        assert!(replay.replay(&Profile::standard(other)).is_err());
        let report = replay.replay(&profile).unwrap();
        let updates: Vec<_> = report
            .checks
            .iter()
            .map(|c| (c.finding.rule.as_str(), c.finding.observed.as_str()))
            .collect();
        assert_eq!(
            updates,
            [
                ("sequence.gap", "missing 2..=3"),
                ("sequence.repeat", "decrease without PossDupFlag"),
                ("sequence.recovery", "missing 3..=3"),
                ("sequence.reset", "invalid reset"),
                ("sequence.recovery", "no gaps")
            ]
        );
    }
}

#[test]
fn completed_write_starts_timer() {
    for v in Version::ALL {
        let EventKind::Message(message) = probe(v, Flow::Unconfirmed).kind else {
            unreachable!()
        };
        let events = [
            event(1, 0, EventKind::Attempt(message)),
            event(
                2,
                1500,
                EventKind::WriteResult {
                    attempt: EventId(1),
                    flow: Flow::Sent,
                },
            ),
            reply(v, 3, 3500, "PING"),
        ];
        assert_eq!(verdict(v, &events, 3500), Outcome::Pass);
        let profile = Profile::standard(v);
        assert!(profile.analyze(&events, 3400).is_err());
        assert!(profile.analyze([&events[0], &events[0]], 3500).is_err());
    }
}

#[test]
fn lost_capture_and_wrong_identity_cannot_pass() {
    for v in Version::ALL {
        let logon = message(
            v,
            1,
            0,
            Flow::Sent,
            "35=A|49=A|56=B|34=1|52=20261213-10:00:00|98=0|108=30|",
        );
        let wrong = message(
            v,
            3,
            900,
            Flow::Received,
            "35=0|49=OTHER|56=A|34=1|52=20261213-10:00:01|112=PING|",
        );
        let mut request = probe(v, Flow::Sent);
        request.id = EventId(2);
        assert_eq!(verdict(v, &[logon, request, wrong], 2000), Outcome::Fail);
        let mut cut = reply(v, 2, 1000, "PING");
        if let EventKind::Message(m) = &mut cut.kind {
            m.capture = Capture::Truncated;
        }
        assert_eq!(
            verdict(v, &[probe(v, Flow::Sent), cut], 2000),
            Outcome::Inconclusive
        );
    }
}

#[test]
fn late_gap_notification_cannot_establish_a_timeout() {
    for version in Version::ALL {
        let events = [probe(version, Flow::Sent), event(2, 3000, EventKind::Gap)];
        assert_eq!(verdict(version, &events, 4000), Outcome::Inconclusive);
    }
}
#[test]
fn unconfirmed_attempts_and_reused_ids_remain_inconclusive() {
    for version in Version::ALL {
        let first = probe(version, Flow::Sent);
        let mut second = first.clone();
        second.id = EventId(2);
        let answer = reply(version, 3, 1000, "PING");
        assert_eq!(
            verdict(version, &[first.clone(), second, answer], 2000),
            Outcome::Inconclusive
        );
        let EventKind::Message(m) = first.kind else {
            unreachable!()
        };
        assert_eq!(
            verdict(version, &[event(1, 0, EventKind::Attempt(m))], 3000),
            Outcome::Inconclusive
        );
    }
}

#[test]
fn time_policy_and_logon_interval_are_independent() {
    for v in Version::ALL {
        let a = message(
            v,
            1,
            0,
            Flow::Sent,
            "35=A|49=A|56=B|34=1|52=20261213-10:00:00|98=0|108=30|",
        );
        let mut b = message(
            v,
            2,
            100,
            Flow::Received,
            "35=A|49=B|56=A|34=1|52=20261213-10:00:00|98=0|108=60|",
        );
        if let EventKind::Message(ref mut m) = b.kind {
            m.utc_ms = Some(0)
        }
        let profile = Profile::standard(v);
        let mut analyzer = profile.with_policy(Policy {
            max_clock_skew_ms: Some(1000),
            ..Default::default()
        });
        analyzer.push(&a).unwrap();
        analyzer.push(&b).unwrap();
        for rule in ["time.deviation", "session.logon"] {
            assert!(
                analyzer
                    .checks()
                    .iter()
                    .any(|c| c.finding.rule == rule && c.finding.outcome == Outcome::Fail)
            )
        }
    }
}

#[test]
fn interruptions_and_missing_cases_never_certify() {
    for version in Version::ALL {
        let profile = Profile::standard(version);
        let mut recording = Recording::new(&profile, Policy::default(), 0, vec![]);
        recording.header.run = Some(Run {
            target: "loopback".into(),
            role: Role::Initiator,
            aborted: false,
            build: None,
        });
        let (_, certificate) = recording.certify(&profile).unwrap();
        assert_eq!(certificate.outcome, Outcome::Inconclusive);
        assert!(
            certificate
                .cases
                .iter()
                .all(|case| case.outcome == Outcome::Skipped)
        );
        recording.header.run.as_mut().unwrap().aborted = true;
        assert_eq!(
            recording.certify(&profile).unwrap().1.outcome,
            Outcome::TestError
        );
    }
}

#[test]
fn logon_interrupted_before_reply_is_inconclusive() {
    for version in Version::ALL {
        let start = message(
            version,
            1,
            0,
            Flow::Sent,
            "35=A|49=A|56=B|34=1|52=20261213-10:00:00|98=0|108=30|",
        );
        for end in [EventKind::Gap, EventKind::Close, EventKind::Tick] {
            let report = Profile::standard(version)
                .analyze(&[start.clone(), event(2, 100, end)], 100)
                .unwrap();
            assert!(
                report
                    .checks
                    .iter()
                    .any(|c| c.finding.rule == "session.logon"
                        && c.finding.outcome == Outcome::Inconclusive)
            )
        }
    }
}

#[test]
fn incomplete_reset_cannot_prove_a_peer_violation() {
    for v in Version::ALL {
        let mut reset = message(
            v,
            1,
            0,
            Flow::Received,
            "35=4|49=B|56=A|34=1|52=20261213-10:00:01|123=Y|",
        );
        if let EventKind::Message(m) = &mut reset.kind {
            m.capture = Capture::Truncated;
        }
        let report = Profile::standard(v).analyze(&[reset], 0).unwrap();
        assert!(
            report
                .checks
                .iter()
                .all(|c| c.finding.outcome != Outcome::Fail)
        );
    }
}

#[test]
fn another_session_cannot_expire_a_request_before_its_gap_is_known() {
    let v = Version::Fix44;
    let mut unrelated = event(2, 2500, EventKind::Tick);
    unrelated.session = "B".into();
    let events = [
        probe(v, Flow::Sent),
        unrelated,
        event(3, 3000, EventKind::Gap),
    ];
    assert_eq!(verdict(v, &events, 4000), Outcome::Inconclusive);
}
