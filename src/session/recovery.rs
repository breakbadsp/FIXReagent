//! Track observed sequence ranges. Only the receiver knows its internal delivery state.
use super::ranges::remaining;
use super::{Analyzer, check, opposite};
use crate::{Analysis, Check, Event, EventId, Flow, Outcome};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct History {
    next: Option<u64>,
    gaps: Vec<(u64, u64)>,
    originals: HashMap<u32, Option<Original>>,
    requests: Vec<(EventId, u64, u64)>,
}
struct Original {
    id: EventId,
    kind: String,
    failures: Vec<(Option<u32>, String)>,
}
impl Analyzer<'_> {
    pub(super) fn sequence(&mut self, event: &Event, flow: Flow, message: &Analysis<'_>) {
        let other = (event.session.clone(), opposite(flow));
        match message.text(35) {
            Some("3") => {
                let original = message
                    .number(45)
                    .and_then(|seq| self.history.get(&other)?.originals.get(&seq)?.as_ref());
                self.checks.push(reject(event.id, message, original));
            }
            Some("2") => {
                if let (Some(begin), Some(end)) = (message.number(7), message.number(16)) {
                    if begin == 0 || (end != 0 && end < begin) {
                        self.checks.push(check(
                            "sequence.resend",
                            Outcome::Fail,
                            &[event.id],
                            "ordered resend range",
                            "invalid range",
                        ));
                    } else {
                        let history = self.history.entry(other).or_default();
                        let limit = if end == 0 {
                            history.next.unwrap_or(u64::MAX)
                        } else {
                            u64::from(end) + 1
                        };
                        history.requests.push((event.id, begin.into(), limit));
                    }
                }
            }
            _ => {}
        }
        let history = self
            .history
            .entry((event.session.clone(), flow))
            .or_default();
        let Some(number) = message.number(34).filter(|n| *n > 0) else {
            return;
        };
        if message.text(35) == Some("A")
            && message.text(141) == Some("Y")
            && number == 1
            && message.outcome() == Outcome::Pass
        {
            *history = History::default()
        }
        let original = Original {
            id: event.id,
            kind: message.text(35).unwrap_or_default().into(),
            failures: message
                .findings
                .iter()
                .filter(|f| f.outcome == Outcome::Fail)
                .map(|f| (f.tag, f.rule.clone()))
                .collect(),
        };
        history
            .originals
            .entry(number)
            .and_modify(|old| *old = None)
            .or_insert(Some(original));
        history.observe(number.into(), event.id, message, &mut self.checks);
    }
}

impl History {
    fn observe(&mut self, number: u64, id: EventId, message: &Analysis<'_>, out: &mut Vec<Check>) {
        if message.outcome() != Outcome::Pass {
            return;
        }
        let expected = self.next.unwrap_or(number);
        let reset = message.text(35) == Some("4");
        let fill = reset && message.text(123) == Some("Y");
        let end = if reset {
            let next = message.number(36).map(u64::from).unwrap_or_default();
            let minimum = if fill {
                number
            } else {
                self.gaps.first().map_or(expected, |gap| gap.0)
            };
            if next <= minimum {
                out.push(check(
                    "sequence.reset",
                    Outcome::Fail,
                    &[id],
                    "valid advancing NewSeqNo",
                    "invalid reset",
                ));
                return;
            }
            next
        } else {
            number + 1
        };

        if number > expected && (!reset || fill) {
            self.gaps.push((expected, number));
            out.push(check(
                "sequence.gap",
                Outcome::Observation,
                &[id],
                &expected.to_string(),
                &format!("missing {}..={}", expected, number - 1),
            ));
        }
        if number < expected && !reset {
            let reason = if message.text(43) == Some("Y") {
                "possible duplicate"
            } else {
                "decrease without PossDupFlag"
            };
            out.push(check(
                "sequence.repeat",
                Outcome::Observation,
                &[id],
                &expected.to_string(),
                reason,
            ));
        }
        let start = if reset && !fill { 0 } else { number };
        if reset && !fill {
            self.originals.clear()
        }
        self.next = Some(expected.max(end));
        self.gaps = remaining(&self.gaps, start, end);
        if number < expected || reset {
            let state = match self.gaps.first() {
                Some((a, b)) => format!("missing {a}..={}", b - 1),
                None => "no gaps".into(),
            };
            out.push(check(
                "sequence.recovery",
                Outcome::Observation,
                &[id],
                "continuous sequence",
                &state,
            ));
        }
        let mut outstanding = vec![];
        for (request, a, b) in self.requests.drain(..) {
            if start < b && end > a {
                out.push(check(
                    "sequence.resend",
                    Outcome::Observation,
                    &[request, id],
                    "requested range",
                    "observed response",
                ));
            }
            for (from, to) in remaining(&[(a, b)], start, end) {
                outstanding.push((request, from, to))
            }
        }
        self.requests = outstanding;
    }
}

fn reject(id: EventId, reject: &Analysis<'_>, original: Option<&Original>) -> Check {
    let Some(original) = original else {
        return check(
            "session.reject",
            Outcome::Inconclusive,
            &[id],
            "one original message",
            "missing or ambiguous original",
        );
    };
    let events = [original.id, id];
    if reject.text(372).is_some_and(|kind| kind != original.kind) {
        return check(
            "session.reject",
            Outcome::Fail,
            &events,
            "matching RefMsgType",
            "message type differs",
        );
    }
    let rule = match reject.number(373) {
        Some(1) => "field.required",
        Some(2) => "field.disallowed",
        Some(3) => "field.unknown",
        Some(4) => "field.empty",
        Some(5) => "field.enum",
        Some(6) => "field.type",
        Some(11) => "message.type",
        Some(13) => "field.duplicate",
        Some(15) => "group.order",
        Some(16) => "group.count",
        _ => {
            return check(
                "session.reject",
                Outcome::Unsupported,
                &events,
                "supported reason",
                "unmapped Reject reason",
            );
        }
    };
    let tag = reject.number(371);
    let matched = original
        .failures
        .iter()
        .any(|(field, reason)| reason == rule && (tag.is_none() || tag == *field));
    if matched {
        check(
            "session.reject",
            Outcome::Pass,
            &events,
            "independent finding",
            rule,
        )
    } else {
        check(
            "session.reject",
            Outcome::Inconclusive,
            &events,
            rule,
            "reason not reproduced",
        )
    }
}
