//! Fresh initiator sessions. The host supplies UTC, I/O, and elapsed time.
use super::{Mode, Mutation, Scenario, wire};
use crate::{
    EventKind, Flow, Input, Outcome, Policy, Profile, RecordedMessage, Recording, Version,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanOptions {
    pub local: String,
    pub peer: String,
    pub utc_ms: i64,
    #[serde(default)]
    pub seed: u64,
    #[serde(default)]
    pub isolated: bool,
    #[serde(default = "heartbeat")]
    pub heartbeat_secs: u32,
    #[serde(default = "deadline")]
    pub reply_ms: u64,
}

fn heartbeat() -> u32 {
    30
}
fn deadline() -> u64 {
    Policy::default().reply_ms
}

impl PlanOptions {
    pub fn new(local: &str, peer: &str, utc_ms: i64) -> Self {
        Self {
            local: local.into(),
            peer: peer.into(),
            utc_ms,
            seed: 0,
            isolated: false,
            heartbeat_secs: heartbeat(),
            reply_ms: deadline(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub test_req_id: String,
    version: Version,
    profile: String,
    policy: Policy,
    steps: Vec<Step>,
}

#[derive(Debug, Serialize)]
struct Step {
    send: Vec<RecordedMessage>,
    expect: Scenario,
}

#[derive(Debug, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Send {
        message: RecordedMessage,
    },
    Wait {
        scenario: Scenario,
        deadline_ms: u64,
    },
    Done {
        outcome: Outcome,
    },
}

impl Profile {
    /// Build deterministic wire images. Nothing is sent. Use a separate session per plan.
    pub fn plan(&self, scenario: Scenario, options: &PlanOptions) -> Result<Plan, String> {
        use Scenario::*;
        match scenario.specification().mode {
            Mode::Observe => return Err("Passive scenario".into()),
            Mode::Isolated if !options.isolated => {
                return Err("Requires an isolated test session".into());
            }
            _ => {}
        }
        if options.local == options.peer
            || [&options.local, &options.peer]
                .iter()
                .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_graphic()))
            || options.heartbeat_secs == 0
            || options.reply_ms == 0
        {
            return Err("Use distinct printable CompIDs and positive intervals".into());
        }
        let time = chrono::DateTime::from_timestamp_millis(options.utc_ms)
            .ok_or("Invalid UTC")?
            .format("%Y%m%d-%H:%M:%S%.3f");
        let test_req_id = format!("FXR-{:016X}", options.seed);
        let message = |kind: &str, seq: u32, fields: &str| -> Result<RecordedMessage, String> {
            let body = format!(
                "35={kind}\x0149={}\x0156={}\x0134={seq}\x0152={time}\x01{fields}",
                options.local, options.peer
            );
            let bytes = wire::frame(self.version(), body.as_bytes(), None);
            if self.validate(Input::wire(&bytes)).outcome() != Outcome::Pass {
                return Err(format!(
                    "Cannot generate valid {kind} for this profile and time"
                ));
            }
            Ok(RecordedMessage::wire(Flow::Unconfirmed, bytes))
        };
        let ping = |seq| message("1", seq, &format!("112={test_req_id}\x01"));
        let logon = message(
            "A",
            1,
            &format!("98=0\x01108={}\x01", options.heartbeat_secs),
        )?;
        let mut steps = vec![Step {
            send: vec![logon],
            expect: Logon,
        }];
        let send = match scenario {
            Logon => vec![],
            TestRequest => vec![ping(2)?],
            Logout => vec![message("5", 2, "")?],
            SequenceGap => vec![message("0", 3, "")?],
            Resend => vec![message("2", 2, "7=1\x0116=1\x01")?],
            BadChecksum | BadLength | MissingTestReqId => {
                let edit = match scenario {
                    BadChecksum => Mutation::BadChecksum,
                    BadLength => Mutation::BadLength,
                    _ => Mutation::Remove { tag: 112 },
                };
                let mut bad = ping(2)?;
                bad.bytes = self.mutate(&bad.bytes, &edit)?;
                let mut frames = vec![bad];
                if scenario != MissingTestReqId {
                    frames.push(message("0", 3, "")?);
                }
                frames
            }
            GapFill | Reset => {
                let fields = if scenario == GapFill {
                    format!("43=Y\x01122={time}\x01123=Y\x0136=4\x01")
                } else {
                    "123=N\x0136=4\x01".into()
                };
                vec![message("4", 2, &fields)?, ping(4)?]
            }
            _ => return Err("No active plan".into()),
        };
        if !send.is_empty() {
            steps.push(Step {
                send,
                expect: scenario,
            });
        }
        let policy = Policy {
            reply_ms: options.reply_ms,
            local_id: Some(options.local.clone()),
            peer_id: Some(options.peer.clone()),
            ..Policy::default()
        };
        Ok(Plan {
            test_req_id,
            version: self.version(),
            profile: self.digest().into(),
            policy,
            steps,
        })
    }
}

impl Plan {
    pub fn recording(&self) -> Recording {
        Recording {
            header: crate::RecordingHeader {
                run: None,
                schema: 1,
                version: self.version,
                profile: self.profile.clone(),
                policy: self.policy.clone(),
                end_ms: 0,
            },
            events: vec![],
        }
    }

    /// Feed back completed sends and received frames in capture order. Never retry
    /// an uncertain write. A new plan requires a fresh connection.
    pub fn next(&self, profile: &Profile, log: &Recording) -> Result<Action, String> {
        if log.header.policy != self.policy
            || log.header.profile != self.profile
            || log.header.run.is_some()
        {
            return Err("Use the original plan recording".into());
        }
        let coverage = log.coverage(profile)?;
        let done = |outcome| Ok(Action::Done { outcome });
        let mut sent = Vec::new();
        for (i, e) in log.events.iter().enumerate() {
            let first = &log.events[0];
            if e.session != first.session || e.connection != first.connection {
                return Err("Use a single test connection".into());
            }
            match &e.kind {
                EventKind::Open if i == 0 => {}
                EventKind::Tick => {}
                EventKind::Message(m) if m.flow == Flow::Sent => sent.push((i, e, m)),
                EventKind::Message(m) if m.flow == Flow::Received && !sent.is_empty() => {}
                EventKind::Close | EventKind::Gap => return done(Outcome::Inconclusive),
                _ => return done(Outcome::TestError),
            }
        }
        if matches!(
            coverage.outcome(Scenario::PeerMessage),
            Outcome::Fail | Outcome::Inconclusive
        ) {
            return done(coverage.outcome(Scenario::PeerMessage));
        }
        let mut index = 0;
        for step in &self.steps {
            for planned in &step.send {
                let Some((_, _, actual)) = sent.get(index) else {
                    if coverage.outcome(step.expect) == Outcome::Fail {
                        return done(Outcome::Fail);
                    }
                    return Ok(Action::Send {
                        message: planned.clone(),
                    });
                };
                let mut expected = planned.clone();
                expected.flow = Flow::Sent;
                if *actual != &expected {
                    return Err("Send differs from plan".into());
                }
                index += 1;
            }
            let (_, request, _) = sent[index - 1];
            let deadline_ms = request.elapsed_ms.saturating_add(self.policy.reply_ms);
            let verdict = coverage.outcome(step.expect);
            if verdict == Outcome::Pass {
                let reply_index = coverage.cases[&step.expect]
                    .evidence
                    .iter()
                    .find(|item| item.events.contains(&request.id))
                    .and_then(|item| item.events.last())
                    .and_then(|id| log.events.iter().position(|e| e.id == *id))
                    .ok_or("No reply for this step")?;
                if step.expect == Scenario::Logon
                    && let EventKind::Message(m) = &log.events[reply_index].kind
                {
                    let logon = profile.validate(m.input());
                    if logon.number(34) != Some(1) || logon.text(141) == Some("Y") {
                        return done(Outcome::Inconclusive);
                    }
                }
                if sent
                    .get(index)
                    .is_some_and(|(position, _, _)| *position < reply_index)
                {
                    return Err("Send preceded the required response".into());
                }
                continue;
            }
            if sent.len() > index {
                return Err("Unexpected send".into());
            }
            if verdict == Outcome::Fail {
                return done(verdict);
            }
            if log.header.end_ms >= deadline_ms
                || coverage.cases[&step.expect]
                    .evidence
                    .iter()
                    .any(|e| e.events.len() > step.send.len() && e.outcome == Outcome::Inconclusive)
            {
                return done(Outcome::Inconclusive);
            }
            return Ok(Action::Wait {
                scenario: step.expect,
                deadline_ms,
            });
        }
        if sent.len() != index {
            return Err("Extra sends after completion".into());
        }
        done(Outcome::Pass)
    }
}
