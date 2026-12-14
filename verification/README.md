# Verification index

## Verify the library

Run these commands at the repository root.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The [message tests](../tests/messages.rs) cover field and framing rules,
partial captures and nested groups. The [venue tests](../tests/venue.rs)
check import isolation. The [comparison tests](../tests/compare.rs) check
entry matching and byte differences. The [session tests](../tests/session.rs)
cover deadlines, identity, evidence loss and deterministic replay. The
[recovery tests](../tests/recovery.rs) check gaps across reconnects and
the [probe tests](../cli/tests/probe.rs) exercise loopback failures.

### Dictionary provenance

Run `python3 tools/dictionaries.py` with Python 3 and curl, or pass a local
copy of the ZIP as the first argument. The [generator](../tools/dictionaries.py)
checks the archive digest and writes the three JSON files. Check for changes
with `git diff --exit-code -- data`. The [data license](../data/LICENSE.txt)
applies to the generated definitions. The generator checks that each data
field has a length partner. For FIX 4.3 it uses matching tag pairs from
the other versions. It excludes links to SecurityType(167), a string field.

### Rule coverage

The [session cases](../tests/session.rs) and [recovery cases](../tests/recovery.rs)
run for each of FIX 4.2, 4.3 and 4.4. Both directions use the same rules.
The dictionary selects the version and any venue-specific requirements.
See the [pinned FIX sources](../docs/design.md#dictionary-source-and-representation)
for the field definitions and version differences.

| Rule family | Evidence and source | Related model invariant |
| --- | --- | --- |
| `field.*`, `message.*`, `group.*` | Compare the input with the selected dictionary and group scope. | None |
| `frame.*`, `data.*` | Check wire boundaries and byte counts against the FIX encoding and selected data pairs. | None |
| `order.price`, `time.original` | Compare order type and price fields or the two sending timestamps. | None |
| `input.delimiter`, `field.masked`, `session.write` | Use caller-supplied capture evidence. These checks cannot prove a peer violation. | None |
| `time.deviation` | Compare a reliable UTC timestamp with the local tolerance. | None |
| `session.identity`, `session.logon`, `session.logout`, `session.reject` | Compare peer IDs, matching messages and Reject references with the observed history. | None |
| `session.test_request` | Match the FIX reply and apply the profile deadline. See `deadlines_and_capture_evidence` in [session tests](../tests/session.rs). | `TestRequestEndsOnlyByReply`, `NoFalseHeartbeatTimeout` |
| `sequence.gap`, `sequence.repeat`, `sequence.resend`, `sequence.recovery` | Compare per-direction ranges and report observations. | `GapIsCurrent` covers the receiver's gap, which an observer cannot inspect directly. |
| `sequence.reset` | Reject non-advancing resets and retain the gap. | `RejectedResetDoesNotJump` |

The other invariants concern engine state. No passive check certifies
them. An implementation test drives the engine. A seeded simulation tests
selected event sequences, wire fuzzing tests parser inputs and QuickFIX/J
checks interoperability. None enumerates all model states.

### Host compatibility

Run `tools/check-hosts.sh` with sibling checkouts named `fixtester` and
`fixsim`. The script prints the revisions under test. The initial checks
used FIXTester `b6deb07` and FIXSim `7048468`. They require local loopback
sockets. They use temporary files and a fresh FIXTester database.

- [FIXTester](../adapters/fixtester/tests/loopback.rs) checks saved and
  incremental analysis, CLI replay of valid and damaged traffic, and loss
  of history. It compares replies, sequence numbers and session state with
  analysis enabled and disabled.
- [FIXSim](../adapters/fixsim/tests/peer.rs) checks both roles for all three
  versions against an independent session engine. The CLI report must match
  offline replay byte for byte.

## Run the session recovery model

From the repository root, run the following command with Bash, Java 11 or
later, curl and GNU coreutils.

```sh
tools/check-tla.sh verification/session-recovery/SessionRecovery.tla
```

The [runner](../tools/check-tla.sh) downloads the TLA+ tools release
`v1.7.4` and checks its SHA-256 digest. For offline use, set `TLA2TOOLS`
to the absolute path of the same JAR. A successful run ends with
`Model checking completed. No error has been found.`
The initial run explored 5,484,183 distinct states and checked all seven invariants.

## What the model checks

[SessionRecovery](session-recovery/SessionRecovery.tla) models a receiver
and an independent sending peer. Messages can be lost before they reach
the ordered stream. A disconnect discards messages in flight.
The [configuration](session-recovery/SessionRecovery.cfg) limits the peer
to four sequence numbers, two probes and two messages in flight.

| Invariant | Check |
| --- | --- |
| `NoSkip` | Each earlier application message was delivered or covered by a gap fill or reset. |
| `ExpectedNotAheadOfPeer` | The expected number never exceeds the next peer number. |
| `DeliveryIsInSequence` | The receiver delivers only the expected message while active and advances by one. |
| `RejectedResetDoesNotJump` | A rejected reset or gap fill cannot cause a sequence jump. |
| `GapIsCurrent` | An open gap still covers the expected number and clears on disconnect. |
| `NoFalseHeartbeatTimeout` | An answered probe cannot time out. |
| `TestRequestEndsOnlyByReply` | Only a matching reply or disconnect can end a pending probe. |

Timers are events. The model does not measure durations. It excludes
reset on Logon, LogoutSent, header validation, outgoing resends and peer
restarts that reuse sequence numbers. The configuration disables deadlock
checks. The result applies only to these bounded model states.

To check that TLC detects an error, use a scratch copy of the module and
configuration. In `ReceiveAhead`, record `"Delivered"` in `evidence'` for
an application message above the gap. Run the same command with the scratch
module path. Expect a counterexample for `DeliveryIsInSequence`.

The scratch check produces a seven-state trace. The model loses application
message 2 and records delivery of message 3 while it expects 2. The Rust
test `receive_recovery_rejects_jumps_across_disconnect_and_reconnect`
reproduces the high message with sequence 5 while expecting 2. It drops
the message and checks the internal counter. The library can report only
the observed gap.

## Origin and implementation checks

The module, configuration and runner are identical in
[FIXTester at b6deb07](https://github.com/breakbadsp/FIXTester/tree/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/verification/session-recovery)
and [FIXSim at 7048468](https://github.com/breakbadsp/fixsim/tree/7048468e8ed07129023d8b61f9a616b9aa896e14/verification/session-recovery).
The Rust session implementations differ. Both projects still run their own
copies. Follow the [consumer migration plan](../docs/design.md#consumer-migration)
before removing either copy.

- The [Rust recovery tests](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs#L842)
  check sequence jumps across reconnects. The [Heartbeat test](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs#L567)
  checks that a reply at sequence 3 can answer a probe while the receiver
  still expects 2. An external observer cannot read this internal counter.
- [Seeded simulation](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-sim/tests/seeds.rs),
  [wire fuzzing](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/tools/fuzz-wire.sh),
  and [QuickFIX/J interoperability tests](https://github.com/breakbadsp/fixsim/blob/7048468e8ed07129023d8b61f9a616b9aa896e14/crates/fixsim-engine/tests/quickfix.rs)
  exercise implementations. [SendDurability](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/verification/send-durability/SendDurability.tla)
  stays in FIXTester because it depends on local storage behavior.

## Check counterparty scenarios and Linux linking

Run `cargo test --locked -p fixreagent --test conformance` for scripted
passes, missing replies, capture gaps and replay. Run `tools/check-hosts.sh`
with both host checkouts for the adapter tests, loopback probes and
seeded FIXSim sessions. These tests check the library against test peers.

Run `tools/check-abi.sh` on Linux with a C compiler and Python 3. It builds
both release libraries and compares two linked clients. It then drives the
shared library from Python.

## Verify the resend calculation

Use Lean 4.19.0 on PATH and run `tools/check-lean.sh`. Lean proves that
subtracting a received range keeps exactly the missing sequence numbers.
The script compares the [Rust calculation](../src/session/ranges.rs) with
the [model](ranges/Ranges.lean) for 2,475 single-range cases with endpoints
0 through 9. This checks the rule used by the observer and the active
resend case. The proof applies to the model. It does not verify the Rust
implementation or a counterparty. Lean is optional at build and run time.
