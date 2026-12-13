//! Response matching has no clock or transport dependencies.
use crate::{Analysis, Outcome};

pub(super) fn answered_corrupt(msg: &Analysis<'_>, token: Option<&[u8]>) -> bool {
    msg.text(35) == Some("0") && token.is_some() && msg.value(112) == token
}

pub(super) enum Expected {
    Logon(u32),
    Logout,
    Request { seq: u32, token: Option<Vec<u8>> },
    Reject(u32),
    Replay(Vec<(u64, u64)>),
    Echo { id: Vec<u8>, skipped: u32 },
}

fn requested(msg: &Analysis<'_>, seq: u32) -> bool {
    msg.text(35) == Some("2")
        && msg.number(7).is_some_and(|a| a > 0 && a <= seq)
        && msg.number(16).is_some_and(|b| b == 0 || b >= seq)
}

impl Expected {
    pub(super) fn observe(&mut self, msg: &Analysis<'_>) -> Option<(Outcome, &'static str)> {
        match self {
            Self::Logon(interval) if msg.text(35) == Some("A") => {
                if msg.number(108) == Some(*interval) {
                    Some((Outcome::Pass, "matching HeartBtInt"))
                } else {
                    Some((Outcome::Fail, "different HeartBtInt"))
                }
            }
            Self::Logon(_) if msg.text(35) == Some("5") => {
                Some((Outcome::Inconclusive, "Logon declined"))
            }
            Self::Logout if msg.text(35) == Some("5") => Some((Outcome::Pass, "Logout received")),
            Self::Request { token, .. } if answered_corrupt(msg, token.as_deref()) => {
                Some((Outcome::Fail, "answered corrupt TestRequest"))
            }
            Self::Request { seq, .. } if requested(msg, *seq) => {
                Some((Outcome::Pass, "requested missing number"))
            }
            Self::Reject(seq) if msg.text(35) == Some("3") && msg.number(45) == Some(*seq) => {
                if msg.number(371).is_some_and(|n| n != 112)
                    || msg.text(372).is_some_and(|s| s != "1")
                    || msg.number(373).is_some_and(|n| n != 1)
                {
                    Some((Outcome::Fail, "incorrect Reject reference"))
                } else if msg.number(371) == Some(112) && msg.number(373) == Some(1) {
                    Some((Outcome::Pass, "missing TestReqID confirmed"))
                } else {
                    Some((Outcome::Inconclusive, "Reject lacks field or reason"))
                }
            }
            Self::Echo { id, skipped } => {
                if requested(msg, *skipped) {
                    Some((Outcome::Fail, "requested skipped number"))
                } else if msg.text(35) == Some("0") && msg.value(112) == Some(id.as_slice()) {
                    Some((Outcome::Pass, "confirmed next sequence"))
                } else {
                    None
                }
            }
            Self::Replay(ranges) => {
                let start = u64::from(msg.number(34)?);
                let end = if msg.text(35) == Some("4") && msg.text(123) == Some("Y") {
                    u64::from(msg.number(36)?)
                } else if msg.text(43) == Some("Y")
                    && msg.value(122).is_some()
                    && !matches!(msg.text(35), Some("A" | "0" | "1" | "2" | "3" | "4" | "5"))
                {
                    start + 1
                } else {
                    return None;
                };
                if end <= start || !ranges.iter().any(|&(a, b)| start < b && end > a) {
                    return None;
                }
                *ranges = crate::session::ranges::remaining(ranges, start, end);
                Some((
                    if ranges.is_empty() {
                        Outcome::Pass
                    } else {
                        Outcome::Observation
                    },
                    "requested range covered",
                ))
            }
            _ => None,
        }
    }
}
