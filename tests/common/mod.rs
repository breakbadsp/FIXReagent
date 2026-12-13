pub fn frame(version: &str, body: &str) -> Vec<u8> {
    let body = body.replace('|', "\x01");
    let mut frame = format!("8={version}\x019={}\x01{body}", body.len());
    let checksum = frame.bytes().fold(0u8, u8::wrapping_add);
    frame.push_str(&format!("10={checksum:03}\x01"));
    frame.into_bytes()
}
