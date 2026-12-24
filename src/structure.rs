use crate::{Analysis, Capture, Entry, Finding, Member, Outcome, Profile};
use std::collections::BTreeSet;

struct Slot<'a> {
    tag: u32,
    group: Option<&'a [Member]>,
    section: u8,
}

impl Profile {
    pub(crate) fn structure(&self, result: &mut Analysis<'_>) {
        let message = result
            .text(35)
            .and_then(|kind| self.dictionary.messages.get(kind));
        if message.is_none()
            && let Some(field) = result.fields.iter().find(|f| f.tag == 35 && !f.masked)
        {
            let mut finding = field
                .error("message.type", "defined message type")
                .with_profile(self);
            if self.venue
                && field.text().is_some_and(|t| {
                    Self::standard(self.version)
                        .dictionary
                        .messages
                        .contains_key(t)
                })
            {
                finding.outcome = Outcome::Unsupported;
            }
            result.findings.push(finding);
        }
        let mut slots = vec![];
        self.slots(&self.dictionary.header, 0, &mut slots);
        if let Some(body) = message {
            self.slots(&body.members, 1, &mut slots)
        }
        self.slots(&self.dictionary.trailer, 2, &mut slots);
        let mut cursor = 0;
        let seen = self.scan(result, &mut cursor, &slots, &[], message.is_some());
        self.require(result, &self.dictionary.header, &seen, &[]);
        self.require(result, &self.dictionary.trailer, &seen, &[]);
        if let Some(body) = message {
            self.require(result, &body.members, &seen, &[])
        }
    }

    fn slots<'a>(&'a self, members: &'a [Member], section: u8, out: &mut Vec<Slot<'a>>) {
        for member in members {
            match member {
                Member::Field(tag, _) => out.push(Slot {
                    tag: *tag,
                    group: None,
                    section,
                }),
                Member::Group(tag, _, children) => out.push(Slot {
                    tag: *tag,
                    group: Some(children),
                    section,
                }),
                Member::Component(name, _) => {
                    self.slots(&self.dictionary.components[name], section, out)
                }
            }
        }
    }

    // A group entry ends at the next delimiter tag or the first field outside its scope.
    fn scan(
        &self,
        result: &mut Analysis<'_>,
        cursor: &mut usize,
        slots: &[Slot<'_>],
        path: &[Entry],
        known: bool,
    ) -> BTreeSet<u32> {
        let mut seen = BTreeSet::new();
        let mut last_position = 0;
        let mut section = 0;
        while let Some(tag) = result.fields.get(*cursor).map(|f| f.tag) {
            let position = slots.iter().position(|s| s.tag == tag);
            if !path.is_empty()
                && ((position.is_none() && !self.continues(result, *cursor, slots))
                    || (position == Some(0) && !seen.is_empty()))
            {
                break;
            }
            let field = &mut result.fields[*cursor];
            *cursor += 1;
            field.path = path.to_vec();
            if !seen.insert(tag) && (known || position.is_some()) {
                result
                    .findings
                    .push(field.error("field.duplicate", "one occurrence in this scope"));
            }
            let Some(position) = position else {
                if known && self.field(tag).is_some() {
                    result.findings.push(
                        field
                            .error("field.disallowed", "field allowed in this message")
                            .with_profile(self),
                    );
                }
                continue;
            };
            let slot = &slots[position];
            if path.is_empty() {
                if slot.section < section {
                    result
                        .findings
                        .push(field.error("frame.section", "header, body, trailer"))
                }
                section = section.max(slot.section);
            } else if position < last_position {
                result.findings.push(
                    field
                        .error("group.order", "dictionary order")
                        .with_profile(self),
                );
            }
            last_position = position;
            if let Some(children) = slot.group {
                self.group(result, cursor, children, path);
            }
        }
        seen
    }

    // Agreed tags have no defined place. They stay in a group entry only when a
    // member of that group follows; otherwise they belong to the enclosing scope.
    fn continues(&self, result: &Analysis<'_>, cursor: usize, slots: &[Slot<'_>]) -> bool {
        self.custom_tags.contains(&result.fields[cursor].tag)
            && result.fields[cursor..]
                .iter()
                .find(|f| !self.custom_tags.contains(&f.tag))
                .is_some_and(|f| slots.iter().any(|s| s.tag == f.tag))
    }

    fn group(
        &self,
        result: &mut Analysis<'_>,
        cursor: &mut usize,
        members: &[Member],
        path: &[Entry],
    ) {
        let count_index = *cursor - 1;
        let tag = result.fields[count_index].tag;
        let mut slots = vec![];
        self.slots(members, 1, &mut slots);
        let Some(delimiter) = slots.first() else {
            return;
        };
        let mut total = 0;
        while let Some(field) = result.fields.get(*cursor) {
            if !slots.iter().any(|s| s.tag == field.tag) {
                break;
            }
            total += 1;
            let mut child = path.to_vec();
            child.push(Entry {
                group: tag,
                index: total,
            });
            if field.tag != delimiter.tag {
                let mut issue = field.error("group.delimiter", delimiter.tag.to_string());
                issue.path = child.clone();
                result.findings.push(issue);
            }
            let seen = self.scan(result, cursor, &slots, &child, true);
            self.require(result, members, &seen, &child);
        }
        let count = &result.fields[count_index];
        if count.number().is_some_and(|n| n as usize != total) {
            let issue = count.error("group.count", total.to_string());
            if *cursor == result.fields.len()
                && (result.input.capture != Capture::Complete || result.uncertain.is_some())
            {
                result.findings.push(issue.inconclusive())
            } else {
                result.findings.push(issue)
            }
        }
    }

    fn require(
        &self,
        result: &mut Analysis<'_>,
        members: &[Member],
        seen: &BTreeSet<u32>,
        path: &[Entry],
    ) {
        for member in members {
            match member {
                Member::Component(name, mandatory) => {
                    let children = &self.dictionary.components[name];
                    if *mandatory || self.present(children, seen) {
                        self.require(result, children, seen, path)
                    }
                }
                Member::Field(tag, true) | Member::Group(tag, true, _) if !seen.contains(tag) => {
                    let mut issue = Finding::missing(*tag, "field.required", "required field")
                        .with_profile(self);
                    issue.path = path.to_vec();
                    result.absent(issue);
                }
                _ => {}
            }
        }
    }
    fn present(&self, members: &[Member], seen: &BTreeSet<u32>) -> bool {
        members.iter().any(|m| match m {
            Member::Field(tag, _) | Member::Group(tag, _, _) => seen.contains(tag),
            Member::Component(name, _) => self.present(&self.dictionary.components[name], seen),
        })
    }
}
