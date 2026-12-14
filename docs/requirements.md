# FIXReagent scope and certification limits

Delivered requirements are verified by the test suite and [verification index](../verification/README.md).

## Open release criteria

- [ ] Run FIXSim with its original pinned revision after a FIXTester upgrade.
- [ ] Upgrade one consumer and reproduce the other consumer's pinned run.

## What can we certify?

| Question | Evidence | Limit |
| --- | --- | --- |
| Does a model preserve an invariant? | TLC explores the states of a TLA+ model under a specified configuration. | Applies only to that model, its assumptions, and its bounds. |
| Does an engine implement the rule? | An engine test replays a path and checks internal state and outputs. | Covers only the paths and build tested. |
| Did a peer conform? | A checker compares observed messages with a specified rule; a live test also controls inputs. | Covers only observable behavior in this run. |

To **certify** a run, issue a reproducible conformance report for a named profile and test suite. A pass makes no claim about untested behavior, internal state, or third-party accreditation.

## Integration constraints

- Keep `SendDurability.tla` in FIXTester because an external peer cannot observe its SQLite transactions.
- FIXTester's raw history export alone cannot establish elapsed time, connection boundaries, send status, capture gaps, and observation end time; passive adapters must supply these fields explicitly.
