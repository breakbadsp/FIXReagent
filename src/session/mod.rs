//! Batch and incremental callers use the same ordered event processing.
mod connection;
pub(crate) mod ranges;
mod recovery;
mod replies;

use crate::{
    Analysis, Check, ConnectionId, Event, EventId, EventKind, Finding, Flow, Outcome, Policy,
    Profile, RecordedMessage, Report, Source, value,
};
use connection::Connection;
use recovery::History;
use replies::Pending;
use std::collections::{BTreeMap, HashMap, HashSet};

pub struct Analyzer<'a> {
    profile: &'a Profile,
    policy: Policy,
    checks: Vec<Check>,
    elapsed: u64,
    ids: HashSet<EventId>,
    attempts: HashMap<EventId, Event>,
    connections: BTreeMap<(String, ConnectionId), Connection>,
    history: HashMap<(String, Flow), History>,
    pending: Vec<Pending>,
}

impl Profile {
    pub fn analyzer(&self) -> Analyzer<'_> {
        self.with_policy(Policy::default())
    }
    pub fn with_policy(&self, policy: Policy) -> Analyzer<'_> {
        Analyzer {
            profile: self,
            policy,
            checks: vec![],
            elapsed: 0,
            ids: HashSet::new(),
            attempts: HashMap::new(),
            connections: BTreeMap::new(),
            history: HashMap::new(),
            pending: vec![],
        }
    }
    pub fn analyze<'a>(
        &self,
        events: impl IntoIterator<Item = &'a Event>,
        end_ms: u64,
    ) -> Result<Report, String> {
        let mut analyzer = self.analyzer();
        for event in events {
            analyzer.push(event)?
        }
        analyzer.finish(end_ms)
    }
}

impl Analyzer<'_> {
    pub fn checks(&self) -> &[Check] {
        &self.checks
    }

    pub fn push(&mut self, event: &Event) -> Result<(), String> {
        if event.session.is_empty()
            || event.elapsed_ms < self.elapsed
            || self.ids.contains(&event.id)
        {
            return Err(format!(
                "Invalid session, timestamp or duplicate event {}",
                event.id.0
            ));
        }
        if let EventKind::WriteResult { attempt, flow } = event.kind {
            let start = self.attempts.get(&attempt).ok_or("Unknown send attempt")?;
            if !same_connection(start, event) || matches!(flow, Flow::Received | Flow::Unknown) {
                return Err("Inconsistent send result".into());
            }
        }
        self.ids.insert(event.id);
        self.elapsed = event.elapsed_ms;
        // Gap notifications describe the preceding interval, including any deadline in it.
        if matches!(event.kind, EventKind::Gap) {
            self.interrupt(event)
        }
        self.expire(self.elapsed, Some(event));
        match &event.kind {
            EventKind::Tick => {}
            EventKind::Open | EventKind::Close | EventKind::Gap => {
                if !matches!(event.kind, EventKind::Gap) {
                    self.interrupt(event);
                }
                if let Some(connection) = self
                    .connections
                    .remove(&(event.session.clone(), event.connection))
                {
                    connection.finish(&mut self.checks)
                }
                if matches!(event.kind, EventKind::Gap) {
                    self.history
                        .retain(|(session, _), _| *session != event.session)
                }
            }
            EventKind::Message(message) => self.message(event, message),
            EventKind::Attempt(_) => {
                let mut attempt = event.clone();
                if let EventKind::Attempt(message) = &mut attempt.kind {
                    message.flow = Flow::Unconfirmed;
                }
                self.attempts.insert(event.id, attempt);
            }
            EventKind::WriteResult { attempt, flow } => {
                if let Some(Event {
                    kind: EventKind::Attempt(mut message),
                    ..
                }) = self.attempts.remove(attempt)
                {
                    message.flow = *flow;
                    self.message(event, &message);
                }
            }
        }
        Ok(())
    }

    fn message(&mut self, event: &Event, message: &RecordedMessage) {
        let result = self.profile.validate(message.input());
        self.checks
            .extend(result.findings.iter().cloned().map(|finding| Check {
                events: vec![event.id],
                finding,
            }));
        if let (Some(tolerance), Some(captured), Some(time)) = (
            self.policy.max_clock_skew_ms,
            message.utc_ms,
            result.text(52).and_then(value::timestamp),
        ) {
            let deviation = captured.abs_diff(time.and_utc().timestamp_millis());
            if deviation > tolerance {
                self.checks.push(check(
                    "time.deviation",
                    Outcome::Fail,
                    &[event.id],
                    &format!("within {tolerance} ms"),
                    &format!("{deviation} ms"),
                ));
            }
        }
        if !matches!(message.flow, Flow::Received | Flow::Sent) {
            self.test_request(event, message, &result);
            return;
        }
        let connection = self
            .connections
            .entry((event.session.clone(), event.connection))
            .or_default();
        if !connection.observe(event, message.flow, &result, &self.policy, &mut self.checks) {
            return;
        }
        self.test_request(event, message, &result);
        self.sequence(event, message.flow, &result);
    }

    pub fn finish(mut self, end_ms: u64) -> Result<Report, String> {
        if end_ms < self.elapsed {
            return Err("Observation ends before last event".into());
        }
        let mut attempts: Vec<_> = std::mem::take(&mut self.attempts).into_values().collect();
        attempts.sort_by_key(|e| e.id.0);
        for attempt in attempts {
            if let EventKind::Attempt(message) = &attempt.kind {
                self.message(&attempt, message);
            }
            self.checks.push(check(
                "session.write",
                Outcome::Inconclusive,
                &[attempt.id],
                "completed send",
                "missing write result",
            ));
        }
        self.expire(end_ms, None);
        for pending in self.pending {
            self.checks.push(pending.result(
                Outcome::Inconclusive,
                None,
                "observation ended early",
            ));
        }
        for connection in self.connections.into_values() {
            connection.finish(&mut self.checks)
        }
        Ok(Report {
            checker: env!("CARGO_PKG_VERSION").into(),
            version: self.profile.version,
            profile: self.profile.digest.clone(),
            policy: self.policy,
            end_ms,
            checks: self.checks,
        })
    }
}

impl Analysis<'_> {
    pub(crate) fn number(&self, tag: u32) -> Option<u32> {
        crate::decode::unsigned(self.value(tag)?)
    }
}

fn same_connection(a: &Event, b: &Event) -> bool {
    a.session == b.session && a.connection == b.connection
}
fn opposite(flow: Flow) -> Flow {
    if flow == Flow::Received {
        Flow::Sent
    } else {
        Flow::Received
    }
}

fn check(
    rule: &str,
    outcome: Outcome,
    events: &[EventId],
    expected: &str,
    observed: &str,
) -> Check {
    let source = match rule {
        "session.test_request" | "time.deviation" => Source::Policy,
        "session.write" => Source::Capture,
        _ => Source::Fix,
    };
    Check {
        events: events.to_vec(),
        finding: Finding {
            rule: rule.into(),
            source,
            outcome,
            tag: None,
            path: vec![],
            span: None,
            expected: expected.into(),
            observed: observed.into(),
        },
    }
}
