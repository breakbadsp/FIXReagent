# FIXReagent

Use the Rust or C API to validate FIX 4.2, 4.3 and 4.4 messages, compare
field occurrences and analyze recorded sessions. It embeds the three
standard dictionaries. It needs no FIX engine, database or connection.

## Try it

Use a Rust toolchain with edition 2024 support. Run from the checkout.

```sh
cargo test --workspace --locked
printf '35=D|54=Z|38=ABC|' | cargo run --locked -- validate --delimiter '|' -
```

The example returns exit code 1. It reports an invalid Side and a nonnumeric
OrderQty. Text logs cannot establish a wire checksum. Use `--json` to see
every finding, including checks with insufficient evidence.

```sh
cargo run -- --fix 4.2 validate order.fix
cargo run -- --dictionary broker.xml --json validate order.fix
cargo run -- compare first.fix second.fix --ignore 9,10,34,52
cargo run -- --json replay run.jsonl
cargo run -- catalogue
cargo run -- --json coverage run.jsonl
```

Each input file contains one wire frame unless you select a literal text
delimiter. The default version is 4.4. Replay needs the version and profile
used for capture. Exit code 0 indicates success or an observation, 1 a
violation or difference, and 2 an inconclusive result or tool error.

## Use the library

Run `cargo doc -p fixreagent --no-deps --open` for the API and a runnable
example. See the [client examples](docs/design.md#rust-library-contract)
for comparison and incremental analysis. The optional [FIXTester adapter](adapters/fixtester/src/lib.rs)
and [FIXSim adapter](adapters/fixsim/src/lib.rs) build separately.

## Test a counterparty

Run the [Rust example](examples/counterparty.rs) without a network connection.

```sh
cargo run -p fixreagent --example counterparty
```

The example peer accepts Logon and ignores TestRequest. The example succeeds
when it detects the missing reply. Use `Recording::coverage` on a saved
recording to run the same checks. The report includes the event IDs for each
result. `Skipped` means the recording did not exercise the case.

Use `Profile::plan` for a fresh initiator session. Set `PlanOptions::new`
with your CompIDs and current UTC time in milliseconds. Use a separate test
connection for each plan. Keep the options fixed for that run.

1. Start with `plan.recording()`. Call `plan.next(&profile, &recording)`.
2. For `Send`, write the exact bytes. Set the message flow to `Sent` only
   after a complete write. Call `recording.push_message(elapsed_ms, message)`.
   Stop on a failed or partial write.
3. For `Wait`, append each reply with `Flow::Received`. If the deadline
   expires, set `recording.header.end_ms` to the elapsed time. Record any
   break in capture as a gap. Call `next` after each update.
4. For `Done`, stop and save the recording. The host owns the socket and clock.

`coverage.missing(false)` lists unobserved or inconclusive active cases.
The library never sends traffic. Select `isolated = true` only for an
authorized test session that can tolerate invalid frames and sequence changes.
The [design notes](docs/design.md#counterparty-testing) describe the limits.

## Link from C

```sh
cargo build --locked --release -p fixreagent-ffi
cc -Iffi/include ffi/examples/check.c target/release/libfixreagent.a -ldl -lpthread -lm -o check-static
cc -Iffi/include ffi/examples/check.c -Ltarget/release -lfixreagent -o check-shared
./check-static
LD_LIBRARY_PATH=target/release ./check-shared
```

Use the [header](ffi/include/fixreagent.h) with either library.
`fixreagent_validate` accepts raw wire bytes. `fixreagent_run` accepts
a UTF-8 JSON request. Read the [C interface guide](ffi/README.md) for
request formats and memory ownership.

## Run a controlled session test

This command previews the traffic without opening a connection.

```sh
cargo run -- probe 127.0.0.1:9876 --local CLIENT --peer BROKER
```

For an authorized, isolated test session, add `--execute --record run.jsonl`.
Use `--accept` to listen at the given address. Both roles assume a fresh
session starting at sequence 1. The runner uses plain TCP. It sends Logon
and one TestRequest, then closes the connection after the observation.
The certificate covers only these cases. Use test credentials and protect
the recording. Base64 preserves the original bytes, including secrets.

- [Design decisions and limits](docs/design.md)
- [Scope and acceptance criteria](docs/requirements.md)
- [Checks and model bounds](verification/README.md)
