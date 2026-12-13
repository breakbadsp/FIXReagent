use super::check;
use crate::{Analysis, Check, Event, EventId, Flow, Outcome, Policy};
#[derive(Default)]
pub(super) struct Connection {
    local: Option<Vec<u8>>,
    peer: Option<Vec<u8>>,
    logon: Option<(Flow, EventId, u32)>,
    logout: Option<(Flow, EventId)>,
}

impl Connection {
    pub(super) fn finish(self, out: &mut Vec<Check>) {
        for (rule, start) in [
            ("session.logon", self.logon.map(|(_, id, _)| id)),
            ("session.logout", self.logout.map(|(_, id)| id)),
        ] {
            if let Some(id) = start {
                out.push(check(
                    rule,
                    Outcome::Inconclusive,
                    &[id],
                    "response",
                    "observation ended before response",
                ));
            }
        }
    }

    pub(super) fn observe(
        &mut self,
        event: &Event,
        flow: Flow,
        message: &Analysis<'_>,
        policy: &Policy,
        out: &mut Vec<Check>,
    ) -> bool {
        let mut identified = true;
        let (local, peer) = if flow == Flow::Sent {
            (49, 56)
        } else {
            (56, 49)
        };
        let logon = message.text(35) == Some("A");
        for (tag, baseline, configured) in [
            (local, &mut self.local, &policy.local_id),
            (peer, &mut self.peer, &policy.peer_id),
        ] {
            let Some(id) = message.value(tag) else {
                continue;
            };
            let expected = configured
                .as_ref()
                .map(|s| s.as_bytes())
                .or(baseline.as_deref());
            if expected.is_some_and(|expected| id != expected) {
                let mut issue = check(
                    "session.identity",
                    Outcome::Fail,
                    &[event.id],
                    "configured or logged-on CompID",
                    "changed CompID",
                );
                identified = false;
                issue.finding.tag = Some(tag);
                out.push(issue);
            }
        }
        if !identified {
            return false;
        }
        if message.outcome() != Outcome::Pass {
            return true;
        }
        if logon {
            self.local = message.value(local).map(<[u8]>::to_vec);
            self.peer = message.value(peer).map(<[u8]>::to_vec);
        }
        if logon && let Some(interval) = message.number(108) {
            if let Some((direction, previous, expected)) = self.logon
                && direction != flow
            {
                let outcome = if expected == interval {
                    Outcome::Pass
                } else {
                    Outcome::Fail
                };
                out.push(check(
                    "session.logon",
                    outcome,
                    &[previous, event.id],
                    &expected.to_string(),
                    &interval.to_string(),
                ));
                self.logon = None;
            } else {
                self.logon = Some((flow, event.id, interval))
            }
        }
        if message.text(35) == Some("5") {
            if let Some((direction, previous, _)) = self.logon
                && direction != flow
            {
                out.push(check(
                    "session.logon",
                    Outcome::Observation,
                    &[previous, event.id],
                    "Logon response",
                    "Logout instead of Logon",
                ));
                self.logon = None;
            }
            if let Some((direction, previous)) = self.logout
                && direction != flow
            {
                out.push(check(
                    "session.logout",
                    Outcome::Pass,
                    &[previous, event.id],
                    "Logout response",
                    "received",
                ));
                self.logout = None;
            } else {
                self.logout = Some((flow, event.id))
            }
        }
        true
    }
}
