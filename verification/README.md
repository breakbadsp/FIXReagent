# Verification index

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

## Origin and implementation checks

The module, configuration and runner are identical in
[FIXTester at b6deb07](https://github.com/breakbadsp/FIXTester/tree/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/verification/session-recovery)
and [FIXSim at 7048468](https://github.com/breakbadsp/fixsim/tree/7048468e8ed07129023d8b61f9a616b9aa896e14/verification/session-recovery).
The Rust session implementations differ. Both projects still run their own
copies. Decide how to pin a FIXReagent revision before removing either copy.

- The [Rust recovery tests](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs#L842)
  check sequence jumps across reconnects. The [Heartbeat test](https://github.com/breakbadsp/FIXTester/blob/b6deb07d33348d1b5ce25f5f6afaa37d4c58a426/crates/fix-session/tests/session.rs#L567)
  checks that a reply at sequence 3 can answer a probe while the receiver
  still expects 2. An external observer cannot read this internal counter.
- [Seeded simulation, wire fuzzing and QuickFIX/J tests](../docs/requirements.md#r1-make-the-existing-checks-easy-to-review-and-reproduce)
  exercise implementations. The SQLite send durability model stays in
  FIXTester because it depends on local storage behavior.
