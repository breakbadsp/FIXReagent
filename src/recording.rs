//! The recording is the input to replay. Treat it as sensitive, even in Base64 form.
use crate::{Capture, Finding, Input, Profile, Version};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EventId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ConnectionId(pub u64);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Flow {
    Sent,
    Received,
    Partial,
    Failed,
    Unconfirmed,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordedMessage {
    pub flow: Flow,
    /// The send completed, but the capture records when it started.
    #[serde(default)]
    pub time_before_write: bool,
    #[serde(with = "binary")]
    pub bytes: Vec<u8>,
    pub capture: Capture,
    #[serde(default)]
    pub delimiter: Option<String>,
    #[serde(default)]
    pub masked_tags: Vec<u32>,
    #[serde(default)]
    pub utc_ms: Option<i64>,
}
impl RecordedMessage {
    pub fn wire(flow: Flow, bytes: Vec<u8>) -> Self {
        Self {
            flow,
            time_before_write: false,
            bytes,
            capture: Capture::Complete,
            delimiter: None,
            masked_tags: vec![],
            utc_ms: None,
        }
    }
    pub fn input(&self) -> Input<'_> {
        Input {
            bytes: &self.bytes,
            capture: self.capture,
            delimiter: self.delimiter.as_ref().map(|d| d.as_bytes()),
            masked_tags: &self.masked_tags,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum EventKind {
    Open,
    Close,
    Gap,
    Tick,
    Message(RecordedMessage),
    Attempt(RecordedMessage),
    WriteResult { attempt: EventId, flow: Flow },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Event {
    pub id: EventId,
    pub session: String,
    pub connection: ConnectionId,
    pub elapsed_ms: u64,
    pub kind: EventKind,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Policy {
    pub reply_ms: u64,
    pub max_clock_skew_ms: Option<u64>,
    pub local_id: Option<String>,
    pub peer_id: Option<String>,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            reply_ms: 2000,
            max_clock_skew_ms: None,
            local_id: None,
            peer_id: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Check {
    pub events: Vec<EventId>,
    pub finding: Finding,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Report {
    pub checker: String,
    pub version: Version,
    pub profile: String,
    pub policy: Policy,
    pub end_ms: u64,
    pub checks: Vec<Check>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecordingHeader {
    #[serde(default)]
    pub run: Option<crate::Run>,
    pub schema: u32,
    pub version: Version,
    pub profile: String,
    pub policy: Policy,
    pub end_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Recording {
    pub header: RecordingHeader,
    pub events: Vec<Event>,
}

impl Recording {
    /// Append a frame for a fresh single-connection plan. Use explicit events for multi-session logs.
    pub fn push_message(
        &mut self,
        elapsed_ms: u64,
        message: RecordedMessage,
    ) -> Result<(), String> {
        if elapsed_ms < self.header.end_ms {
            return Err("Elapsed time decreased".into());
        }
        let id = self
            .events
            .last()
            .map_or(Some(1), |event| event.id.0.checked_add(1))
            .ok_or("Event ID overflow")?;
        let (session, connection) = self.events.first().map_or_else(
            || ("plan".into(), ConnectionId(1)),
            |event| (event.session.clone(), event.connection),
        );
        self.events.push(Event {
            id: EventId(id),
            session,
            connection,
            elapsed_ms,
            kind: EventKind::Message(message),
        });
        self.header.end_ms = elapsed_ms;
        Ok(())
    }
    pub fn new(profile: &Profile, policy: Policy, end_ms: u64, events: Vec<Event>) -> Self {
        Self {
            header: RecordingHeader {
                run: None,
                schema: 1,
                version: profile.version(),
                profile: profile.digest().into(),
                policy,
                end_ms,
            },
            events,
        }
    }
    pub fn write(&self, mut output: impl Write) -> std::io::Result<()> {
        serde_json::to_writer(&mut output, &self.header)?;
        writeln!(output)?;
        for event in &self.events {
            serde_json::to_writer(&mut output, event)?;
            writeln!(output)?;
        }
        Ok(())
    }
    pub fn read(input: impl BufRead) -> Result<Self, String> {
        let mut lines = input.lines();
        let first = lines
            .next()
            .ok_or("Missing recording header")?
            .map_err(|e| e.to_string())?;
        let header: RecordingHeader = serde_json::from_str(&first).map_err(|e| e.to_string())?;
        if header.schema != 1 {
            return Err("Unsupported recording schema".into());
        }
        let mut events = vec![];
        for (index, line) in lines.enumerate() {
            let text = line.map_err(|e| e.to_string())?;
            events
                .push(serde_json::from_str(&text).map_err(|e| format!("Line {}: {e}", index + 2))?);
        }
        Ok(Self { header, events })
    }
    pub fn replay(&self, profile: &Profile) -> Result<Report, String> {
        if self.header.schema != 1
            || self.header.profile != profile.digest()
            || self.header.version != profile.version()
        {
            return Err("Recording requires the original schema and profile".into());
        }
        let mut analyzer = profile.with_policy(self.header.policy.clone());
        for event in &self.events {
            analyzer.push(event)?
        }
        analyzer.finish(self.header.end_ms)
    }
}

mod binary {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&STANDARD.encode(bytes))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        STANDARD
            .decode(String::deserialize(d)?)
            .map_err(serde::de::Error::custom)
    }
}
