use crate::{Analysis, Entry, Finding, Outcome, Profile, Source};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Capture {
    Complete,
    Truncated,
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Input<'a> {
    pub bytes: &'a [u8],
    pub capture: Capture,
    pub delimiter: Option<&'a [u8]>,
    pub masked_tags: &'a [u32],
}

impl<'a> Input<'a> {
    pub fn wire(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            capture: Capture::Complete,
            delimiter: None,
            masked_tags: &[],
        }
    }
    pub fn text(bytes: &'a [u8], delimiter: &'a [u8], capture: Capture) -> Self {
        Self {
            delimiter: Some(delimiter),
            capture,
            ..Self::wire(bytes)
        }
    }
}

#[derive(Debug)]
pub struct Field<'a> {
    pub tag: u32,
    pub value: &'a [u8],
    pub masked: bool,
    pub span: Range<usize>,
    pub value_span: Range<usize>,
    pub path: Vec<Entry>,
}

impl Field<'_> {
    pub fn text(&self) -> Option<&str> {
        if self.masked {
            return None;
        }
        std::str::from_utf8(self.value).ok()
    }
    pub fn number(&self) -> Option<u32> {
        if self.masked {
            return None;
        }
        unsigned(self.value)
    }
}

pub(crate) fn unsigned(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    bytes.iter().try_fold(0u32, |n, b| {
        if !b.is_ascii_digit() {
            return None;
        }
        n.checked_mul(10)?.checked_add(u32::from(b - b'0'))
    })
}

impl Analysis<'_> {
    pub(crate) fn issue(&mut self, rule: &str, span: Range<usize>, expected: &str) {
        let outcome = if self.input.capture == Capture::Complete && self.input.delimiter.is_none() {
            Outcome::Fail
        } else {
            Outcome::Inconclusive
        };
        self.findings.push(Finding {
            rule: rule.into(),
            source: Source::Fix,
            outcome,
            span: Some(span.clone()),
            path: vec![],
            tag: None,
            expected: expected.into(),
            observed: format!("{} input bytes", span.len()),
        });
    }
}

fn position(bytes: &[u8], needle: &[u8]) -> Option<usize> {
    bytes.windows(needle.len()).position(|w| w == needle)
}

impl Profile {
    pub(crate) fn decode<'a>(&self, input: Input<'a>) -> Analysis<'a> {
        let bytes = input.bytes;
        let delimiter = input.delimiter.unwrap_or(b"\x01");
        let mut result = Analysis {
            input,
            fields: vec![],
            findings: vec![],
            uncertain: None,
        };
        if delimiter.is_empty() {
            result.issue("input.delimiter", 0..bytes.len(), "nonempty delimiter");
            result.findings[0].outcome = Outcome::TestError;
            result.uncertain = Some(0..bytes.len());
            return result;
        }
        let mut start = 0;
        while start < bytes.len() {
            let rest = &bytes[start..];
            let boundary = position(rest, delimiter);
            let segment = &rest[..boundary.unwrap_or(rest.len())];
            let Some((tag, offset)) = parse_tag(segment) else {
                let next = boundary.map_or(bytes.len(), |n| start + n + delimiter.len());
                result.issue(
                    "field.syntax",
                    start..next,
                    "positive numeric tag followed by =",
                );
                start = next;
                continue;
            };
            let value_start = start + offset;
            let is_data = self
                .field(tag)
                .is_some_and(|d| matches!(d.kind.as_str(), "DATA" | "XMLDATA"));
            let mut end = boundary.map(|n| start + n);
            if is_data {
                // A delimiter inside the payload is not a field boundary.
                end = self.data_end(&result, tag, value_start);
                if end.is_none() {
                    result.uncertain = Some(start..bytes.len());
                    result.issue(
                        "data.length",
                        start..bytes.len(),
                        "paired length and complete payload",
                    );
                    break;
                }
            }
            if end.is_none() && input.delimiter.is_none() {
                result.uncertain = Some(start..bytes.len());
                result.issue("field.truncated", start..bytes.len(), "SOH terminator");
                break;
            }
            let end = end.unwrap_or(bytes.len());
            result.fields.push(Field {
                tag,
                value: &bytes[value_start..end],
                masked: input.masked_tags.contains(&tag),
                span: start..end,
                value_span: value_start..end,
                path: vec![],
            });
            start = end + delimiter.len();
        }
        result
    }

    fn data_end(&self, analysis: &Analysis<'_>, tag: u32, start: usize) -> Option<usize> {
        let length = analysis.fields.last()?;
        if self.dictionary.lengths.get(&length.tag) != Some(&tag) {
            return None;
        }
        let delimiter = analysis.input.delimiter.unwrap_or(b"\x01");
        let end = start.checked_add(length.number()? as usize)?;
        let bytes = analysis.input.bytes;
        if !bytes.get(end..)?.starts_with(delimiter) {
            return None;
        }
        if analysis.input.delimiter.is_some() && position(&bytes[start..end], delimiter).is_some() {
            return None;
        }
        Some(end)
    }
}

fn parse_tag(segment: &[u8]) -> Option<(u32, usize)> {
    let equal = segment.iter().position(|b| *b == b'=')?;
    let tag = unsigned(&segment[..equal])?;
    (tag > 0 && segment[0] != b'0').then_some((tag, equal + 1))
}
