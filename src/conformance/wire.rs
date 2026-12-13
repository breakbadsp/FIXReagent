use crate::{Input, Outcome, Profile, Version};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum Mutation {
    Remove { tag: u32 },
    Duplicate { tag: u32 },
    Replace { tag: u32, value: String },
    BadLength,
    BadChecksum,
}

impl Profile {
    /// Apply one edit to a valid wire frame. Field edits require a unique scalar.
    pub fn mutate(&self, bytes: &[u8], edit: &Mutation) -> Result<Vec<u8>, String> {
        let parsed = self.validate(Input::wire(bytes));
        if parsed.outcome() != Outcome::Pass {
            return Err("Start with a valid wire frame".into());
        }
        let start = parsed.fields[2].span.start;
        let end = parsed.fields.last().ok_or("Missing CheckSum")?.span.start;
        let mut body = bytes[start..end].to_vec();
        if let Mutation::Remove { tag }
        | Mutation::Duplicate { tag }
        | Mutation::Replace { tag, .. } = edit
        {
            let mut matches = parsed.fields.iter().filter(|field| field.tag == *tag);
            let field = matches.next().ok_or("Missing field")?;
            if matches.next().is_some()
                || !field.path.is_empty()
                || matches!(tag, 8..=10)
                || self.dictionary.lengths.contains_key(tag)
                || self.dictionary.lengths.values().any(|t| t == tag)
            {
                return Err("Choose a unique top-level scalar outside the framing fields".into());
            }
            let range = field.span.start - start..field.span.end + 1 - start;
            match edit {
                Mutation::Replace { value, .. } => {
                    if value.contains('\x01') {
                        return Err("SOH inside a scalar".into());
                    }
                    body.splice(
                        field.value_span.start - start..field.value_span.end - start,
                        value.bytes(),
                    );
                }
                Mutation::Remove { .. } => {
                    body.drain(range);
                }
                Mutation::Duplicate { .. } => {
                    body.splice(
                        range.end..range.end,
                        bytes[field.span.start..=field.span.end].iter().copied(),
                    );
                }
                _ => unreachable!(),
            }
        }
        Ok(frame(self.version(), &body, Some(edit)))
    }
}

pub(super) fn frame(version: Version, body: &[u8], edit: Option<&Mutation>) -> Vec<u8> {
    let length = body.len() + usize::from(matches!(edit, Some(Mutation::BadLength)));
    let mut bytes = format!("8={}\x019={length}\x01", version.begin_string()).into_bytes();
    bytes.extend_from_slice(body);
    let sum = bytes.iter().copied().fold(0u8, u8::wrapping_add);
    let sum = sum.wrapping_add(u8::from(matches!(edit, Some(Mutation::BadChecksum))));
    bytes.extend(format!("10={sum:03}\x01").bytes());
    bytes
}
