//! Counterparty scenarios. A local stimulus never counts as a peer violation.
mod campaign;
mod monitor;
mod orders;
mod plan;
mod response;
mod wire;

pub use campaign::covering_rows;
pub use plan::*;
pub use wire::Mutation;

use crate::{EventId, Outcome, Recording, Version};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scenario {
    PeerMessage,
    Logon,
    PeerLogon,
    Heartbeat,
    TestRequest,
    Logout,
    SequenceGap,
    BadChecksum,
    BadLength,
    MissingTestReqId,
    Reject,
    Resend,
    GapFill,
    Reset,
    OrderQuantities,
    OrderProgress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Mode {
    Observe,
    Active,
    Isolated,
}

#[derive(Debug, Serialize)]
pub struct Specification {
    pub scenario: Scenario,
    pub mode: Mode,
    pub reference: &'static str,
    pub given: &'static str,
    pub expect: &'static str,
}

impl Scenario {
    pub fn specification(self) -> Specification {
        use Mode::*;
        use Scenario::*;
        let (mode, reference, given, expect) = match self {
            PeerMessage => (
                Observe,
                "FIX dictionary",
                "Peer frame",
                "Valid frame, fields, and CompIDs",
            ),
            Logon => (
                Active,
                "Session 1S",
                "Local Logon",
                "Peer echoes HeartBtInt",
            ),
            PeerLogon => (
                Observe,
                "Session 1B",
                "Peer starts a session",
                "Valid initial Logon",
            ),
            Heartbeat => (
                Observe,
                "Session 4",
                "Peer Heartbeat",
                "Valid Heartbeat frame",
            ),
            TestRequest => (
                Active,
                "Session 4",
                "Confirmed TestRequest",
                "Heartbeat echoes TestReqID by the policy deadline",
            ),
            Logout => (
                Active,
                "Session 13",
                "Local Logout",
                "Peer replies with Logout",
            ),
            SequenceGap => (
                Isolated,
                "Session 9",
                "Local sequence skips a number",
                "ResendRequest covers the first missing number",
            ),
            BadChecksum => (
                Isolated,
                "Session 3",
                "Bad CheckSum then next valid message",
                "ResendRequest covers the corrupt message",
            ),
            BadLength => (
                Isolated,
                "Session 2",
                "Bad BodyLength then next valid message",
                "ResendRequest covers the corrupt message",
            ),
            MissingTestReqId => (
                Isolated,
                "Session 7",
                "TestRequest without TestReqID",
                "Reject references the request and missing field",
            ),
            Reject => (
                Observe,
                "Session 7",
                "Peer Reject",
                "Referenced defect independently reproduced",
            ),
            Resend => (
                Isolated,
                "Session 8",
                "Finite ResendRequest",
                "Retransmissions or GapFills cover the range",
            ),
            GapFill => (
                Isolated,
                "Session 10",
                "Advancing GapFill then TestRequest at NewSeqNo",
                "Matching Heartbeat without requesting the skipped number",
            ),
            Reset => (
                Isolated,
                "Session 11",
                "Advancing Reset then TestRequest at NewSeqNo",
                "Matching Heartbeat without requesting the skipped number",
            ),
            OrderQuantities => (
                Observe,
                "ExecutionReport",
                "Simple active or filled order",
                "OrderQty equals CumQty plus LeavesQty and matches status",
            ),
            OrderProgress => (
                Observe,
                "Order state changes",
                "Successive simple execution reports for an order",
                "CumQty cannot decrease and a fill cannot reopen",
            ),
        };
        Specification {
            scenario: self,
            mode,
            reference,
            given,
            expect,
        }
    }
}

/// Session numbers refer to FIX Trading Community's session test cases.
/// All scenarios use the selected 4.2, 4.3 or 4.4 dictionary.
pub fn catalogue() -> impl Iterator<Item = Specification> {
    use Scenario::*;
    [
        PeerMessage,
        Logon,
        PeerLogon,
        Heartbeat,
        TestRequest,
        Logout,
        SequenceGap,
        BadChecksum,
        BadLength,
        MissingTestReqId,
        Reject,
        Resend,
        GapFill,
        Reset,
        OrderQuantities,
        OrderProgress,
    ]
    .into_iter()
    .map(Scenario::specification)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub outcome: Outcome,
    pub events: Vec<EventId>,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CaseResult {
    pub outcome: Outcome,
    pub evidence: Vec<Evidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Coverage {
    pub version: Version,
    pub profile: String,
    pub reply_ms: u64,
    pub cases: BTreeMap<Scenario, CaseResult>,
}

impl Coverage {
    fn new(log: &Recording) -> Self {
        let cases = catalogue()
            .map(|spec| {
                (
                    spec.scenario,
                    CaseResult {
                        outcome: Outcome::Skipped,
                        evidence: Vec::new(),
                    },
                )
            })
            .collect();
        Self {
            version: log.header.version,
            profile: log.header.profile.clone(),
            reply_ms: log.header.policy.reply_ms,
            cases,
        }
    }

    fn add(
        &mut self,
        case: Scenario,
        outcome: Outcome,
        events: &[EventId],
        reason: impl Into<String>,
    ) {
        let result = self.cases.get_mut(&case).expect("scenario in catalogue");
        if severity(outcome) > severity(result.outcome) {
            result.outcome = outcome;
        }
        result.evidence.push(Evidence {
            outcome,
            events: events.to_vec(),
            reason: reason.into(),
        });
    }

    pub fn outcome(&self, case: Scenario) -> Outcome {
        self.cases
            .get(&case)
            .map_or(Outcome::Skipped, |r| r.outcome)
    }

    /// Only suggest unobserved or inconclusive cases. Never send traffic.
    pub fn missing(&self, isolated: bool) -> Vec<Scenario> {
        catalogue()
            .filter(|s| s.mode == Mode::Active || (isolated && s.mode == Mode::Isolated))
            .map(|s| s.scenario)
            .filter(|s| matches!(self.outcome(*s), Outcome::Skipped | Outcome::Inconclusive))
            .collect()
    }

    /// Compare the same property across peers or equivalent input variations.
    /// A difference does not say which peer conforms.
    pub fn differences(&self, other: &Self) -> Result<Vec<Scenario>, String> {
        if self.profile != other.profile
            || self.version != other.version
            || self.reply_ms != other.reply_ms
        {
            return Err("Use matching profiles and response deadlines".into());
        }
        Ok(catalogue()
            .map(|s| s.scenario)
            .filter(|&s| self.outcome(s) != other.outcome(s))
            .collect())
    }
}

fn severity(outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Skipped => 0,
        Outcome::Pass => 1,
        Outcome::Observation | Outcome::Unsupported | Outcome::Inconclusive => 2,
        Outcome::Fail => 3,
        Outcome::TestError => 4,
    }
}
