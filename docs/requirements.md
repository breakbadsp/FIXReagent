# FIXReagent requirements

A checked item has local implementation or verification evidence in the
[verification index](../verification/README.md). Host release and upgrade
checks remain open until the applications pin their own suite revisions.

## Phase 1 scope

Deliver a standalone library for FIX 4.2, 4.3 and 4.4. A developer or a tool
such as FIXTester can validate one raw message, compare two messages, or
analyze a recorded conversation. The caller can use each operation directly
without a running engine, network connection, database or command-line tool.

Phase 1 covers all standard tags and message definitions in each version,
including application messages. It covers the conditional rules listed below.
The [delivery phases](design.md#delivery-phases) place full session recovery,
the command-line tool, integrations, active tests and certification after
Phase 1. Host tools handle order workflows and load generation.

### Select a dictionary

- [x] Validate a message for each supported FIX version with the built-in
  dictionary and no external dictionary files.
- [x] Check each dictionary against an identified revision of its FIX source.
  Account for every standard field, type, enumeration, message, component
  and repeating group. Report missing definitions and version differences.
- [x] Import a QuickFIX XML dictionary at runtime. Validate the same message
  with and without the resulting venue profile. Accept a custom tag only
  where the profile permits it. Identify the rule that changed the result.
- [x] Import a dictionary with an undefined field reference. Report the
  import error. Repeat the previous checks and get the same results.
- [x] Omit a standard message from a full venue dictionary. Report it as
  unsupported by that venue. A standard profile must still recognize it.

### Validate and decode one message

- [x] Supply the same visible fields as wire bytes and as text with
  `|`, `^A` and a custom delimiter. Report the same invalid Side value
  and highlight its exact position in each input. Mark wire length and
  checksum checks inconclusive for text. Leave literal pipes in wire
  values unchanged.
- [x] A six-byte RawData value containing `A`, SOH and `54=Z` must produce
  no Side finding. Cut the capture after the embedded SOH. Only a known
  complete message with this ending can establish a length failure.
- [x] Show the tag number, field name, original value and enumeration meaning
  where available. Preserve unknown fields, duplicates and wire order.
- [x] Check framing, header and trailer order, BodyLength(9) and CheckSum(10).
  Read data fields by byte length, including embedded delimiters. Report a
  length mismatch when the evidence establishes it.
- [x] Detect unknown tags, tags from another version, fields that the message
  does not allow, missing required fields, empty values, invalid types and
  invalid enumeration values.
- [x] Detect duplicates within one field scope. Accept the same tag in
  different group entries. Check group counts, delimiters, field order
  and nested groups. Identify the affected entry.
- [x] For a fragment that can omit Price(44), report its presence as
  inconclusive when the order requires it. For a complete readable order
  without the required field, report the missing tag and enclosing scope.
- [x] Check common field dependencies. For NewOrderSingle, test a limit
  order without Price(44) and a stop order without StopPx(99). Repeat
  with the required field present. Apply the selected version's rules.
- [x] Check calendar dates, timestamp format and precision. Flag
  OrigSendingTime(122) later than SendingTime(52). Check clock deviation
  only with a reliable capture timestamp and a configured tolerance.
- [x] Return all independent findings in one call. For example, report both
  an invalid Side(54) and a nonnumeric OrderQty(38). Each finding identifies
  the rule and its source, location, expected value and observed evidence.
  Distinguish a missing field from a field that the capture cannot establish.

### Compare two messages

- [x] Identify added, removed, changed and reordered fields, including changes
  inside repeating groups. Let the caller ignore selected tags. Ignoring
  MsgSeqNum(34) and SendingTime(52) must still show a change to Price(44).
- [x] Swap two entries with unique keys and change one value. With those
  keys selected, report the reorder and the value change in the correct
  entry. Repeat with duplicate keys and report ambiguous alignment.
- [x] Compare `1.0` and `1.00` in the same field. Report the byte difference.
  Ignoring that field must leave both validation results unchanged.

### Analyze a conversation

- [x] Check BeginString(8), SenderCompID(49) and TargetCompID(56) against
  the session profile or observed Logon, accounting for direction. Detect
  different HeartBtInt(108) values in the two Logon messages.
- [x] Identify gaps, repeats and decreases in MsgSeqNum(34) per direction.
  Show any retransmission indicators and flag possible missing indicators.
  Record anomalies as observations. A gap alone does not prove a peer error.
- [x] Match a session Reject to the original message using RefSeqNum(45),
  direction and session context. Check RefMsgType(372) and RefTagID(371)
  when present. Compare the peer's reason with independent validation.
  If the original is missing or ambiguous, report an inconclusive result.
- [x] Run the [TestRequest cases](#example-to-test-the-requirements) and
  meet the [passive analysis criteria](#r3-check-recorded-and-incoming-traffic-without-sending-test-messages).

Run the applicable cases for all three versions. Include valid, invalid and
incomplete inputs. Record exclusions and unsupported rules. A finding about
one message does not certify the session.

## Later release criteria

### Phase 2. Recovery and replay

- [x] Record sequence numbers 1 and 4 in one direction. Show the missing
  range 2 through 3. Replay 2 and show that 3 is still missing. Close the
  range with a valid gap fill covering 3. An invalid gap fill must leave
  it open. Repeat with a reset and a reconnect as separate cases.
- [x] Cover successful and rejected Logon, Heartbeat, Logout and reconnect
  with complete and interrupted recordings. Check resend ranges against
  their replayed messages and gap fills.
- [x] Run validation, comparison and replay through the command-line tool.
  Match the library's rule IDs, outcomes, differences and evidence. Read
  back a recording with binary data and recover the exact bytes. Reject
  an unsupported recording version or a mismatched profile revision.

### Phase 3. Passive integration

- [x] Compare saved replay and incoming events in FIXTester with the
  standalone run in [R2](#r2-publish-the-reusable-suite-independently).
  Enable and disable analysis on the same inputs. Outbound messages and
  session state must agree.
- [x] Force the capture adapter to drop events. Mark the gap and verify
  that the analyzer cannot infer a timeout from the missing interval.
- [ ] Run FIXSim with its original pinned revision after a FIXTester upgrade.

### Phase 4. Active tests and certification

- [x] Meet [R4](#r4-exercise-a-live-fix-system) and the
  [report criteria](#conformance-report) for both session roles.
  Abort a required case and verify that the run cannot pass.

## What can we certify?

| Question | Evidence | Limit |
| --- | --- | --- |
| Does a model preserve an invariant? | TLC explores the states of a TLA+ model under a specified configuration. | The result applies to that model, its assumptions and its bounds. |
| Does an engine implement the rule? | An engine test replays a path and checks internal state and outputs. | The result covers the paths and build tested. |
| Did a peer conform? | A checker compares observed messages with a specified rule. A live test can also control the inputs. | The result covers observable behavior in this run. |

To **certify** a run, issue a reproducible conformance report for a named
profile and test suite. A pass makes no claim about untested behavior,
internal state or third-party accreditation.

The profile selects the FIX version, peer role, dictionary, venue rules and
timing policy. The suite lists the required cases for that profile.

## R1. Make the existing checks easy to review and reproduce

Give a reviewer one directory with an index of specifications, assumptions,
configurations, commands, test cases and links to the code they exercise.
Identify which checks need access to an engine or its storage.

See the [verification index](../verification/README.md) for the current baseline.

- [x] From the index, run [SessionRecovery](../verification/session-recovery/SessionRecovery.tla)
  with its [configuration](../verification/session-recovery/SessionRecovery.cfg). Find all
  seven invariants and the bounds of four sequence numbers, two probes and
  two messages in flight. Identify exclusions such as real timer durations.
- [x] Follow a recovery path to its [Rust test](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs).
  In a scratch model, allow delivery across a gap. TLC must report a
  counterexample. Record which steps the Rust test can reproduce.
- [x] Classify [seeded simulation](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-sim/tests/seeds.rs),
  [wire fuzzing](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/tools/fuzz-wire.sh) and
  [QuickFIX/J interoperability tests](https://github.com/breakbadsp/fixsim/blob/7048468e8ed07129023d8b61f9a616b9aa896e14/crates/fixsim-engine/tests/quickfix.rs)
  separately from model checking. Keep [SendDurability](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/verification/send-durability/SendDurability.tla)
  with FIXTester. A peer cannot observe its SQLite transactions.

## R2. Publish the reusable suite independently

Maintain one versioned source for portable models, rules, examples and
scenarios in a separate repository. FIXTester and FIXSim must be able to
select a suite version and keep their own implementation tests.

- [x] From a clean checkout of the suite, run the shared model and check a
  sample conversation without either application's source or binary.
- [x] For each rule, identify its source, FIX version, peer role, required
  evidence and expected result. Distinguish a FIX rule from a venue override
  or a local test policy. Link each modeled rule to its invariant and a
  replay case. Mark rules with no corresponding model.
- [x] Run each session case for FIX 4.2, 4.3 and 4.4. Include passing,
  failing and incomplete recordings for each applicable version. Document
  each version difference or exclusion. Report coverage by version.
- [x] Run the same passing and failing examples through
  the standalone tool and FIXTester. Both must report the same rule IDs,
  outcomes and evidence.
- [ ] Upgrade one consumer and reproduce the other consumer's pinned run.

## R3. Check recorded and incoming traffic without sending test messages

Start with recorded traffic. The library must run without sockets, a live
clock, a FIXTester database or a running FIX engine. It reads ordered events
and a profile. It derives expected behavior from the rules independently of
the engine under test. It uses recorded elapsed time for deadlines.
In Phase 3, FIXTester supplies the same events as messages arrive.
Passive checks must leave session state, replies and sequence numbers unchanged.

- [x] A complete frame with a bad checksum fails the checksum rule even if
  the engine rejects the frame. Show the frame, expected and actual values.
  A truncated capture alone cannot establish a bad checksum.
- [x] Match each TestRequest to its reply within one session and connection.
  A reply on a second connection with the same ID cannot satisfy the first
  request. A missing direction or an unconfirmed send leaves dependent
  checks inconclusive. Independent frame checks still run.
- [x] Analyze the same recording twice. Supply it as a complete file and
  then one event at a time. Both runs must produce the same findings.
  Preserve raw bytes, direction, elapsed time, connection boundaries, send
  status, capture gaps and the observation end time. The current
  [raw export](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/README.md#history-and-storage) alone cannot establish
  all of these facts.

## R4. Exercise a live FIX system

In Phase 4, run the suite from the standalone tool or FIXTester.
Let a tester select an authorized test endpoint, role, profile and scenarios.
Run as initiator or acceptor. Show planned traffic and require explicit
selection of scenarios that send orders, reset sequences or disrupt a session.

- [x] Run a scenario against an independent FIX implementation without
  installing code on the peer. Record the preconditions, sent messages,
  allowed replies, correlation fields, time limit and observed events.
- [x] Exercise a correct reply, a wrong reply and silence with a controlled
  peer. Distinguish a missed deadline on a working connection from a local
  send failure or a gap in the recording. Stop sending when the user aborts.
- [x] Replay the recorded run without a connection. The same rules must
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
| The matching Heartbeat arrives exactly at two seconds. | Pass |
| The first matching Heartbeat arrives one millisecond late after continuous capture. | Fail |
| A Heartbeat with `112=OTHER` arrives, then a matching one before the deadline. | Pass. Only the second reply counts. |
| Only `112=OTHER` arrives, or no reply arrives, during a complete two-second observation. | Fail |
| Capture ends after one second without a match. | Inconclusive |
| A partial write has no confirmed completion. | Inconclusive |
| A capture gap could hide a reply. | Inconclusive |
| The tester cannot send the request. | Test error. No peer verdict. |

The [engine test](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs) named
`matching_heartbeat_above_a_gap_answers_the_test_request_without_skipping`
also checks that the receiver still expects sequence number 2 after a reply
at 3. An external tester can observe a ResendRequest. It cannot read the
peer's expected sequence number. Keep those assertions separate.

## Conformance report

Phase 2 reports record diagnostic results. Phase 4 adds certification.

- [x] Each report identifies the target and build if known, profile and
  dictionary revisions, suite and checker versions, recording identifier,
  selected cases and observation period. Include the rule ID, expected and
  observed results, and event references for each finding.
  Exclude credentials from exported reports.
- [x] Show skipped and unsupported cases. Issue a passing report only if
  every required case ran and passed. A capture with no applicable cases
  cannot pass the suite.
