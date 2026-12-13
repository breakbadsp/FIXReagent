# FIXReagent design decisions

## Delivery phases

Each phase builds on the same independent library. The
[requirements](requirements.md) define how to verify each phase.

| Phase | Deliverable | Evidence for release |
| --- | --- | --- |
| 1 | Standalone Rust library | An independent client validates, compares and replays messages for all three versions. |
| 2 | Session recovery checks and command-line replay | A saved recording reproduces the library findings and a versioned report. |
| 3 | Passive integration | FIXTester checks saved and incoming traffic without changing the session. FIXSim can select its own suite revision. |
| 4 | Active tests and certification | A controlled run and offline replay produce the same verdict for a named suite. |

## Implementation decisions for review

- Keep one library and a separate CLI in the Rust workspace. Keep the
  optional host adapters outside the workspace. This lets a clean checkout
  build without either host. The adapters do not install UI controls.
- Embed generated JSON and parse it once on first use. This keeps the
  definitions inspectable and lets the standard and imported dictionaries
  share a representation. The digest covers the effective definitions.
- Preserve field order in a vector. Use byte ranges for highlighting.
  Report unreadable spans instead of guessing how to repair a payload.
  The decoder accepts one message. Callers split streams and log files.
- Use the same analyzer for batch and incremental input. Store IDs and
  failure summaries for Reject correlation. Memory grows with a recording.
  End a recording at a real observation boundary. This version does not
  evict history or persist sessions across process restarts.
- Use explicit rules for the conditional checks in the requirements.
  Dictionary coverage does not imply complete coverage of the prose in
  every FIX specification. The observer cannot verify internal delivery.
- Keep the first active suite small. It needs no order privileges, reset
  or custom credentials. It does not implement TLS or ongoing sessions.

The library owns analysis. Callers own capture, transport, storage and
display. Host tools can exercise order workflows and generate load.
Keep these separate from message validation.

## Dictionary source and representation

Use the [FIX Unified Repository](https://fixtrading.org/fix-repository/)
as the common input for all three versions. The publisher lists Apache 2.0
for the current download. Keep the source revision, checksum and notices
with the generated definitions. Check discrepancies against the
[FIX 4.2 and 4.4 specifications](https://fixtrading.org/standards/fix-protocol/)
and the [FIX 4.3 archive](https://fixtrading.org/legacy-fix-specifications/).

Use `fix_repository_2010_edition_20200402/Unified/FixRepository.xml`.
The ZIP has SHA-256 `54c498a82cb40962fdbd25cd74f0594af0a296aa80daa45f0285c2cacbde55f7`.
The same ZIP contains a [known error in the separate FIX 4.3 field file](https://forum.fixtrading.org/t/errata-in-repository-2010-edition-fix-4-3/15031).
That file declares FIX 4.2 and omits PartyIDSource(447). The unified XML
includes tag 447 in FIX 4.3.

Generate one read-only dictionary per version before distribution. Callers
can then select a version without loading XML or installing another engine.
Keep two questions separate.

- **What does this tag mean?** Look up its name, type and enumeration
  values in the selected version. For example, tag 22 is IDSource in FIX
  4.2 and SecurityIDSource in FIX 4.3 and 4.4.
- **Where can this field occur?** Look up the message by MsgType(35).
  Keep its ordered fields, components and nested groups with their local
  requirements. A field can be mandatory inside an optional component.

Check references and length/data pairs before publishing a dictionary.
For example, the unified FIX 4.3 entry for RawDataLength(95) omits the
link to RawData(96). Verify such pairs against the specification and
record each correction with its source. Keep these corrections separate
from venue changes.

### Venue profiles and QuickFIX XML

Let callers import a broker's QuickFIX XML dictionary at runtime without
converting it first. Validate the definitions and references on import.
Return a read-only venue profile or an import error. A failed import leaves
all existing profiles unchanged.

A profile can define custom fields, enumeration values, messages, groups
and field requirements. Only callers that select the profile use its rules.
Two connections can use different profiles for the same FIX version.
Both retain access to the unchanged built-in dictionary.

Treat a full QuickFIX XML file as the selected venue dictionary. Do not
silently add omitted messages from the standard. For a small change, let
the caller derive a profile from a built-in dictionary. Reject conflicting
definitions, unresolved references, cycles and version mismatches at import.
Disable external XML resources. Identify the profile by version and content
digest so a file replacement cannot silently change a replay.

## Start with one rejected order

Suppose FIXTester records a NewOrderSingle with MsgSeqNum(34) equal to 1042.
The message contains `54=Z` and `38=ABC`. All other fields are valid. A
session Reject in the opposite direction cites an invalid value for tag 54
in message 1042.

1. A caller supplies only the order bytes and the FIX profile. It gets two
   findings, one for Side and one for OrderQty. Each points to the original
   field so the caller can highlight it.
2. A caller supplies a corrected order for comparison. It can see both
   corrections even if it ignores sequence numbers and timestamps.
3. A caller supplies the conversation. It can see which finding explains
   the Reject and which error the peer did not mention. If the recording
   starts at the Reject, the library cannot verify the peer's reason.

This example tests an important boundary. The library must find both
errors even if the engine discards the order or stops at the first error.

## Message decoding and damaged input

Accept one message per call. Record input format and capture completeness
separately. A complete capture can contain a malformed message.

- **Wire input.** Read the original bytes with SOH as the delimiter.
  Check BodyLength(9) and CheckSum(10) against the supplied bytes when
  the capture is complete and the relevant boundaries are known.
- **Text input.** The caller selects a literal pipe, the two characters
  `^A`, or another nonempty delimiter. Match the whole delimiter.
  Never guess the format or rewrite the input. Report findings about the
  visible fields. Mark wire length and checksum checks inconclusive because
  a log can change bytes. Stop at ambiguous binary data.

Accept complete, truncated and unknown capture status. For a fragment,
check visible values. Do not infer missing headers, trailers or fields
from an incomplete scope. A log adapter must mark any known masked or
omitted values as unavailable. The library cannot detect all edits to a log.

Keep the bytes and an ordered list of field occurrences. Record the start
and end of each field and value as byte offsets from the start of the
message. Count from zero and exclude the end offset. Keep malformed spans
so a caller can highlight them. A map keyed by tag would hide earlier
occurrences.

### When can decoding continue?

In these wire examples, `|` represents one SOH byte.

- `54=Z|38=ABC|54=1|` has three readable fields. Preserve both occurrences
  of Side. Validation can report the invalid values and the duplicate
  when both occurrences belong to the same scope.
- `95=6|96=A|54=Z|` has two fields. The six bytes of RawData(96) include
  the first SOH after `A`. Reporting an invalid Side here would be a
  false finding. Use the dictionary's length and data pairs as specified
  by the [FIX data type rules](https://www.onixs.biz/fix-dictionary/4.4/index.html).
- If a capture ends at `95=6|96=A|`, retain the available bytes. A truncated
  capture cannot establish that the sender supplied too few bytes. A known
  complete message with this ending violates the declared length.

Continue while field boundaries are clear. If a data length is unusable,
mark the uncertain byte range and stop extracting fields from it. Do not
scan the payload for text that looks like the next tag. Independent checks
on the original bytes can still run when their boundaries are known.

### What can validation conclude?

The validator assigns each occurrence to its message or repeating group
entry. For example, a repeated PartyID(448) in two different entries is
valid. For a missing required field, identify its enclosing scope and
expected tag. There is no byte range for an absent field. If an unreadable
region could contain the field, the presence check is inconclusive.

## Validation and findings

Use dictionary definitions for field and message structure. Write
conditional and conversation checks as named Rust rules. Keep a stable
rule ID, source reference, applicable versions, evidence requirements and
test cases with each rule. Label FIX rules, venue requirements and local
policies separately. A selected venue override must identify what changed.

A check can pass, fail or be inconclusive. Report skipped and unsupported
checks separately. A local test error gives no peer verdict. Keep sequence
observations and comparison differences separate from violations.

Each finding carries the rule ID, outcome, expected and observed evidence,
event references and a field path when applicable. For example,
`453[2]/448` identifies PartyID in the second NoPartyIDs entry. Count
entries from one. Include the original byte range for each occurrence.
Return findings in event order, then field position and rule ID. Keep
human-readable explanations separate so tools can use the same result.

Run all independent checks. If the type is invalid, skip dependent value
checks on that occurrence. An unreadable field must not hide a checksum
failure. Return invalid profiles and inconsistent recording metadata as
caller errors. A malformed FIX message still yields an analysis result.

## Message comparison

Compare the original value bytes by default. This exposes changes such as
`1.0` to `1.00`. Match fields by tag and occurrence within each scope.
Compare relative order among matched fields so an insertion does not
make every later field appear to move. Ignore no tags by default. Apply
an explicit ignore list only to comparison.

Match group entries by position unless the caller selects key fields for
that group. Use keys only when present and unique on both sides. For
`[A, B]` versus `[B, A]` with a changed value in B, a unique key lets
the caller see the reorder and the change in B. If a key is missing or
duplicated, report ambiguous alignment and label the comparison positional.
Never infer identity from position. Mark differences in unreadable regions
inconclusive.

## Conversation evidence

Analyze an ordered stream of events. Give each event a stable ID, session
ID, connection ID and elapsed time from the start of the recording. Keep
input order for ties. Use a separate UTC capture time only for clock
deviation checks. Reject decreasing elapsed time instead of sorting events.

Record connection open and close, received messages, send attempts and
their results, gaps in capture and the observation end. Associate a send
result with its attempt. Record direction, input format, capture status
and bytes for each message. Preserve unknown direction explicitly.
The caller can advance observation time during silence.

- **TestRequest.** Start the profile deadline at completed write. Match
  a valid Heartbeat by session, connection, opposite direction and exact
  TestReqID. Process replies at the deadline before expiry. A wrong ID
  leaves the request pending. A matching reply above a sequence gap still
  answers the request.
- **Missing evidence.** A failed local send is a test error. A partial
  or unconfirmed write cannot establish a peer timeout. Silence fails
  only with continuous observation through the deadline. An early close,
  missing direction, capture gap or ambiguous reused ID makes an unresolved
  check inconclusive. Reconnecting never transfers a pending request.
- **Sequence observations.** Track each direction separately. Start with
  the first observed number when capture begins mid-session. After capture
  loss, use the next readable sequence number as a new observation baseline.
  Keep the lost interval unresolved. Never infer a reset from reconnect.
- **Reject.** Locate the opposite-direction message in the same session
  and sequence history. Separate histories at confirmed resets. Check
  available reference fields and compare the stated reason with the
  original findings. If the history cannot identify a unique message,
  return inconclusive. Report an unsupported reason separately.

Batch replay feeds the same incremental analyzer and ends with the same
observation boundary. Retain pending checks and references to earlier
findings. Let the caller retain raw traffic. A capture gap invalidates the
earlier sequence baseline.

## Rust library contract

Ship one Rust crate, `fixreagent`, with built-in dictionaries. Both intended
consumers use Rust. They can link it directly without a service or a second
process. The crate has no dependency on either engine. Keep dictionary
generation outside the runtime library.

The following calls use the public interface. The caller supplies
the inputs, comparison options, events and observation end. The last two
examples show alternative ways to analyze the same events.

```rust
let profile = Profile::standard(Version::Fix44);
let original = profile.validate(Input::wire(order));
let corrected = profile.validate(Input::wire(correction));
let differences = compare(&original, &corrected, &options);

let replay = profile.analyze(events.iter(), end)?;
let mut live = profile.analyzer();
for event in &events {
    live.push(event)?;
}
let observed = live.finish(end)?;
```

Use separate types for version, connection ID and event ID. Sequence numbers must fit in a positive 32-bit unsigned integer.
A wire input represents one complete frame by default. Require explicit
status for fragments and text. Message views borrow the caller's bytes.
Conversation findings own their evidence references and remain usable after
the input buffer is released. Profiles are immutable and shareable.
Each analyzer owns its session state. A caller can inspect new findings
after each event. Finalize pending checks only when evidence permits.

## Integration and operation

### Phase 2. Recovery and replay

Extend the observer to cover Logon, Heartbeat, Logout, reconnect, resend,
gap fill and sequence reset. Record missing ranges per direction. Close a
range only with observed replay or a valid gap fill or reset that covers
it. Link cases to the [model invariants](../verification/README.md) where
applicable. Keep assertions about internal delivery in the engine tests.

Provide a separate command-line client for validation, comparison and
replay. Use versioned JSON Lines for event exchange. Encode original bytes
as Base64. Keep recordings private. Produce a readable summary and a JSON
report from the same findings. Include revision identifiers and references
in the report. Omit raw frames and credentials. Replaying a recording
requires the matching profile and dictionary revisions.

### Phase 3. Passive integration

The FIXTester adapter reads history pages in chronological order. Poll on
a worker for incoming traffic. If the last row disappears, emit a gap.
The stored UTC timestamp precedes write completion. A timely match can
answer a probe, but silence cannot establish a timeout from that timestamp.
Use one history reader per connection. Historical exports alone cannot
recover every reconnect or clock change. The FIXSim adapter takes the
session clock and a caller-supplied transfer result at the transport boundary.

The host tests use sibling checkouts. For a release, move the dependency
selection into each host manifest. Pin the crate and shared verification
assets to an immutable FIXReagent revision in each consumer. Record that revision in reports. Each consumer
can upgrade independently. Retire a local model copy only after the same
checks pass with the pinned shared model.

### Phase 4. Active checks and certification

The CLI owns connection control for `fixreagent/probe/1`. The runner selects a named
scenario, checks its preconditions, previews traffic and records the run.
The runner has no disruptive scenarios. On abort, stop sending
and close the observation. Use the same analyzer for live results and replay.

Issue a passing report only under the [conformance criteria](requirements.md#conformance-report).
An interrupted run or a missing required case cannot pass. Limit every
claim to the selected profile, suite, target and recorded observation.

## Counterparty testing

Keep the standard rules and test plans in the library. FIXTester and other
hosts can supply evidence without implementing the FIX rules again. The C
boundary uses owned JSON results so callers need no Rust allocation or
layout knowledge. Only the FFI crate handles raw pointers.

The [catalogue](../src/conformance/mod.rs) defines 16 scenarios. The
session numbers point to the [FIX session test cases](https://www.fixtrading.org/wp-content/uploads/download-manager-files/FIX_Session_Testcases_June_2020.pdf).
Use the selected dictionary for field checks. For FIX 4.3 use the
[legacy specification](https://fixtrading.org/legacy-fix-specifications/).
The numbers identify related tests. Coverage does not certify a complete
session test group or the full FIX standard.

- `replay` reports local and peer diagnostics. `coverage` scores the peer.
  A deliberately malformed local frame can trigger a negative test.
  It cannot by itself fail the peer. An observed failure takes priority
  over an earlier pass. Incomplete observations take priority over passes.
  Absence of a case gives no credit.
- The active plans assume an established transport and a fresh initiator
  session at sequence 1. Use a current timestamp. Plans reuse that time
  for their short exchange. There is no credential negotiation or order
  submission. The CLI probe still certifies only its original two cases.
- The reply deadline is local policy. A continuous capture through the
  deadline is necessary to fail a silent peer. The damaged-frame cases
  send a valid follow-up and check for a ResendRequest. The resend case
  checks finite ranges. These checks cannot prove internal message delivery.
- Order checks use the [FIX order state matrices](https://www.fixtrading.org/wp-content/uploads/download-manager-files/Order-State-Changes.pdf).
  They cover simple new, partial and filled reports by OrderID on one
  connection. They use exact nonnegative quantities with a whole part
  that fits in a u64 and up to 18 decimal places. Corrections, replacements
  and other states end the comparison. No trading-day history is inferred.
- Use `covering_rows` with a table of legal inputs. Each allowed pair or
  triple occurs in a selected row. This does not enumerate all sequences.
  Use `Profile::mutate` to change one scalar or framing value. Revalidate
  the result because one field edit can affect several conditional rules.
- Use `Plan::simulate` to control reply delivery on a virtual clock. A
  repeatable run needs the same options, seed and deterministic peer.
  Remote systems control their own timing. Save actual events for replay.
  `Coverage::differences` compares aggregate scenario verdicts across peers
  or equivalent variations. A difference needs investigation. Two equal
  failures still indicate failures.
- `reduce_failure` removes single events until no further deletion preserves
  the selected failure and its evidence. Use it offline on small traces.
  A reduced trace can omit setup and cannot serve as a live test script.
