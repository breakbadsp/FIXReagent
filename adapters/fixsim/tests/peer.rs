//! Drive the standalone probe against FIXSim's independent session implementation.
use fix_codec::{Decoder, UtcMillis, frame};
use fix_session::{Config, Elapsed, Now, Role, SequenceNumbers, Session};
use fixreagent::{ConnectionId, EventId, Flow, Outcome, Profile, Version};
use fixreagent_fixsim::observe;
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn cli() -> Command {
    Command::new(std::env::var_os("FIXREAGENT_BIN").expect("Use tools/check-hosts.sh"))
}
fn read_frame(socket: &mut TcpStream) -> Vec<u8> {
    let mut bytes = vec![];
    loop {
        let mut byte = [0; 1];
        socket.read_exact(&mut byte).unwrap();
        bytes.push(byte[0]);
        if frame(&bytes, 4096).unwrap().is_some() {
            return bytes;
        }
    }
}
fn now(start: Instant) -> Now {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    Now {
        utc: UtcMillis(ms),
        elapsed: Elapsed(start.elapsed().as_millis() as u64),
    }
}
fn exercise(version: Version, role: Role) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.jsonl");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let version_name = version.begin_string();
    let mut command = cli();
    command
        .args([
            "--fix",
            &version_name[4..],
            "--json",
            "probe",
            &address.to_string(),
            "--local",
            "A",
            "--peer",
            "B",
            "--execute",
            "--record",
        ])
        .arg(&path);
    if role == Role::Initiator {
        command.arg("--accept");
    }
    let child = command.stdout(Stdio::piped()).spawn().unwrap();
    let start = Instant::now();
    listener.set_nonblocking(true).unwrap();
    let mut socket = if role == Role::Initiator {
        drop(listener);
        loop {
            if let Ok(stream) = TcpStream::connect(address) {
                break stream;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10))
        }
    } else {
        loop {
            if let Ok((stream, _)) = listener.accept() {
                break stream;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10))
        }
    };
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let config = Config::new(role, version_name.as_bytes(), b"B", b"A");
    let mut session = Session::new(config, SequenceNumbers::default());
    session.on_connected(now(start));
    let mut decoder = Decoder::new(64);
    let mut events = vec![];
    for step in 0..=2 {
        let mut output = vec![];
        session.take_output(&mut output);
        if !output.is_empty() {
            socket.write_all(&output).unwrap();
            events.push(observe(
                "test",
                ConnectionId(1),
                EventId(events.len() as u64),
                now(start),
                Flow::Sent,
                &output,
            ));
        }
        if step == 2 {
            break;
        }
        let bytes = read_frame(&mut socket);
        events.push(observe(
            "test",
            ConnectionId(1),
            EventId(events.len() as u64),
            now(start),
            Flow::Received,
            &bytes,
        ));
        session.on_message(now(start), &decoder.decode(&bytes).unwrap());
    }
    let result = child.wait_with_output().unwrap();
    let output: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(result.status.success(), "{output}");
    assert_eq!(output["certificate"]["outcome"], "Pass");
    let replay = cli()
        .args(["--fix", &version_name[4..], "--json", "replay"])
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(result.stdout, replay.stdout);
    let report = Profile::standard(version)
        .analyze(&events, now(start).elapsed.0)
        .unwrap();
    assert!(report.checks.iter().any(|c|c.finding.rule=="session.test_request" && c.finding.outcome==Outcome::Pass));
}

#[test]
fn both_roles_all_versions() {
    for version in Version::ALL {
        exercise(version, Role::Acceptor);
        exercise(version, Role::Initiator);
    }
}

#[test]
fn seeded_virtual_sessions_reproduce_the_same_peer_verdict() {
    use fixreagent::{PlanOptions, Scenario};
    for version in Version::ALL {
        let profile = Profile::standard(version);
        let mut baseline = None;
        for seed in [0, 1, 47, 100, 999] {
            let mut options = PlanOptions::new("A", "B", 1797156000000);
            options.seed = seed;
            let plan = profile.plan(Scenario::TestRequest, &options).unwrap();
            let run = || {
                let config = Config::new(
                    Role::Acceptor,
                    version.begin_string().as_bytes(),
                    b"B",
                    b"A",
                );
                let mut session = Session::new(config, SequenceNumbers::default());
                let time = |ms| Now {
                    elapsed: Elapsed(ms),
                    utc: UtcMillis(options.utc_ms as u64 + ms),
                };
                session.on_connected(time(0));
                let mut decoder = Decoder::new(64);
                plan.simulate(&profile, seed, 250, |ms, bytes| {
                    session.on_message(time(ms), &decoder.decode(bytes).unwrap());
                    let mut output = vec![];
                    session.take_output(&mut output);
                    Ok(vec![output])
                })
                .unwrap()
            };
            let (log, verdict) = run();
            assert_eq!(verdict, Outcome::Pass);
            assert_eq!(run(), (log.clone(), verdict));
            let coverage = log.coverage(&profile).unwrap();
            let first = baseline.get_or_insert_with(|| coverage.clone());
            assert!(first.differences(&coverage).unwrap().is_empty());
        }
    }
}
