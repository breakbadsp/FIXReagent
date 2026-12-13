use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn diagnostic_json_preserves_independent_failures() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fixreagent"))
        .args(["--json", "validate", "--delimiter", "|", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"35=D|54=Z|38=ABC|554=SECRET|")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("SECRET"));
    let report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let findings = report["findings"].as_array().unwrap();
    for rule in ["field.enum", "field.type"] {
        assert!(findings.iter().any(|item| item["rule"] == rule));
    }
}

#[test]
fn compare_has_the_same_locations_as_the_library() {
    use fixreagent::*;
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    let a = b"35=D|34=3|44=1|";
    let b = b"35=D|34=4|44=2|";
    std::fs::write(&first, a).unwrap();
    std::fs::write(&second, b).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fixreagent"))
        .args(["--json", "compare", "--delimiter", "|", "--ignore", "34"])
        .arg(&first)
        .arg(&second)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let profile = Profile::standard(Version::Fix44);
    let left = profile.validate(Input::text(a, b"|", Capture::Unknown));
    let right = profile.validate(Input::text(b, b"|", Capture::Unknown));
    let expected = compare(
        &left,
        &right,
        &CompareOptions {
            ignore: [34].into(),
            ..Default::default()
        },
    );
    assert_eq!(expected.len(), 1);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["differences"],
        serde_json::to_value(expected).unwrap()
    );
}
