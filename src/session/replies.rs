use super::{Analyzer, check, opposite};
use crate::{Analysis, Check, ConnectionId, Event, EventId, EventKind, Flow, Outcome};

pub(super) struct Pending {
    session: String,
    connection: ConnectionId,
    flow: Flow,
    request: EventId,
    id: Vec<u8>,
    deadline: u64,
    incomplete: bool,
    ambiguous: bool,
}
impl Pending {
    pub(super) fn result(&self, outcome: Outcome, reply: Option<EventId>, reason: &str) -> Check {
        let mut events = vec![self.request];
        events.extend(reply);
        check(
            "session.test_request",
            outcome,
            &events,
            "matching Heartbeat by deadline",
            reason,
        )
    }
    fn on(&self, event: &Event) -> bool {
        self.session == event.session && self.connection == event.connection
    }
}

impl Analyzer<'_> {
    pub(super) fn interrupt(&mut self, event: &Event) {
        self.pending.retain_mut(|pending| {
            if !pending.on(event) {
                return true;
            }
            if matches!(event.kind, EventKind::Gap) {
                pending.incomplete = true;
                return true;
            }
            self.checks.push(pending.result(
                Outcome::Inconclusive,
                Some(event.id),
                "connection ended",
            ));
            false
        })
    }
    pub(super) fn expire(&mut self, time: u64, event: Option<&Event>) {
        // All events at the exact deadline must run before the timeout.
        self.pending.retain(|pending| {
            if time < pending.deadline
                || event.is_some_and(|e| !pending.on(e) || time == pending.deadline)
            {
                return true;
            }
            let outcome = if pending.incomplete || pending.ambiguous {
                Outcome::Inconclusive
            } else {
                Outcome::Fail
            };
            self.checks
                .push(pending.result(outcome, None, "no confirmed reply by deadline"));
            false
        });
    }
    pub(super) fn test_request(
        &mut self,
        event: &Event,
        recorded: &crate::RecordedMessage,
        message: &Analysis<'_>,
    ) {
        let flow = recorded.flow;
        let kind = message.text(35);
        let id = message.value(112);
        if flow == Flow::Unknown
            || message.uncertain.is_some()
            || message.input.capture != crate::Capture::Complete
            || message.input.delimiter.is_some()
            || message.input.masked_tags.contains(&112)
        {
            for pending in &mut self.pending {
                if pending.on(event) {
                    pending.incomplete = true
                }
            }
        }
        if kind == Some("1") {
            if !matches!(flow, Flow::Sent | Flow::Received)
                || message.outcome() != Outcome::Pass
                || id.is_none()
            {
                let outcome = if flow == Flow::Failed {
                    Outcome::TestError
                } else {
                    Outcome::Inconclusive
                };
                self.checks.push(check(
                    "session.test_request",
                    outcome,
                    &[event.id],
                    "valid confirmed request",
                    "request not established",
                ));
                return;
            }
            let id = id.unwrap_or_default();
            let mut ambiguous = false;
            for pending in &mut self.pending {
                if pending.on(event) && pending.flow == flow && pending.id == id {
                    pending.ambiguous = true;
                    ambiguous = true;
                }
            }
            self.pending.push(Pending {
                session: event.session.clone(),
                connection: event.connection,
                flow,
                request: event.id,
                id: id.to_vec(),
                deadline: event.elapsed_ms.saturating_add(self.policy.reply_ms),
                incomplete: recorded.time_before_write,
                ambiguous,
            });
        }
        if kind == Some("0")
            && matches!(flow, Flow::Sent | Flow::Received)
            && message.outcome() == Outcome::Pass
        {
            self.pending.retain(|pending| {
                if !pending.on(event)
                    || pending.flow != opposite(flow)
                    || Some(pending.id.as_slice()) != id
                    || pending.ambiguous
                {
                    return true;
                }
                self.checks.push(pending.result(
                    Outcome::Pass,
                    Some(event.id),
                    "matching Heartbeat",
                ));
                false
            });
        }
    }
}
