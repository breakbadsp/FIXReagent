mod common;
use fixreagent::*;

fn frame(
    version: Version,
    id: u64,
    connection: u64,
    flow: Flow,
    kind: &str,
    seq: u32,
    fields: &str,
) -> Event {
    let peers = if flow == Flow::Sent {
        "49=CLIENT|56=BROKER"
    } else {
        "49=BROKER|56=CLIENT"
    };
    let body = format!("35={kind}|{peers}|34={seq}|52=20261213-10:00:00|{fields}");
    let raw = common::frame(version.begin_string(), &body);
    Event {
        id: EventId(id),
        session: "orders".into(),
        connection: ConnectionId(connection),
        elapsed_ms: id * 100,
        kind: EventKind::Message(RecordedMessage::wire(flow, raw)),
    }
}

#[test]
fn reconnect_keeps_history_until_a_confirmed_reset() {
    for v in Version::ALL {
        let events = [
            frame(v, 1, 1, Flow::Received, "0", 1, ""),
            frame(v, 2, 2, Flow::Received, "A", 4, "98=0|108=30|"),
            frame(v, 3, 2, Flow::Sent, "A", 1, "98=0|108=30|"),
            frame(v, 4, 2, Flow::Sent, "2", 2, "7=2|16=3|"),
            frame(
                v,
                5,
                2,
                Flow::Received,
                "0",
                2,
                "43=Y|122=20261213-09:59:59|",
            ),
            frame(v, 6, 2, Flow::Received, "4", 3, "123=Y|36=4|"),
            frame(v, 7, 2, Flow::Received, "4", 5, "36=9|"),
            frame(v, 8, 2, Flow::Received, "0", 9, ""),
        ];
        let report = Profile::standard(v).analyze(&events, 1000).unwrap();
        assert!(
            !report
                .checks
                .iter()
                .any(|c| c.finding.outcome == Outcome::Fail),
            "{:?}",
            report.checks
        );
        let gaps: Vec<_> = report
            .checks
            .iter()
            .filter(|c| c.finding.rule == "sequence.gap")
            .collect();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].finding.observed, "missing 2..=3");
        for id in [5, 6] {
            assert!(
                report
                    .checks
                    .iter()
                    .any(|c| c.finding.rule == "sequence.resend"
                        && c.events == [EventId(4), EventId(id)])
            );
        }
    }
}

#[test]
fn logout_is_observable_in_both_directions() {
    for v in Version::ALL {
        let events = [
            frame(v, 1, 1, Flow::Sent, "5", 10, ""),
            frame(v, 2, 1, Flow::Received, "5", 12, ""),
        ];
        let report = Profile::standard(v).analyze(&events, 200).unwrap();
        assert!(
            report
                .checks
                .iter()
                .any(|c| c.finding.rule == "session.logout" && c.finding.outcome == Outcome::Pass)
        );
    }
}

#[test]
fn rejected_logon_and_interrupted_logout_are_distinct() {
    for v in Version::ALL {
        let events = [
            frame(v, 1, 1, Flow::Sent, "A", 1, "98=0|108=30|"),
            frame(v, 2, 1, Flow::Received, "5", 1, "58=Denied|"),
        ];
        let report = Profile::standard(v).analyze(&events, 200).unwrap();
        assert!(report.checks.iter().any(
            |c| c.finding.rule == "session.logon" && c.finding.outcome == Outcome::Observation
        ));
        assert!(
            report
                .checks
                .iter()
                .any(|c| c.finding.rule == "session.logout"
                    && c.finding.outcome == Outcome::Inconclusive)
        );
    }
}

#[test]
fn reused_sequence_number_makes_a_reject_ambiguous() {
    for v in Version::ALL {
        let events = [
            frame(v, 1, 1, Flow::Sent, "D", 1, "54=Z|"),
            frame(v, 2, 1, Flow::Sent, "D", 1, "54=Z|"),
            frame(v, 3, 1, Flow::Received, "3", 1, "45=1|371=54|372=D|373=5|"),
        ];
        let report = Profile::standard(v).analyze(&events, 300).unwrap();
        assert!(
            report
                .checks
                .iter()
                .any(|c| c.finding.rule == "session.reject"
                    && c.finding.outcome == Outcome::Inconclusive)
        );
    }
}

#[test]
fn new_recording_versions_are_rejected_and_binary_bytes_round_trip() {
    for v in Version::ALL {
        let mut e = frame(v, 1, 1, Flow::Received, "A", 1, "98=0|108=30|");
        if let EventKind::Message(m) = &mut e.kind {
            m.bytes = vec![0, 255, 1, 254];
        }
        let mut recording = Recording::new(&Profile::standard(v), Policy::default(), 500, vec![e]);
        let mut encoded = vec![];
        recording.write(&mut encoded).unwrap();
        assert_eq!(Recording::read(encoded.as_slice()).unwrap(), recording);
        recording.header.schema = 2;
        encoded.clear();
        recording.write(&mut encoded).unwrap();
        assert!(Recording::read(encoded.as_slice()).is_err());
    }
}
