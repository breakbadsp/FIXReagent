use super::response::{Expected, answered_corrupt};
use super::{Coverage, Scenario, orders::Orders};
use crate::{Analysis, Event, EventId, EventKind, Flow, Outcome, Profile, Recording};
use Scenario::*;
use std::collections::{HashMap, HashSet};

impl Recording {
    /// Score peer behavior only. Use replay() for diagnostics in both directions.
    pub fn coverage(&self, profile: &Profile) -> Result<Coverage, String> {
        let report = self.replay(profile)?;
        let mut out = Coverage::new(self);
        let mut directions = HashMap::new();
        let mut attempts = HashMap::new();
        let mut requests = HashSet::new();
        // The analyzer pairs handshakes in either direction. Apply the peer
        // response deadline only to requests initiated by this client.
        let handshakes: HashSet<_> = report
            .checks
            .iter()
            .filter(|c| matches!(c.finding.rule.as_str(), "session.logon" | "session.logout"))
            .filter_map(|c| c.events.first().copied())
            .collect();
        let mut sessions = HashMap::new();
        let wrong_id: HashSet<_> = report
            .checks
            .iter()
            .filter(|c| c.finding.rule == "session.identity")
            .flat_map(|c| c.events.iter().copied())
            .collect();

        for event in &self.events {
            let key = (&event.session, event.connection);
            let session = sessions.entry(key).or_insert_with(Monitor::default);
            let (flow, frame) = match &event.kind {
                EventKind::Attempt(frame) => {
                    attempts.insert(event.id, frame);
                    continue;
                }
                EventKind::WriteResult { attempt, flow } => (
                    *flow,
                    attempts.remove(attempt).ok_or("Missing send attempt")?,
                ),
                EventKind::Message(frame) => (frame.flow, frame),
                EventKind::Tick => {
                    session.expire(event.elapsed_ms, false, &mut out);
                    continue;
                }
                EventKind::Gap | EventKind::Close | EventKind::Open => {
                    if !matches!(event.kind, EventKind::Gap) {
                        session.expire(event.elapsed_ms, false, &mut out);
                    }
                    session.interrupt(&mut out);
                    sessions.remove(&key);
                    continue;
                }
            };
            directions.insert(event.id, flow);
            session.expire(event.elapsed_ms, false, &mut out);
            let msg = profile.validate(frame.input());
            if wrong_id.contains(&event.id) {
                if flow == Flow::Received {
                    out.add(PeerMessage, Outcome::Fail, &[event.id], "unexpected CompID");
                }
                continue;
            }
            match flow {
                Flow::Received => session.receive(event, &msg, &mut out),
                Flow::Sent => {
                    if msg.text(35) == Some("1") && msg.outcome() == Outcome::Pass {
                        requests.insert(event.id);
                    }
                    session.send(
                        event,
                        &msg,
                        frame.time_before_write,
                        handshakes.contains(&event.id),
                        &mut out,
                    )
                }
                Flow::Unknown | Flow::Partial | Flow::Unconfirmed => {
                    session.interrupt(&mut out);
                    sessions.remove(&key);
                }
                Flow::Failed => {}
            }
        }
        for session in sessions.values_mut() {
            session.expire(self.header.end_ms, true, &mut out);
            session.interrupt(&mut out);
        }

        for check in report.checks {
            let first = check.events.first().and_then(|id| directions.get(id));
            let last = check.events.last().and_then(|id| directions.get(id));
            let case = match check.finding.rule.as_str() {
                "session.test_request"
                    if first == Some(&Flow::Sent)
                        && check.events.first().is_some_and(|id| requests.contains(id)) =>
                {
                    TestRequest
                }
                "session.reject" if last == Some(&Flow::Received) => Reject,
                _ => continue,
            };
            out.add(
                case,
                check.finding.outcome,
                &check.events,
                check.finding.observed,
            );
        }
        // Hash table order must not affect serialized replay results.
        for result in out.cases.values_mut() {
            result
                .evidence
                .sort_by_key(|e| e.events.first().map(|id| id.0));
        }
        Ok(out)
    }
}

#[derive(Default)]
struct Monitor {
    seen: bool,
    orders: Orders,
    next: Option<u32>,
    damaged: Option<Damage>,
    reset: Option<(Scenario, EventId, u32)>,
    pending: Vec<Pending>,
}

struct Damage {
    case: Scenario,
    event: EventId,
    seq: u32,
    token: Option<Vec<u8>>,
}

struct Pending {
    case: Scenario,
    events: Vec<EventId>,
    deadline: u64,
    uncertain: bool,
    expected: Expected,
}

impl Monitor {
    fn expire(&mut self, now: u64, end: bool, out: &mut Coverage) {
        self.pending.retain(|p| {
            if now < p.deadline || (!end && now == p.deadline) {
                return true;
            }
            let verdict = if p.uncertain {
                Outcome::Inconclusive
            } else {
                Outcome::Fail
            };
            out.add(
                p.case,
                verdict,
                &p.events,
                "no confirmed response by policy deadline",
            );
            false
        });
    }

    fn interrupt(&mut self, out: &mut Coverage) {
        for p in self.pending.drain(..) {
            out.add(
                p.case,
                Outcome::Inconclusive,
                &p.events,
                "observation incomplete",
            );
        }
        if let Some(bad) = self.damaged.take() {
            out.add(
                bad.case,
                Outcome::Inconclusive,
                &[bad.event],
                "missing follow-up",
            );
        }
        if let Some((case, id, _)) = self.reset.take() {
            out.add(case, Outcome::Inconclusive, &[id], "missing follow-up");
        }
    }

    fn send(
        &mut self,
        event: &Event,
        msg: &Analysis<'_>,
        uncertain: bool,
        handshake: bool,
        out: &mut Coverage,
    ) {
        self.seen = true;
        let Some(seq) = msg.number(34) else {
            self.next = None;
            return;
        };
        let mut wait = |case, previous: Option<EventId>, expected| {
            self.pending.push(Pending {
                case,
                events: previous.into_iter().chain([event.id]).collect(),
                deadline: event.elapsed_ms.saturating_add(out.reply_ms),
                uncertain,
                expected,
            });
        };
        let baseline = self.next.take();
        let damaged = self.damaged.take();
        let reset = self.reset.take();
        if msg.outcome() != Outcome::Pass {
            if let [issue] = msg.findings.as_slice()
                && issue.outcome == Outcome::Fail
            {
                match issue.rule.as_str() {
                    "frame.checksum" | "frame.length" if baseline == Some(seq) => {
                        let case = if issue.tag == Some(10) {
                            BadChecksum
                        } else {
                            BadLength
                        };
                        let token = if msg.text(35) == Some("1") {
                            msg.value(112).map(<[u8]>::to_vec)
                        } else {
                            None
                        };
                        self.damaged = Some(Damage {
                            case,
                            event: event.id,
                            seq,
                            token,
                        });
                    }
                    "field.required" if msg.text(35) == Some("1") && issue.tag == Some(112) => {
                        wait(MissingTestReqId, None, Expected::Reject(seq));
                    }
                    _ => {}
                }
            }
            return;
        }
        if handshake {
            if let Some(interval) = msg.number(108)
                && msg.text(35) == Some("A")
            {
                wait(Logon, None, Expected::Logon(interval));
            } else if msg.text(35) == Some("5") {
                wait(Logout, None, Expected::Logout);
            }
        }
        self.next = seq.checked_add(1);
        if let Some(bad) = damaged
            && bad.seq.checked_add(1) == Some(seq)
        {
            wait(
                bad.case,
                Some(bad.event),
                Expected::Request {
                    seq: bad.seq,
                    token: bad.token,
                },
            );
        }
        if msg.text(35) == Some("4") {
            self.next = msg.number(36);
            if let (Some(old), Some(new)) = (baseline, self.next)
                && old == seq
                && new > old
            {
                let case = if msg.text(123) == Some("Y") {
                    GapFill
                } else {
                    Reset
                };
                self.reset = Some((case, event.id, old));
            }
            return;
        }
        if let Some(first) = baseline
            && first < seq
            && msg.text(43) != Some("Y")
        {
            wait(
                SequenceGap,
                None,
                Expected::Request {
                    seq: first,
                    token: None,
                },
            );
        }
        if let Some((case, id, skipped)) = reset
            && baseline == Some(seq)
            && msg.text(35) == Some("1")
            && let Some(token) = msg.value(112)
        {
            wait(
                case,
                Some(id),
                Expected::Echo {
                    id: token.into(),
                    skipped,
                },
            );
        }
        if msg.text(35) == Some("2")
            && let (Some(a), Some(b)) = (msg.number(7), msg.number(16))
            && a > 0
            && a <= b
        {
            wait(
                Resend,
                None,
                Expected::Replay(vec![(a.into(), u64::from(b) + 1)]),
            );
        }
    }

    fn receive(&mut self, event: &Event, msg: &Analysis<'_>, out: &mut Coverage) {
        let outcome = msg.outcome();
        let reason = msg
            .findings
            .first()
            .map_or("valid frame", |f| f.rule.as_str());
        out.add(PeerMessage, outcome, &[event.id], reason);
        if !self.seen && msg.text(35) == Some("A") {
            out.add(PeerLogon, outcome, &[event.id], reason);
        }
        self.seen = true;
        if msg.text(35) == Some("0") {
            out.add(Heartbeat, outcome, &[event.id], reason);
        }
        if let Some(bad) = &self.damaged
            && outcome == Outcome::Pass
            && answered_corrupt(msg, bad.token.as_deref())
        {
            out.add(
                bad.case,
                Outcome::Fail,
                &[bad.event, event.id],
                "answered corrupt TestRequest",
            );
            self.damaged = None;
        }
        self.orders.observe(event.id, msg, out);
        self.pending.retain_mut(|p| {
            if outcome != Outcome::Pass {
                p.uncertain = true;
                return true;
            }
            let Some((verdict, reason)) = p.expected.observe(msg) else {
                return true;
            };
            p.events.push(event.id);
            if verdict == Outcome::Observation {
                return true;
            }
            out.add(p.case, verdict, &p.events, reason);
            false
        });
    }
}
