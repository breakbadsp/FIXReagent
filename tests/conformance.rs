mod common;
use Scenario::*;
use fixreagent::*;

fn record(profile: &Profile, rows: &[(Flow, u64, &str)], end: u64) -> Recording {
    let events = rows
        .iter()
        .enumerate()
        .map(|(i, &(flow, ms, body))| Event {
            id: EventId(i as u64 + 1),
            session: "A".into(),
            connection: ConnectionId(1),
            elapsed_ms: ms,
            kind: EventKind::Message(RecordedMessage::wire(
                flow,
                common::frame(profile.version().begin_string(), body),
            )),
        })
        .collect();
    Recording::new(profile, Policy::default(), end, events)
}

#[test]
fn passive_coverage_only_credits_the_peer() {
    use Flow::*;
    let p = Profile::standard(Version::Fix44);
    let log = record(
        &p,
        &[
            (
                Received,
                0,
                "35=1|49=B|56=A|34=1|52=20261213-10:00:00|112=PING|",
            ),
            (
                Sent,
                1,
                "35=0|49=A|56=B|34=1|52=20261213-10:00:00|112=PING|",
            ),
        ],
        2000,
    );
    let report = log.coverage(&p).unwrap();
    assert_eq!(report.outcome(TestRequest), Outcome::Skipped);
    assert_eq!(report.outcome(PeerMessage), Outcome::Pass);
    assert!(report.missing(false).contains(&TestRequest));
    assert!(!report.missing(false).contains(&BadChecksum));
}

#[test]
fn passive_order_checks_use_exact_decimals_and_separate_sessions() {
    use Flow::*;
    let p = Profile::standard(Version::Fix44);
    let mut log = record(
        &p,
        &[
            (
                Received,
                0,
                "35=8|49=B|56=A|34=1|52=20261213-10:00:00|37=X|17=E1|150=F|39=1|55=IBM|54=1|38=0.3|151=0.1|14=0.2|6=10|",
            ),
            (
                Received,
                1,
                "35=8|49=B|56=A|34=2|52=20261213-10:00:00|37=X|17=E2|150=F|39=1|55=IBM|54=1|38=0.3|151=0.1|14=0.1|6=10|",
            ),
        ],
        20,
    );
    let report = log.coverage(&p).unwrap();
    assert_eq!(report.outcome(PeerMessage), Outcome::Pass, "{report:?}");
    assert_eq!(report.outcome(OrderQuantities), Outcome::Fail);
    assert_eq!(report.outcome(OrderProgress), Outcome::Fail);
    log.events[1].session = "C".into();
    assert_eq!(
        log.coverage(&p).unwrap().outcome(OrderProgress),
        Outcome::Skipped
    );
    log.events.pop();
    assert_eq!(
        log.coverage(&p).unwrap().outcome(OrderQuantities),
        Outcome::Pass
    );
}

fn config() -> PlanOptions {
    PlanOptions {
        isolated: true,
        seed: 17,
        ..PlanOptions::new("A", "B", 1797156000000)
    }
}

#[test]
fn every_generated_session_can_run_and_replay() {
    for version in Version::ALL {
        let p = Profile::standard(version);
        for spec in catalogue().filter(|s| s.mode != Mode::Observe) {
            let case = spec.scenario;
            let plan = p.plan(case, &config()).unwrap();
            let mut log = plan.recording();
            let mut replies = 0;
            for n in 1..=9 {
                let kind = match plan.next(&p, &log).unwrap() {
                    Action::Send { mut message } => {
                        message.flow = Flow::Sent;
                        EventKind::Message(message)
                    }
                    Action::Wait { scenario, .. } => {
                        replies += 1;
                        let (seq, kind, fields) = match scenario {
                            Logon => (1, "A", "98=0|108=30|".to_string()),
                            Logout => (2, "5", String::new()),
                            TestRequest | GapFill | Reset => {
                                (2, "0", format!("112={}|", plan.test_req_id))
                            }
                            SequenceGap | BadChecksum | BadLength => {
                                (2, "2", "7=2|16=0|".to_string())
                            }
                            MissingTestReqId => (2, "3", "45=2|371=112|372=1|373=1|".to_string()),
                            Resend => {
                                (1, "4", "43=Y|122=20261213-09:59:59|123=Y|36=2|".to_string())
                            }
                            _ => unreachable!(),
                        };
                        let body =
                            format!("35={kind}|49=B|56=A|34={seq}|52=20261213-10:00:00|{fields}");
                        EventKind::Message(RecordedMessage::wire(
                            Flow::Received,
                            common::frame(version.begin_string(), &body),
                        ))
                    }
                    Action::Done { outcome } => {
                        assert_eq!(
                            outcome,
                            Outcome::Pass,
                            "{version:?} {case:?} {:?}",
                            log.coverage(&p)
                        );
                        break;
                    }
                };
                log.header.end_ms = n;
                log.events.push(Event {
                    id: EventId(n),
                    session: "test".into(),
                    connection: ConnectionId(1),
                    elapsed_ms: n,
                    kind,
                });
            }
            assert_eq!(replies, if case == Logon { 1 } else { 2 }, "{case:?}");
            let mut bytes = vec![];
            log.write(&mut bytes).unwrap();
            let replay = Recording::read(&bytes[..]).unwrap();
            assert_eq!(
                replay.coverage(&p).unwrap().outcome(case),
                Outcome::Pass,
                "{case:?}"
            );
        }
    }
}

#[test]
fn one_mutation_preserves_all_other_framing_checks() {
    let p = Profile::standard(Version::Fix44);
    let bytes = common::frame("FIX.4.4", "35=1|49=A|56=B|34=1|52=20261213-10:00:00|112=X|");
    for (edit, rule) in [
        (Mutation::Remove { tag: 112 }, "field.required"),
        (Mutation::Duplicate { tag: 112 }, "field.duplicate"),
        (Mutation::BadLength, "frame.length"),
        (Mutation::BadChecksum, "frame.checksum"),
    ] {
        let changed = p.mutate(&bytes, &edit).unwrap();
        let result = p.validate(Input::wire(&changed));
        assert_eq!(
            result
                .findings
                .iter()
                .map(|f| f.rule.as_str())
                .collect::<Vec<_>>(),
            [rule]
        );
    }
    assert!(
        p.mutate(
            &bytes,
            &Mutation::Replace {
                tag: 112,
                value: "A\x0135=0".into()
            }
        )
        .is_err()
    );
}

#[test]
fn covering_rows_preserve_each_legal_interaction() {
    use std::collections::BTreeSet;
    let rows: Vec<Vec<u32>> = (0..32)
        .filter(|n| n & 3 != 3)
        .map(|n| (0..5).map(|i| (n >> i) & 1).collect())
        .collect();
    for strength in [2, 3] {
        let selected = covering_rows(&rows, strength, 47).unwrap();
        assert_eq!(selected, covering_rows(&rows, strength, 47).unwrap());
        assert!(selected.len() < rows.len());
        for mask in (0u32..32).filter(|n| n.count_ones() == strength) {
            let project = |i: usize| {
                rows[i]
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| mask & (1 << j) != 0)
                    .map(|(_, x)| *x)
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                selected
                    .iter()
                    .copied()
                    .map(project)
                    .collect::<BTreeSet<_>>(),
                (0..rows.len()).map(project).collect::<BTreeSet<_>>()
            );
        }
    }
}

#[test]
fn reduced_recording_reproduces_the_same_peer_failure() {
    let p = Profile::standard(Version::Fix44);
    let mut log = record(
        &p,
        &[
            (
                Flow::Sent,
                1,
                "35=1|49=A|56=B|34=1|52=20261213-10:00:00|112=X|",
            ),
            (
                Flow::Received,
                2,
                "35=0|49=B|56=A|34=1|52=20261213-10:00:00|112=Y|",
            ),
        ],
        2001,
    );
    let reduced = log.reduce_failure(&p, TestRequest).unwrap();
    assert_eq!(reduced.events.len(), 1);
    assert_eq!(
        reduced.coverage(&p).unwrap().outcome(TestRequest),
        Outcome::Fail
    );
    log.header.end_ms = 100;
    assert!(log.reduce_failure(&p, TestRequest).is_err());
}

#[test]
fn no_implicit_negative_tests_or_success_from_silence() {
    let p = Profile::standard(Version::Fix44);
    assert!(p.plan(BadChecksum, &PlanOptions::new("A", "B", 0)).is_err());
    let plan = p.plan(Logon, &config()).unwrap();
    let mut log = plan.recording();
    let Action::Send { mut message } = plan.next(&p, &log).unwrap() else {
        panic!()
    };
    message.flow = Flow::Sent;
    log.events.push(Event {
        id: EventId(1),
        session: "A".into(),
        connection: ConnectionId(1),
        elapsed_ms: 0,
        kind: EventKind::Message(message),
    });
    log.header.end_ms = 2000;
    assert!(matches!(
        plan.next(&p, &log).unwrap(),
        Action::Done {
            outcome: Outcome::Fail
        }
    ));
    log.events.push(Event {
        id: EventId(2),
        session: "A".into(),
        connection: ConnectionId(1),
        elapsed_ms: 2000,
        kind: EventKind::Gap,
    });
    assert!(matches!(
        plan.next(&p, &log).unwrap(),
        Action::Done {
            outcome: Outcome::Inconclusive
        }
    ));
}

#[test]
fn passive_and_active_timeouts_agree_with_or_without_a_gap() {
    let p = Profile::standard(Version::Fix44);
    let plan = p.plan(Logon, &config()).unwrap();
    let mut log = plan.recording();
    let Action::Send { mut message } = plan.next(&p, &log).unwrap() else {
        panic!()
    };
    message.flow = Flow::Sent;
    log.events.push(Event {
        id: EventId(1),
        session: "A".into(),
        connection: ConnectionId(1),
        elapsed_ms: 0,
        kind: EventKind::Message(message),
    });
    log.header.end_ms = 2000;
    assert_eq!(log.coverage(&p).unwrap().outcome(Logon), Outcome::Fail);
    log.events.push(Event {
        id: EventId(2),
        session: "A".into(),
        connection: ConnectionId(1),
        elapsed_ms: 2000,
        kind: EventKind::Gap,
    });
    assert_eq!(
        log.coverage(&p).unwrap().outcome(Logon),
        Outcome::Inconclusive
    );
}

#[test]
fn bad_logon_sequence_stops_the_active_plan() {
    let p = Profile::standard(Version::Fix44);
    let plan = p.plan(TestRequest, &config()).unwrap();
    let mut log = plan.recording();
    let Action::Send { mut message } = plan.next(&p, &log).unwrap() else {
        panic!()
    };
    message.flow = Flow::Sent;
    let mut rows = record(
        &p,
        &[
            (Flow::Sent, 0, ""),
            (
                Flow::Received,
                1,
                "35=A|49=B|56=A|34=9|52=20261213-10:00:00|98=0|108=30|",
            ),
        ],
        1,
    );
    rows.events[0].kind = EventKind::Message(message);
    log.events = rows.events;
    log.header.end_ms = 1;
    assert!(matches!(
        plan.next(&p, &log).unwrap(),
        Action::Done {
            outcome: Outcome::Inconclusive
        }
    ));
}

#[test]
fn every_active_case_distinguishes_silence_from_a_capture_gap() {
    for version in Version::ALL {
        let p = Profile::standard(version);
        for spec in catalogue().filter(|s| s.mode != Mode::Observe) {
            let plan = p.plan(spec.scenario, &config()).unwrap();
            let (mut log, outcome) = plan
                .simulate(&p, 42, 0, |_, bytes| {
                    let sent = p.validate(Input::wire(bytes));
                    if spec.scenario != Logon && sent.text(35) == Some("A") {
                        Ok(vec![common::frame(
                            version.begin_string(),
                            "35=A|49=B|56=A|34=1|52=20261213-10:00:00|98=0|108=30|",
                        )])
                    } else {
                        Ok(vec![])
                    }
                })
                .unwrap();
            assert_eq!(outcome, Outcome::Fail, "{:?}", spec.scenario);
            assert_eq!(log.coverage(&p).unwrap().outcome(spec.scenario), outcome);
            log.events.push(Event {
                id: EventId(100),
                session: "plan".into(),
                connection: ConnectionId(1),
                elapsed_ms: log.header.end_ms,
                kind: EventKind::Gap,
            });
            assert_eq!(
                log.coverage(&p).unwrap().outcome(spec.scenario),
                Outcome::Inconclusive
            );
        }
    }
}

#[test]
fn answering_a_corrupt_request_is_a_failure_even_if_a_resend_follows() {
    let p = Profile::standard(Version::Fix44);
    for scenario in [BadLength, BadChecksum] {
        let plan = p.plan(scenario, &config()).unwrap();
        let (_, outcome) = plan
            .simulate(&p, 47, 0, |_, bytes| {
                let m = p.validate(Input::wire(bytes));
                let body = match m.text(35).unwrap() {
                    "A" => "35=A|49=B|56=A|34=1|52=20261213-10:00:00|98=0|108=30|".into(),
                    "1" => format!(
                        "35=0|49=B|56=A|34=2|52=20261213-10:00:00|112={}|",
                        plan.test_req_id
                    ),
                    _ => "35=2|49=B|56=A|34=3|52=20261213-10:00:00|7=2|16=0|".into(),
                };
                Ok(vec![common::frame("FIX.4.4", &body)])
            })
            .unwrap();
        assert_eq!(outcome, Outcome::Fail);
    }
}
