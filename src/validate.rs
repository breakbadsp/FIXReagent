use crate::{
    Analysis, Capture, Definition, Field, Finding, Input, Outcome, Profile, Source, Version, value,
};

impl Profile {
    pub fn validate<'a>(&self, input: Input<'a>) -> Analysis<'a> {
        let mut result = self.decode(input);
        if input.delimiter == Some(b"") {
            return result;
        }
        self.structure(&mut result);
        for (index, field) in result.fields.iter().enumerate() {
            if let Some(finding) = self.check_field(field) {
                result.findings.push(finding)
            }
            if let Some(data) = self.dictionary.lengths.get(&field.tag)
                && result.fields.get(index + 1).map(|f| f.tag) != Some(*data)
                && result.uncertain.is_none()
                && result.input.capture == Capture::Complete
            {
                result
                    .findings
                    .push(field.error("data.pair", format!("followed by {data}")));
            }
        }
        self.framing(&mut result);
        self.dependencies(&mut result);
        result.findings.sort_by(|a, b| {
            let position = |f: &Finding| f.span.as_ref().map_or(usize::MAX, |r| r.start);
            position(a).cmp(&position(b)).then(a.rule.cmp(&b.rule))
        });
        result
    }

    fn check_field(&self, field: &Field<'_>) -> Option<Finding> {
        if field.masked {
            return Some(
                field
                    .error("field.masked", "available field")
                    .inconclusive(),
            );
        }
        let tag = field.tag;
        let Some(definition) = self.field(tag) else {
            if self.custom_tags.contains(&tag) {
                return field
                    .value
                    .is_empty()
                    .then(|| field.error("field.empty", "nonempty value"));
            }
            let known = Version::ALL
                .iter()
                .any(|v| Profile::standard(*v).field(tag).is_some());
            let rule = if self.venue && Profile::standard(self.version).field(tag).is_some() {
                "field.venue"
            } else if known {
                "field.version"
            } else {
                "field.unknown"
            };
            return Some(field.error(rule, "defined tag").with_profile(self));
        };
        if field.value.is_empty() {
            return Some(field.error("field.empty", "nonempty value"));
        }
        if matches!(definition.kind.as_str(), "DATA" | "XMLDATA") {
            return None;
        }
        let Some(text) = field.text() else {
            return Some(field.error("field.type", &definition.kind));
        };
        // EndSeqNo=0 selects all messages from BeginSeqNo onward.
        let valid = match tag {
            16 => field.number().is_some(),
            7 | 34 | 36 => field.number().is_some_and(|n| n > 0),
            _ => value::valid(&definition.kind, text),
        };
        if !valid {
            return Some(
                field
                    .error("field.type", &definition.kind)
                    .with_profile(self),
            );
        }
        if tag != 35 && !definition.permits(text) {
            return Some(
                field
                    .error("field.enum", format!("defined {} value", definition.name))
                    .with_profile(self),
            );
        }
        None
    }

    fn framing(&self, result: &mut Analysis<'_>) {
        if let Some(begin) = result.fields.iter().find(|f| f.tag == 8 && !f.masked)
            && begin.value != self.version.begin_string().as_bytes()
        {
            result
                .findings
                .push(begin.error("frame.version", self.version.begin_string()))
        }
        // A venue may omit standard fields from its XML, but cannot remove wire framing.
        for tag in [8, 9, 35, 10] {
            if !result.fields.iter().any(|field| field.tag == tag)
                && !result
                    .findings
                    .iter()
                    .any(|f| f.tag == Some(tag) && f.rule == "field.required")
            {
                result.absent(Finding::missing(
                    tag,
                    "field.required",
                    "required framing field",
                ));
            }
        }
        if result.input.capture == Capture::Complete {
            for (position, tag) in [
                (0, 8),
                (1, 9),
                (2, 35),
                (result.fields.len().saturating_sub(1), 10),
            ] {
                if let Some((actual, field)) =
                    result.fields.iter().enumerate().find(|(_, f)| f.tag == tag)
                    && actual != position
                    && (tag != 10 || result.uncertain.is_none())
                {
                    result
                        .findings
                        .push(field.error("frame.position", format!("field {}", position + 1)));
                }
            }
        }
        let bytes = result.input.bytes;
        let checksum = result.fields.iter().find(|f| f.tag == 10);
        let length = result.fields.iter().find(|f| f.tag == 9);
        if result.input.capture != Capture::Complete || result.input.delimiter.is_some() {
            for (tag, rule) in [(9, "frame.length"), (10, "frame.checksum")] {
                result
                    .findings
                    .push(Finding::missing(tag, rule, "complete wire bytes").inconclusive());
            }
            return;
        }
        // A damaged DATA field can hide the trailer from the field decoder.
        let trailer = bytes.len().checked_sub(7).filter(|&start| {
            start > 0
                && bytes[start - 1] == 1
                && bytes[start..].starts_with(b"10=")
                && bytes.last() == Some(&1)
        });
        let Some(end) = trailer.or_else(|| checksum.map(|f| f.span.start)) else {
            return;
        };
        if let Some(length) = length
            && !length.masked
            && let Some(actual) = end.checked_sub(length.span.end + 1)
            && length.number().is_some_and(|v| v as usize != actual)
        {
            result
                .findings
                .push(length.error("frame.length", actual.to_string()));
        }
        if result.input.masked_tags.contains(&10) {
            return;
        }
        let expected = bytes[..end].iter().copied().fold(0u8, u8::wrapping_add);
        let expected = format!("{expected:03}");
        if let Some(checksum) = checksum {
            if checksum.value != expected.as_bytes() {
                result
                    .findings
                    .push(checksum.error("frame.checksum", expected))
            }
        } else if trailer.is_some() && bytes[end + 3..end + 6] != *expected.as_bytes() {
            let mut issue = Finding::missing(10, "frame.checksum", expected);
            issue.span = Some(end..end + 6);
            issue.observed = String::from_utf8_lossy(&bytes[end + 3..end + 6]).into_owned();
            result.findings.push(issue);
        }
    }

    fn dependencies(&self, result: &mut Analysis<'_>) {
        if result.value(35) == Some(b"D") {
            let required = match result.text(40) {
                Some("2") => &[44][..],
                Some("3") => &[99],
                Some("4") => &[44, 99],
                _ => &[],
            };
            for &tag in required {
                if !result
                    .fields
                    .iter()
                    .any(|f| f.tag == tag && f.path.is_empty())
                {
                    result.absent(Finding::missing(tag, "order.price", "required for OrdType"))
                }
            }
        }
        if let Some(original) = result.fields.iter().find(|f| f.tag == 122)
            && let Some(first) = original.text().and_then(value::timestamp)
            && let Some(sent) = result.text(52).and_then(value::timestamp)
            && first > sent
        {
            result
                .findings
                .push(original.error("time.original", "no later than SendingTime"))
        }
    }
}

impl Definition {
    fn permits(&self, text: &str) -> bool {
        if self.values.is_empty() {
            return true;
        }
        if self.kind.starts_with("MULTIPLE") {
            text.split(' ').all(|s| self.values.contains_key(s))
        } else {
            self.values.contains_key(text)
        }
    }
}

impl Field<'_> {
    pub(crate) fn error(&self, rule: &str, expected: impl Into<String>) -> Finding {
        let mut issue = Finding::missing(self.tag, rule, expected);
        issue.span = Some(self.span.clone());
        issue.path = self.path.clone();
        issue.observed = self.display_value();
        issue
    }

    /// Mask authentication fields and private extensions in formatted results.
    pub fn display_value(&self) -> String {
        if self.masked || matches!(self.tag, 89 | 91 | 96 | 553 | 554 | 925 | 5000..) {
            "[redacted]".into()
        } else {
            String::from_utf8_lossy(self.value).into_owned()
        }
    }
}

impl Analysis<'_> {
    pub(crate) fn absent(&mut self, mut finding: Finding) {
        if self.input.capture != Capture::Complete || self.uncertain.is_some() {
            finding = finding.inconclusive();
        }
        self.findings.push(finding)
    }
}

impl Finding {
    pub(crate) fn missing(tag: u32, rule: &str, expected: impl Into<String>) -> Self {
        Self {
            rule: rule.into(),
            tag: Some(tag),
            span: None,
            source: Source::Fix,
            outcome: Outcome::Fail,
            path: vec![],
            observed: "absent".into(),
            expected: expected.into(),
        }
    }
    pub(crate) fn inconclusive(mut self) -> Self {
        self.outcome = Outcome::Inconclusive;
        self.observed = "insufficient evidence".into();
        self
    }
    pub(crate) fn with_profile(mut self, profile: &Profile) -> Self {
        if profile.venue {
            self.source = Source::Venue
        }
        self
    }
}
