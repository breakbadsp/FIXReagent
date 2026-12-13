//! Convert frames observed at a FIXSim transport boundary to replay events.
//! The adapter cannot modify the engine or dispatch its output.
use fix_session::Now;
use fixreagent::{ConnectionId, Event, EventId, EventKind, Flow, RecordedMessage};

pub fn observe(
    session: &str,
    connection: ConnectionId,
    id: EventId,
    now: Now,
    flow: Flow,
    bytes: &[u8],
) -> Event {
    let mut message = RecordedMessage::wire(flow, bytes.to_vec());
    message.utc_ms = i64::try_from(now.utc.0).ok();
    Event {
        session: session.into(),
        id,
        connection,
        elapsed_ms: now.elapsed.0,
        kind: EventKind::Message(message),
    }
}
