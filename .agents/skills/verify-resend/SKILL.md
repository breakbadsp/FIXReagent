---
name: verify-resend
description: Verify the missing sequence ranges after a replay or GapFill.
---
Run `tools/check-lean.sh` from the root with Lean 4.19.0 and Rust 2024.
A lost remainder can give a false pass for an incomplete resend.

The proof in `verification/ranges/Ranges.lean` covers membership after
subtracting one ordered half-open interval for all natural numbers.
The script compares the Rust output for one nonempty range with endpoints
0 through 9 and every ordered removal in that domain. The first four
columns are the original start, original end, removal start and removal end.
Check the first difference against the original recording or a small test.
Fix a mismatch in the code or the model before you change the expected result.

Scope at base `1957142` plus the local implementation is
`src/session/ranges.rs::remaining`. Its callers are the session history
and the counterparty resend check. The proof excludes event ordering,
parsing, and peer behavior. Check both callers when changing interval
semantics. Update the base only after reviewing the model and rerunning
the command at the new commit.
