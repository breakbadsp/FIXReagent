# C interface, ABI 1

Include [fixreagent.h](include/fixreagent.h). Check that
`fixreagent_abi() == FIXREAGENT_ABI` before use. Both entry points take
a byte count. Exclude the terminating zero of a C string. Keep the input
readable during the call. Each call returns a new UTF-8 JSON string.
Check for null. Read the `ok` value or the `error` string. Call
`fixreagent_free` once with the original pointer. A FIX failure is a
valid result inside `ok`.

For a complete wire frame, call `fixreagent_validate(44, bytes, length)`.
Use 42 or 43 for the other versions. For other operations, call
`fixreagent_run` as in the [C example](examples/check.c).

```json
{
  "op": "plan",
  "version": "FIX.4.4",
  "scenario": "test_request",
  "options": {"local": "A", "peer": "B", "utc_ms": 1797156000000, "seed": 47}
}
```

Use the current UTC time at the start of a live test. Keep the request and
pass the returned `recording` back on each call. Read `next.action` for
`send`, `wait` or `done`. Store the exact wire bytes in Base64. After
a complete send, change the returned message flow to `Sent`. Append the
event to `recording.events` and update `recording.header.end_ms`. Use
`Received` for replies. See the [working client](../tools/check-abi.py).

Every request needs `version` and `op`. Supply a full QuickFIX XML string
in `dictionary` for a venue profile. A recording is a JSON object with
`header` and `events`. To use a JSON Lines file, parse the first line as
the header and the remaining lines as events.

| Operation | Additional keys |
| --- | --- |
| `catalogue` | None. Returns the profile digest and scenario IDs. |
| `validate` | `message` with `bytes`, `flow` and `capture`. For a full wire frame set `capture` to `Complete`. For a text log set `delimiter` and use `Unknown` for uncertain capture. |
| `compare` | `left` and `right` messages, optional `ignore` array of tag numbers |
| `replay` | `recording` for diagnostics in both directions |
| `coverage` | `recording`, optional `isolated` to include disruptive tests in suggestions |
| `plan` | `scenario`, `options`, optional `recording`. Options also accept `heartbeat_secs`, `reply_ms` and `isolated`. |
| `simulate` | `scenario`, `options`, delay `seed`, `max_delay_ms` and `replies` with one array of received messages per send. Use an empty array for silence. |
| `mutate` | `message` and `edit`. Choose `kind` from `bad_length`, `bad_checksum`, `remove`, `duplicate` or `replace`. Field edits need `tag`. Replacement also needs a string `value`. |
| `covering_rows` | `rows` of allowed integer combinations, `strength` of 2 or 3 and `seed`. Returns zero-based row indices. |
| `differences` | `left` and `right` recordings with the same profile and deadline |
| `reduce` | `recording` and a failed `scenario` |
