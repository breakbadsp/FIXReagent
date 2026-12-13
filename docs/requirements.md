# FIX verification and conformance

Draft for discussion. The first suite covers FIX 4.2, 4.3 and 4.4 session
rules together. We propose an offline analysis library as the first deliverable.
The library design and FIXTester integration remain open.

An engine developer needs to review the specifications and reproduce the
checks. A tester needs to check a message, a recorded conversation, or a
live FIX system without access to its source code. Both need to trace each
finding to a rule and the evidence for it.

## What can we certify?

| Question | Evidence | Limit |
| --- | --- | --- |
| Does a model preserve an invariant? | TLC explores the states of a TLA+ model under a specified configuration. | The result applies to that model, its assumptions and its bounds. |
| Does an engine implement the rule? | An engine test replays a path and checks internal state and outputs. | The result covers the paths and build tested. |
| Did a peer conform? | A checker compares observed messages with a specified rule. A live test can also control the inputs. | The result covers observable behavior in this run. |

For the first release, **certify** means issuing a reproducible conformance
report for a named profile and test suite. A pass makes no claim about
untested behavior, internal state or third-party accreditation.

The profile selects the FIX version, peer role, dictionary, venue rules and
timing policy. The suite lists the required cases for that profile. Check
framing and fields as needed for session rules. Defer order workflows and
full application message validation.

## R1. Make the existing checks easy to review and reproduce

Give a reviewer one directory with an index of specifications, assumptions,
configurations, commands, test cases and links to the code they exercise.
Identify which checks need access to an engine or its storage.

See the [verification index](../verification/README.md) for the current baseline.

- [ ] From the index, run [SessionRecovery](../verification/session-recovery/SessionRecovery.tla)
  with its [configuration](../verification/session-recovery/SessionRecovery.cfg). Find all
  seven invariants and the bounds of four sequence numbers, two probes and
  two messages in flight. Identify exclusions such as real timer durations.
- [ ] Follow a recovery path to its [Rust test](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs).
  In a scratch model, allow delivery across a gap. TLC must report a
  counterexample. Record which steps the Rust test can reproduce.
- [ ] Classify [seeded simulation](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-sim/tests/seeds.rs),
  [wire fuzzing](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/tools/fuzz-wire.sh) and
  [QuickFIX/J interoperability tests](https://github.com/breakbadsp/fixsim/blob/7048468e8ed07129023d8b61f9a616b9aa896e14/crates/fixsim-engine/tests/quickfix.rs)
  separately from model checking. Keep [SendDurability](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/verification/send-durability/SendDurability.tla)
  with FIXTester. A peer cannot observe its SQLite transactions.

## R2. Publish the reusable suite independently

Maintain one versioned source for portable models, rules, examples and
scenarios in a separate repository. FIXTester and FIXSim must be able to
select a suite version and keep their own implementation tests.

- [ ] From a clean checkout of the suite, run the shared model and check a
  sample conversation without either application's source or binary.
- [ ] For each rule, identify its source, FIX version, peer role, required
  evidence and expected result. Distinguish a FIX rule from a venue override
  or a local test policy. Link each modeled rule to its invariant and a
  replay case. Mark rules with no corresponding model.
- [ ] Run each session case for FIX 4.2, 4.3 and 4.4. Include passing,
  failing and incomplete recordings for each applicable version. Document
  each version difference or exclusion. Report coverage by version.
- [ ] Run the same passing and failing examples through the standalone tool
  and FIXTester. Both must report the same rule IDs, outcomes and evidence.
  Updating one consumer must leave the other's selected version reproducible.

## R3. Check recorded and incoming traffic without sending test messages

Start with recorded traffic. The library must run without sockets, a live
clock, a FIXTester database or a running FIX engine. It reads ordered events
and a profile. It derives expected behavior from the rules independently of
the engine under test. It uses recorded elapsed time for deadlines.
FIXTester can later supply the same events as messages arrive. Passive checks must leave
session state, replies and sequence numbers unchanged.

- [ ] A complete frame with a bad checksum fails the checksum rule even if
  the engine rejects the frame. Show the frame, expected and actual values.
  A truncated capture alone cannot establish a bad checksum.
- [ ] Check session fields against the selected dictionary and venue rules.
  Show which rule changed the result when a venue requires an extra field.
- [ ] Match each TestRequest to its reply within one session and connection.
  A reply on a second connection with the same ID cannot satisfy the first
  request. A missing direction or an unconfirmed send leaves dependent
  checks inconclusive. Independent frame checks still run.
- [ ] Analyze the same recording twice. Supply it as a complete file and
  then one event at a time. Both runs must produce the same findings.
  Preserve raw bytes, direction, elapsed time, connection boundaries, send
  status, capture gaps and the observation end time. The current
  [raw export](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/README.md#history-and-storage) alone cannot establish
  all of these facts.

## R4. Exercise a live FIX system

Run the suite from the standalone tool or FIXTester. Let a tester select
an authorized test endpoint, role, profile and scenarios.
Run as initiator or acceptor. Show planned traffic and require explicit
selection of scenarios that send orders, reset sequences or disrupt a session.

- [ ] Run a scenario against an independent FIX implementation without
  installing code on the peer. Record the preconditions, sent messages,
  allowed replies, correlation fields, time limit and observed events.
- [ ] Exercise a correct reply, a wrong reply and silence with a controlled
  peer. Distinguish a missed deadline on a working connection from a local
  send failure or a gap in the recording. Stop sending when the user aborts.
- [ ] Replay the recorded run without a connection. The same rules must
  produce the same findings, including the timeout decision.

## Example to test the requirements

Repeat the following cases for FIX 4.2, 4.3 and 4.4. Start each recording
in an active session with an attempt to send TestRequest (`35=1`, `112=PING-7`).
The example profile requires a valid Heartbeat (`35=0`) with the same
TestReqID within two seconds of the completed send. A reply at exactly two
seconds counts. This deadline is a test policy.

| Observed evidence | Reply check |
| --- | --- |
| A Heartbeat with `112=PING-7` arrives after one second. | Pass |
| A Heartbeat with `112=OTHER` arrives, then a matching one before the deadline. | Pass. Only the second reply counts. |
| Only `112=OTHER` arrives, or no reply arrives, during a complete two-second observation. | Fail |
| Capture ends after one second without a match. | Inconclusive |
| The tester cannot send the request. | Test error. No peer verdict. |

The [engine test](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs) named
`matching_heartbeat_above_a_gap_answers_the_test_request_without_skipping`
also checks that the receiver still expects sequence number 2 after a reply
at 3. An external tester can observe a ResendRequest. It cannot read the
peer's expected sequence number. Keep those assertions separate.

## Conformance report

- [ ] Each report identifies the target and build if known, profile and
  dictionary revisions, suite and checker versions, recording identifier,
  selected cases and observation period. Include the rule ID, expected and
  observed results, and event references for each finding.
  Exclude credentials from exported reports.
- [ ] Show skipped and unsupported cases. Issue a passing report only if
  every required case ran and passed. A capture with no applicable cases
  cannot pass the suite.
