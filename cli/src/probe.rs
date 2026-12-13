//! One fresh test connection. Only Logon and TestRequest are sent.
use crate::Result;
use clap::Args;
use fixreagent::{
    Capture, ConnectionId, Event, EventId, EventKind, Flow, Outcome, Policy, Profile,
    RecordedMessage, Recording, Role, Run,
};
use std::{
    fs::OpenOptions,
    io::{self, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

static CANCELLED: AtomicBool = AtomicBool::new(false);

#[derive(Args)]
pub struct Options {
    /// Connect to this peer, or bind here with --accept.
    endpoint: SocketAddr,
    #[arg(long)]
    local: String,
    #[arg(long)]
    peer: String,
    #[arg(long)]
    accept: bool,
    /// Authorize the displayed traffic. Without this option no socket is opened.
    #[arg(long)]
    execute: bool,
    /// New private JSON Lines recording. Required with --execute.
    #[arg(long, required_if_eq("execute", "true"))]
    record: Option<PathBuf>,
}

pub fn run(profile: &Profile, options: Options) -> Result<Option<Recording>> {
    for id in [&options.local, &options.peer] {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_graphic()) {
            return Err("Invalid CompID".into());
        }
    }
    let role = if options.accept {
        Role::Acceptor
    } else {
        Role::Initiator
    };
    eprintln!(
        "{role:?} {} {} -> {} on {}. Fresh test session only. Send Logon (34=1), then TestRequest (34=2). Wait 2000 ms for a matching Heartbeat.",
        profile.version().begin_string(),
        options.local,
        options.peer,
        options.endpoint
    );
    if !options.execute {
        return Ok(None);
    }
    ctrlc::set_handler(|| CANCELLED.store(true, Ordering::Relaxed))?;
    let mut output = OpenOptions::new();
    output.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        output.mode(0o600);
    }
    let file = output.open(options.record.as_ref().ok_or("Missing recording path")?)?;
    let policy = Policy {
        local_id: Some(options.local.clone()),
        peer_id: Some(options.peer.clone()),
        ..Default::default()
    };
    let mut recording = Recording::new(profile, policy, 0, vec![]);
    let start = Instant::now();
    let mut run = Probe {
        profile,
        options: &options,
        start,
        events: &mut recording.events,
    };
    let result = run.exchange();
    recording.header.end_ms = start.elapsed().as_millis() as u64;
    recording.header.run = Some(Run {
        target: options.endpoint.to_string(),
        build: None,
        role,
        aborted: result.is_err(),
    });
    recording.write(file)?;
    if let Err(error) = result {
        eprintln!("Test interrupted. {error}")
    }
    Ok(Some(recording))
}

struct Probe<'a> {
    profile: &'a Profile,
    options: &'a Options,
    start: Instant,
    events: &'a mut Vec<Event>,
}

impl Probe<'_> {
    fn record(&mut self, kind: EventKind) {
        self.events.push(Event {
            id: EventId(self.events.len() as u64 + 1),
            session: "probe".into(),
            connection: ConnectionId(1),
            elapsed_ms: self.start.elapsed().as_millis() as u64,
            kind,
        });
    }
    fn connect(&self) -> Result<TcpStream> {
        let timeout = Duration::from_secs(10);
        if !self.options.accept {
            return Ok(TcpStream::connect_timeout(&self.options.endpoint, timeout)?);
        }
        let listener = TcpListener::bind(self.options.endpoint)?;
        listener.set_nonblocking(true)?;
        while self.start.elapsed() < timeout {
            check_abort()?;
            match listener.accept() {
                Ok((stream, _)) => return Ok(stream),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err("No peer connected".into())
    }

    fn exchange(&mut self) -> Result<()> {
        let mut socket = self.connect()?;
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        self.record(EventKind::Open);
        let mut received = vec![];
        if !self.options.accept {
            self.send(&mut socket, "A", 1, "98=0\x01108=30\x01")?
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        let logon = self
            .receive(&mut socket, &mut received, deadline)?
            .ok_or("Logon timed out")?;
        let message = self.profile.validate(fixreagent::Input::wire(&logon));
        if message.outcome() != Outcome::Pass
            || message.text(35) != Some("A")
            || message.text(49) != Some(&self.options.peer)
            || message.text(56) != Some(&self.options.local)
            || message.text(34) != Some("1")
            || message.text(141) == Some("Y")
        {
            return Err("Expected a valid fresh Logon without reset".into());
        }
        let interval = message
            .text(108)
            .ok_or("Missing HeartBtInt")?
            .parse::<u32>()?;
        if self.options.accept {
            self.send(&mut socket, "A", 1, &format!("98=0\x01108={interval}\x01"))?
        } else if interval != 30 {
            return Err("Heartbeat interval mismatch".into());
        }
        self.send(&mut socket, "1", 2, "112=FXR-1\x01")?;
        let deadline = Instant::now() + Duration::from_secs(2);
        while let Some(bytes) = self.receive(&mut socket, &mut received, deadline)? {
            let reply = self.profile.validate(fixreagent::Input::wire(&bytes));
            if reply.text(35) == Some("0")
                && reply.text(112) == Some("FXR-1")
                && reply.outcome() == Outcome::Pass
                && reply.text(49) == Some(&self.options.peer)
                && reply.text(56) == Some(&self.options.local)
            {
                break;
            }
        }
        check_abort()
    }

    fn send(&mut self, stream: &mut TcpStream, kind: &str, seq: u32, fields: &str) -> Result<()> {
        check_abort()?;
        let now = chrono::Utc::now().format("%Y%m%d-%H:%M:%S%.3f");
        let body = format!(
            "35={kind}\x0149={}\x0156={}\x0134={seq}\x0152={now}\x01{fields}",
            self.options.local, self.options.peer
        );
        let mut bytes = format!(
            "8={}\x019={}\x01{body}",
            self.profile.version().begin_string(),
            body.len()
        )
        .into_bytes();
        let checksum = bytes.iter().copied().fold(0u8, u8::wrapping_add);
        bytes.extend(format!("10={checksum:03}\x01").bytes());
        let result = stream.write_all(&bytes);
        let flow = if result.is_ok() {
            Flow::Sent
        } else {
            Flow::Failed
        };
        self.record(EventKind::Message(RecordedMessage::wire(flow, bytes)));
        result?;
        Ok(())
    }

    fn receive(
        &mut self,
        stream: &mut TcpStream,
        buffer: &mut Vec<u8>,
        deadline: Instant,
    ) -> Result<Option<Vec<u8>>> {
        let mut chunk = [0; 4096];
        loop {
            check_abort()?;
            if let Some(size) = frame_size(buffer)?
                && buffer.len() >= size
            {
                let bytes: Vec<_> = buffer.drain(..size).collect();
                self.record(EventKind::Message(RecordedMessage::wire(
                    Flow::Received,
                    bytes.clone(),
                )));
                return Ok(Some(bytes));
            }
            if Instant::now() >= deadline {
                if !buffer.is_empty() {
                    let mut partial = RecordedMessage::wire(Flow::Received, std::mem::take(buffer));
                    partial.capture = Capture::Truncated;
                    self.record(EventKind::Message(partial));
                }
                return Ok(None);
            }
            match stream.read(&mut chunk) {
                Ok(0) => {
                    self.record(EventKind::Close);
                    return Err("Peer closed connection".into());
                }
                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

fn check_abort() -> Result<()> {
    if CANCELLED.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    Ok(())
}

fn frame_size(bytes: &[u8]) -> Result<Option<usize>> {
    if bytes.len() > 1_048_576 {
        return Err("Frame exceeds 1 MiB".into());
    }
    let mut delimiters = bytes
        .iter()
        .enumerate()
        .filter_map(|(i, &b)| (b == 1).then_some(i));
    let (Some(first), Some(second)) = (delimiters.next(), delimiters.next()) else {
        return Ok(None);
    };
    let length = bytes[first + 1..second]
        .strip_prefix(b"9=")
        .ok_or("Missing BodyLength")?;
    let length = std::str::from_utf8(length)?.parse::<u32>()?;
    if length > 1_048_576 {
        return Err("Invalid BodyLength".into());
    }
    Ok(Some(second + 1 + length as usize + 7))
}
