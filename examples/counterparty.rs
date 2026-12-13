//! Run without sockets. Replace the callback with your in-memory test peer.
use fixreagent::{Outcome, PlanOptions, Profile, Scenario, Version};

fn main() -> Result<(), String> {
    let profile = Profile::standard(Version::Fix44);
    let options = PlanOptions::new("CLIENT", "BROKER", 1797156000000);
    let plan = profile.plan(Scenario::TestRequest, &options)?;

    // This peer accepts Logon and then fails to answer the TestRequest.
    let mut logon = Some(peer_logon());
    let (recording, outcome) = plan.simulate(&profile, 47, 100, |_, _| {
        Ok(logon.take().into_iter().collect())
    })?;
    assert_eq!(outcome, Outcome::Fail);

    // The same check also works with Recording::read on a saved JSON Lines file.
    let coverage = recording.coverage(&profile)?;
    assert_eq!(coverage.outcome(Scenario::Logon), Outcome::Pass);
    assert_eq!(coverage.outcome(Scenario::TestRequest), outcome);
    println!(
        "TestRequest {outcome:?}. Missing tests {:?}",
        coverage.missing(false)
    );
    Ok(())
}

fn peer_logon() -> Vec<u8> {
    let body =
        "35=A|49=BROKER|56=CLIENT|34=1|52=20261213-10:00:00|98=0|108=30|".replace('|', "\x01");
    let frame = format!("8=FIX.4.4\x019={}\x01{body}", body.len());
    let checksum = frame.bytes().fold(0u8, u8::wrapping_add);
    format!("{frame}10={checksum:03}\x01").into_bytes()
}
