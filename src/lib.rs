//! Independent diagnostics for FIX 4.2, 4.3 and 4.4.
//!
//! ```
//! use fixreagent::{Capture, Input, Outcome, Profile, Version};
//!
//! let profile = Profile::standard(Version::Fix44);
//! let input = Input::text(b"35=D|54=Z|38=ABC|", b"|", Capture::Unknown);
//! let result = profile.validate(input);
//! let errors: Vec<_> = result.findings.iter()
//!     .filter(|f| f.outcome == Outcome::Fail)
//!     .map(|f| f.rule.as_str())
//!     .collect();
//! assert_eq!(errors, ["field.enum", "field.type"]);
//! ```
mod compare;
mod conformance;
mod decode;
mod dictionary;
mod recording;
mod session;
mod structure;
mod suite;
mod validate;
mod value;
mod venue;

pub use compare::*;
pub use conformance::*;
pub use decode::*;
pub use dictionary::*;
pub use recording::*;
pub use session::*;
pub use suite::*;

use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Outcome {
    Pass,
    Fail,
    Inconclusive,
    Observation,
    Unsupported,
    TestError,
    Skipped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    Fix,
    Venue,
    Policy,
    Capture,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: String,
    pub source: Source,
    pub outcome: Outcome,
    pub tag: Option<u32>,
    pub path: Vec<Entry>,
    pub span: Option<Range<usize>>,
    pub expected: String,
    pub observed: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Entry {
    pub group: u32,
    pub index: usize,
}

pub struct Analysis<'a> {
    pub input: Input<'a>,
    pub fields: Vec<Field<'a>>,
    pub findings: Vec<Finding>,
    pub uncertain: Option<Range<usize>>,
}

impl Analysis<'_> {
    pub fn value(&self, tag: u32) -> Option<&[u8]> {
        let mut matches = self
            .fields
            .iter()
            .filter(|f| f.tag == tag && f.path.is_empty());
        let field = matches.next()?;
        if matches.next().is_some() || field.masked {
            return None;
        }
        Some(field.value)
    }
    pub fn text(&self, tag: u32) -> Option<&str> {
        std::str::from_utf8(self.value(tag)?).ok()
    }
    pub fn outcome(&self) -> Outcome {
        if self
            .findings
            .iter()
            .any(|f| f.outcome == Outcome::TestError)
        {
            Outcome::TestError
        } else if self.findings.iter().any(|f| f.outcome == Outcome::Fail) {
            Outcome::Fail
        } else if self.findings.is_empty() {
            Outcome::Pass
        } else {
            Outcome::Inconclusive
        }
    }
}
