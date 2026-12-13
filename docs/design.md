# Offline analysis first

These proposals are open for discussion. The [requirements](requirements.md)
define the scope of the first suite.

Start with recorded evidence. A recording lets us test the same failure
repeatedly, including a missed deadline, without waiting for a peer. A live
connection can later supply the same events. The checker must make its own
decisions even when FIXTester accepts a message that violates a rule.

## Proposed delivery order

1. Index the existing checks. Identify which session rules a recording can
   establish. Keep internal engine assertions in the engine tests.
2. Build the offline library in the independent repository. Start with the
   TestRequest cases across all three versions. Add Logon, Heartbeat,
   sequence gaps, resend, gap fill, reset, reconnect and Logout.
3. Add a command-line tool for replay and reports. Let FIXTester check saved
   sessions, then incoming traffic. Compare both results with offline replay.
4. Add active scenarios. The runner controls the connection and records
   events. The library evaluates them. Keep one implementation of each rule.

## Design options for discussion

The main integration choice is how FIXTester calls the offline library.

- **Library and command-line tool.** FIXTester calls the library as events
  arrive. The tool uses the same library for independent runs. This fits
  FIXTester's single binary. A suite upgrade requires a new FIXTester build.
- **Separate executable.** FIXTester sends events to the tool and reads
  findings back. The tool can update independently. Both programs must
  agree on an event format and handle interruptions.

We propose embedding the library to preserve the single binary. Choose a
separate executable if independent suite updates are a release requirement.

## First design discussion

Use the [TestRequest cases](requirements.md#example-to-test-the-requirements)
to decide the following questions before choosing an API.

- What is the smallest event record that distinguishes a confirmed write,
  a partial write and a missing capture interval?
- Which checks can start in the middle of a session? What evidence restores
  confidence in the expected sequence number after a gap or reconnect?
- How will a rule identify its FIX source, version differences, venue
  overrides and any related TLA+ invariant?
- What should the report retain so another tester can reproduce the verdict
  without exposing credentials?

A useful first demonstration is to replay the same recording in one batch
and one event at a time. Both paths must agree on the verdict and the
events that support it for every supported FIX version.
