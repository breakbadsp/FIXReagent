//! A pass covers the two required cases of one named, recorded probe run.
use crate::{EventKind, Flow, Outcome, Profile, Recording, Report};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum Role {
    Initiator,
    Acceptor,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Run {
    pub target: String,
    pub build: Option<String>,
    pub role: Role,
    pub aborted: bool,
}

#[derive(Debug, Serialize)]
pub struct Certificate {
    pub suite: &'static str,
    pub recording: String,
    pub run: Run,
    pub cases: Vec<Case>,
    pub outcome: Outcome,
}
#[derive(Debug, Serialize)]
pub struct Case {
    pub rule: &'static str,
    pub outcome: Outcome,
}

impl Recording {
    pub fn certify(&self, profile: &Profile) -> Result<(Report, Certificate), String> {
        let run = self.header.run.clone().ok_or("No active run metadata")?;
        let report = self.replay(profile)?;
        let cases = ["session.logon", "session.test_request"]
            .into_iter()
            .map(|rule| {
                let mut matching = report.checks.iter().filter(|c| c.finding.rule == rule);
                let outcome = match matching.next() {
                    None => Outcome::Skipped,
                    Some(first) if matching.next().is_none() => first.finding.outcome,
                    _ => Outcome::Inconclusive,
                };
                Case { rule, outcome }
            })
            .collect::<Vec<_>>();
        let failed = report
            .checks
            .iter()
            .any(|c| c.finding.outcome == Outcome::Fail);
        let incomplete = report
            .checks
            .iter()
            .any(|c| !matches!(c.finding.outcome, Outcome::Pass | Outcome::Observation));
        let outcome = if run.aborted
            || report
                .checks
                .iter()
                .any(|c| c.finding.outcome == Outcome::TestError)
        {
            Outcome::TestError
        } else if failed {
            Outcome::Fail
        } else if incomplete
            || !cases.iter().all(|c| c.outcome == Outcome::Pass)
            || !self.probe_order(profile, &run.role)
        {
            Outcome::Inconclusive
        } else {
            Outcome::Pass
        };
        let mut hash = Sha256::new();
        self.write(&mut hash).map_err(|e| e.to_string())?;
        let certificate = Certificate {
            suite: "fixreagent/probe/1",
            recording: format!("{:x}", hash.finalize()),
            run,
            cases,
            outcome,
        };
        Ok((report, certificate))
    }

    fn probe_order(&self, profile: &Profile, role: &Role) -> bool {
        let first = if *role == Role::Initiator {
            Flow::Sent
        } else {
            Flow::Received
        };
        let mut logons = 0;
        let mut request = false;
        let Some(start) = self.events.first() else {
            return false;
        };
        for e in &self.events {
            if e.session != start.session || e.connection != start.connection {
                return false;
            }
            match &e.kind {
                EventKind::Message(m) => {
                    let result = profile.validate(m.input());
                    match result.text(35) {
                        Some("A") if !request => {
                            if (logons == 0) != (first == m.flow) {
                                return false;
                            }
                            logons += 1;
                        }
                        Some("1") if logons == 2 && m.flow == Flow::Sent => request = true,
                        Some("0") if request && m.flow == Flow::Received => {}
                        _ => return false,
                    }
                }
                EventKind::Open if e.id == start.id => {}
                EventKind::Tick => {}
                _ => return false,
            }
        }
        request
    }
}
