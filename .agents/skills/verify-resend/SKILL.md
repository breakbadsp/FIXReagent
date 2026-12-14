---
name: verify-resend
description: Verify the missing sequence ranges after a replay or GapFill.
---
Run `tools/check-lean.sh` from the repository root with Lean 4.19.0.
A lost remainder can give a false pass for an incomplete resend.

Scope at base `1957142` plus the local implementation is `src/session/ranges.rs::remaining`.
The proof excludes event ordering, parsing, and peer behavior.
Check all callers when changing interval semantics.
Fix any mismatch in code or model before changing expected output.
Update the base only after reviewing `verification/ranges/Ranges.lean` and rerunning `tools/check-lean.sh` at the new commit.
