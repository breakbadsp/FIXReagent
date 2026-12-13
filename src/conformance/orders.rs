use super::{Coverage, Scenario};
use crate::{Analysis, EventId, Outcome};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Orders(HashMap<Vec<u8>, State>);

struct State {
    event: EventId,
    cum: u128,
    filled: bool,
}

// Use fixed-point arithmetic. Values outside these bounds have no verdict.
fn quantity(value: &str) -> Option<u128> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if value.is_empty()
        || value == "."
        || fraction.len() > 18
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse::<u64>().ok()?
    };
    let fraction = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<u128>().ok()? * 10u128.pow(18 - fraction.len() as u32)
    };
    Some(u128::from(whole) * 10u128.pow(18) + fraction)
}

impl Orders {
    pub(super) fn observe(&mut self, event: EventId, msg: &Analysis<'_>, out: &mut Coverage) {
        use Scenario::{OrderProgress, OrderQuantities};
        if msg.text(35) != Some("8") || msg.text(43) == Some("Y") {
            return;
        }
        let Some(id) = msg.value(37) else {
            self.0.clear();
            return;
        };
        let old = self.0.remove(id);
        if !matches!(msg.text(39), Some("0" | "1" | "2"))
            || !matches!(msg.text(150), Some("0" | "1" | "2" | "F"))
            || !matches!(msg.text(20), None | Some("0"))
        {
            return;
        }
        let numbers = [38, 14, 151].map(|tag| msg.text(tag).and_then(quantity));
        let [Some(total), Some(cum), Some(leaves)] = numbers else {
            out.add(
                OrderQuantities,
                Outcome::Inconclusive,
                &[event],
                "incomplete or unsupported quantities",
            );
            return;
        };
        if msg.outcome() != Outcome::Pass {
            out.add(
                OrderQuantities,
                Outcome::Inconclusive,
                &[event],
                "unverified report",
            );
            return;
        }
        let filled = msg.text(39) == Some("2");
        let consistent = total > 0
            && total == cum + leaves
            && match msg.text(39) {
                Some("0") => cum == 0,
                Some("1") => cum > 0 && leaves > 0,
                _ => leaves == 0,
            };
        out.add(
            OrderQuantities,
            if consistent {
                Outcome::Pass
            } else {
                Outcome::Fail
            },
            &[event],
            format!(
                "38={} 14={} 151={} 39={}",
                msg.text(38).unwrap_or_default(),
                msg.text(14).unwrap_or_default(),
                msg.text(151).unwrap_or_default(),
                msg.text(39).unwrap_or_default()
            ),
        );
        if id == b"NONE" {
            return;
        }
        if let Some(previous) = old {
            let (outcome, reason) = if previous.filled && !filled {
                (Outcome::Fail, "filled order reopened")
            } else if cum < previous.cum {
                (Outcome::Fail, "CumQty decreased")
            } else {
                (Outcome::Pass, "consistent progression")
            };
            out.add(OrderProgress, outcome, &[previous.event, event], reason);
        }
        self.0.insert(id.to_vec(), State { event, cum, filled });
    }
}
