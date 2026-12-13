use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn send(socket: &mut impl Write, kind: &str, seq: u32, fields: &str) {
    let body =
        format!("35={kind}|49=B|56=A|34={seq}|52=20261213-00:00:00|{fields}").replace('|', "\x01");
    let frame = format!("8=FIX.4.4\x019={}\x01{body}", body.len());
    let total = frame.bytes().fold(0u8, u8::wrapping_add);
    write!(socket, "{frame}10={total:03}\x01").unwrap();
}

fn receive(reader: &mut impl BufRead) {
    loop {
        let mut field = vec![];
        assert!(reader.read_until(1, &mut field).unwrap() > 0);
        if field.starts_with(b"10=") {
            break;
        }
    }
}

fn traffic(mode: &str) -> serde_json::Value {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("recording.jsonl");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_fixreagent"))
        .args([
            "--json",
            "probe",
            &listener.local_addr().unwrap().to_string(),
            "--execute",
            "--local",
            "A",
            "--peer",
            "B",
            "--record",
        ])
        .arg(&file)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let socket = loop {
        if let Ok((stream, _)) = listener.accept() {
            break stream;
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5))
    };
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut stream = BufReader::new(socket);
    receive(&mut stream);
    send(stream.get_mut(), "A", 1, "98=0|108=30|");
    receive(&mut stream);
    match mode {
        "wrong" => send(stream.get_mut(), "0", 2, "112=WRONG|"),
        "close" => drop(stream),
        "silent" => {}
        _ => unreachable!(),
    }
    let result = child.wait_with_output().unwrap();
    let replay = Command::new(env!("CARGO_BIN_EXE_fixreagent"))
        .args(["--json", "replay"])
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(result.stdout, replay.stdout);
    let coverage = Command::new(env!("CARGO_BIN_EXE_fixreagent"))
        .args(["--json", "coverage"])
        .arg(&file)
        .output()
        .unwrap();
    let summary: serde_json::Value = serde_json::from_slice(&coverage.stdout).unwrap();
    let cases = &summary["coverage"]["cases"];
    assert_eq!(cases["logon"]["outcome"], "Pass");
    assert_eq!(
        cases["test_request"]["outcome"],
        if mode == "close" {
            "Inconclusive"
        } else {
            "Fail"
        }
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn silence_fails() {
    assert_eq!(traffic("silent")["certificate"]["outcome"], "Fail")
}
#[test]
fn wrong_reply_does_not_pass() {
    assert_eq!(traffic("wrong")["certificate"]["outcome"], "Fail")
}
#[test]
fn disconnect_is_not_a_timeout() {
    assert_eq!(traffic("close")["certificate"]["outcome"], "TestError")
}

#[test]
fn preview_does_not_connect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_fixreagent"))
        .args([
            "probe",
            &listener.local_addr().unwrap().to_string(),
            "--local",
            "A",
            "--peer",
            "B",
        ])
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
