//! Read FIXTester history pages on a worker, outside the transport thread.
use fixreagent::{ConnectionId, Event, EventId, EventKind, Flow, RecordedMessage};
use fixtester_desktop::store::{Direction, Entry, Filter, Store};

pub struct History {
    profile_id: i64,
    connection: ConnectionId,
    last_row: Option<i64>,
    next_id: u64,
    first_ms: Option<u64>,
    elapsed_ms: u64,
}

impl History {
    pub fn new(profile_id: i64, connection: ConnectionId) -> Self {
        Self {
            profile_id,
            connection,
            last_row: None,
            next_id: 0,
            first_ms: None,
            elapsed_ms: 0,
        }
    }

    /// Call once for saved history or repeatedly as new rows arrive.
    /// A page that no longer contains the previous row indicates lost evidence.
    pub fn poll(&mut self, store: &Store) -> fixtester_desktop::Result<Vec<Event>> {
        let mut rows = vec![];
        let mut before = None;
        loop {
            let page = store.history(self.profile_id, &Filter::default(), before)?;
            let Some(oldest) = page.last() else { break };
            before = Some(oldest.id);
            let reached = self.last_row.is_some_and(|last| oldest.id <= last);
            rows.extend(page);
            if reached {
                break;
            }
        }
        let lost = self
            .last_row
            .is_some_and(|id| !rows.iter().any(|row| row.id == id));
        let mut events = vec![];
        if lost {
            self.last_row = None;
            events.push(self.event(EventKind::Gap))
        }
        let rows_end = rows.first().map(|r| r.id);
        for row in rows.into_iter().rev() {
            if self.last_row.is_some_and(|id| row.id <= id) {
                continue;
            }
            // The worker can still change the transfer count until finish_write.
            if row.status == "Unconfirmed" && rows_end == Some(row.id) {
                break;
            }
            self.last_row = Some(row.id);
            let start = *self.first_ms.get_or_insert(row.time.0);
            self.elapsed_ms = self.elapsed_ms.max(row.time.0.saturating_sub(start));
            let message = recorded(row);
            events.push(self.event(EventKind::Message(message)));
        }
        Ok(events)
    }

    fn event(&mut self, kind: EventKind) -> Event {
        self.next_id += 1;
        Event {
            id: EventId(self.next_id),
            connection: self.connection,
            session: self.profile_id.to_string(),
            elapsed_ms: self.elapsed_ms,
            kind,
        }
    }
}

pub fn recorded(row: Entry) -> RecordedMessage {
    let flow = match row.direction {
        Direction::Received => Flow::Received,
        Direction::Sent if row.status == "Sent" && row.transferred == row.raw.len() => Flow::Sent,
        Direction::Sent if row.transferred > 0 => Flow::Partial,
        Direction::Sent if row.status == "Write failed" => Flow::Failed,
        Direction::Sent => Flow::Unconfirmed,
    };
    let mut message = RecordedMessage::wire(flow, row.raw);
    message.time_before_write = flow == Flow::Sent;
    message.utc_ms = i64::try_from(row.time.0).ok();
    message
}
