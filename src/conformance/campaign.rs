use super::Scenario;
use crate::{Outcome, Profile, Recording};
use std::collections::HashSet;

/// Select indices into a table of allowed combinations. Columns are factors
/// such as role, session version, scenario, or heartbeat interval.
/// The same ordered table, strength and seed produce the same index list.
pub fn covering_rows(rows: &[Vec<u32>], strength: u32, seed: u64) -> Result<Vec<usize>, String> {
    let width = rows.first().map_or(0, Vec::len);
    if !matches!(strength, 2 | 3)
        || width < strength as usize
        || rows.iter().any(|r| r.len() != width)
    {
        return Err(
            "Use a rectangular table with at least 2 or 3 factors for the selected strength".into(),
        );
    }
    let mut order: Vec<_> = (0..rows.len()).collect();
    order.sort_by_key(|&i| mix(seed.wrapping_add(i as u64)));
    let mut seen = HashSet::new();
    let mut selected = vec![];
    for index in order {
        let row = &rows[index];
        let before = seen.len();
        for a in 0..width {
            for b in a + 1..width {
                let pair = ((a, row[a]), (b, row[b]));
                if strength == 2 {
                    seen.insert((pair, None));
                } else {
                    for (c, &value) in row.iter().enumerate().skip(b + 1) {
                        seen.insert((pair, Some((c, value))));
                    }
                }
            }
        }
        if seen.len() != before {
            selected.push(index);
        }
    }
    Ok(selected)
}

// SplitMix64 finalizer. This only changes the order of legal rows.
fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

impl Recording {
    /// Remove events while replay still produces the first identical failure.
    /// This minimizes a diagnostic trace, never a live trading session.
    pub fn reduce_failure(&self, profile: &Profile, scenario: Scenario) -> Result<Self, String> {
        let report = self.coverage(profile)?;
        let failure = report.cases[&scenario]
            .evidence
            .iter()
            .find(|item| item.outcome == Outcome::Fail)
            .ok_or("No failure for the selected scenario")?;
        let mut reduced = self.clone();
        reduced.header.run = None;
        loop {
            let count = reduced.events.len();
            for index in (0..count).rev() {
                if failure.events.contains(&reduced.events[index].id) {
                    continue;
                }
                let removed = reduced.events.remove(index);
                if !reduced
                    .coverage(profile)
                    .is_ok_and(|c| c.cases[&scenario].evidence.contains(failure))
                {
                    reduced.events.insert(index, removed);
                }
            }
            if reduced.events.len() == count {
                return Ok(reduced);
            }
        }
    }
}

impl super::Plan {
    /// Drive a synchronous in-memory peer with a virtual clock. The callback
    /// receives elapsed milliseconds and one sent frame. Return zero or more
    /// wire replies in order. Seeded delivery delays never reorder replies.
    pub fn simulate(
        &self,
        profile: &Profile,
        seed: u64,
        max_delay_ms: u32,
        mut peer: impl FnMut(u64, &[u8]) -> Result<Vec<Vec<u8>>, String>,
    ) -> Result<(Recording, Outcome), String> {
        use super::Action;
        use crate::{Flow, RecordedMessage};
        use std::collections::VecDeque;

        let mut log = self.recording();
        let mut replies = VecDeque::new();
        let mut sample = seed;

        loop {
            match self.next(profile, &log)? {
                Action::Send { mut message } => {
                    let now = log.header.end_ms;
                    let response = peer(now, &message.bytes)?;
                    message.flow = Flow::Sent;
                    log.push_message(now, message)?;
                    for bytes in response {
                        sample = sample.wrapping_add(0x9e3779b97f4a7c15);
                        let delay = mix(sample) % (u64::from(max_delay_ms) + 1);
                        let last = replies.back().map_or(now, |(time, _)| *time);
                        replies.push_back((last.max(now.saturating_add(delay)), bytes));
                    }
                }
                Action::Wait { deadline_ms, .. } => {
                    let Some(&(at, _)) = replies.front().filter(|(time, _)| *time <= deadline_ms)
                    else {
                        log.header.end_ms = deadline_ms;
                        continue;
                    };
                    while replies.front().is_some_and(|(time, _)| *time == at) {
                        let (_, bytes) = replies.pop_front().expect("checked queue");
                        log.push_message(at, RecordedMessage::wire(Flow::Received, bytes))?;
                    }
                }
                Action::Done { outcome } => return Ok((log, outcome)),
            }
        }
    }
}
