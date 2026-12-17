---
title: harden-sending
date: 2026-12-17
status: approved
---

# harden-sending: Design

## Problem

A redirect to another host carries every contract header except `Authorization` and `Cookie`, so a key in `X-Api-Key` goes to a server the contract never named.

A WebSocket server can send messages for the whole listening window and a gRPC server can stream replies until the call times out. apic keeps all of it in memory with no limit, while an HTTP body stops at 50 MiB.

A gRPC contract whose filled URL has the wrong scheme is refused with an error that prints the filled URL, so a variable's value ends up in a terminal or a CI log.

A WebSocket send connects only to the first address a host name resolves to. `localhost` often resolves to `::1` first, so a server on `127.0.0.1` is reported as unreachable. `ws://[::1]` fails to resolve because the brackets are kept.

`apic send --timeout 18446744073709551615` panics, since the deadline does not fit the clock type.

## Goals

1. A redirect to another origin sends none of the contract's headers, and none on later hops either, even when a later hop returns to the first host. Another origin is another host, port or scheme, except `http` on port 80 to `https` on port 443 of the same host. Criterion: `http.rs` tests with two local servers where the second one receives neither `X-Api-Key` nor any other contract header, a test for a chain that returns to the first server, and a unit test of the origin rule.
2. Redirects within one origin behave as they do at the base commit: `Authorization` and `Cookie` are dropped, other headers are kept, a 301, 302 or 303 turns any method but GET and HEAD into GET with no body, a 307 or 308 to a POST, PUT, PATCH or DELETE is an error, the sixth redirect is an error, and `--timeout` covers the whole chain. Criterion: `http.rs` tests for each.
3. A relative `Location` resolves against the URL that sent it, for a path from the root, a path relative to the folder, `..`, `//host/x` and `?query`. Criterion: a table test.
4. A WebSocket session or gRPC call whose replies pass 50 MiB in total stops with an error that names the limit, exit 4. Each message counts 256 bytes more than its content, so a flood of empty messages is stopped too. Criterion: a WebSocket test and a gRPC test with a server that sends past the limit, and a unit test for empty messages.
5. No error about a gRPC URL holds a variable's value. Criterion: a `grpc.rs` test with a secret in a URL with a wrong scheme, where the error shows the contract's own URL text.
6. A WebSocket send tries every resolved address in order within the connect timeout, and an address that never answers leaves time for the ones after it. `ws://[::1]:port` connects. Criterion: tests with a closed address first, an unroutable address first, and an IPv6 listener.
7. `--timeout` on `send` and `check` above 4294967295 seconds is a usage error, exit 1, and a contract's `timeout_ms` above the same length is refused before connecting, exit 1, by `--dry-run` too. Nothing panics. Criterion: CLI tests with `18446744073709551615` for both flags and for a WebSocket and a gRPC contract.

## Non-goals

- Keeping `Authorization` on a redirect within one origin.
- Errors that quote a filled gRPC message which does not fit the `.proto`. They are not URL errors.
- Hiding the host and port in connection errors. `--dry-run` shows them as the target on purpose.
- Trying gRPC addresses with a split timeout. The gRPC client already tries each address.
- Limiting the time a DNS lookup takes.
- Following a redirect whose reply ends before its headers do. `ureq` accepts such a reply only when it follows redirects itself, and a cut off reply may hold a cut off `Location`. It is a connection error.

## Constraints

- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: no simpler framing, the requirement is already minimal.

`http::execute` sends with `max_redirects(0)` and follows `Location` itself, since `ureq` offers no step between two hops where headers could be removed. Each hop gets the time left of the timeout. A 3xx reply without a `Location` is returned as a reply, like any other status.

`http.rs` holds the shared limit and one function that counts a message against it. `ws::run` counts each received message, and `grpc` checks the bytes as they arrive and each message as it is split off.

`grpc::endpoint` quotes `contract.url`, as the HTTP and WebSocket checks do.

`ws.rs` gets a `connect` function that walks the resolved addresses, giving each an equal share of the time left.

`--timeout` becomes a `u32`, so clap refuses a larger number. One function in `http.rs` turns `timeout_ms` into a `Duration` and refuses one past `u32::MAX` seconds. The WebSocket and gRPC `prepare` functions and the dry run use it.

## Alternatives considered

- Set `max_redirects(0)` and return the 3xx reply, following nothing. Smaller, and it breaks every contract that relies on a redirect today.
- Follow redirects in `ureq` and refuse a hop to another host through a custom resolver. The resolver API is marked unversioned, and a legitimate redirect to another host would fail.
- End a WebSocket session quietly at the limit. The output would look complete.

## Testing

Unit tests in `http.rs`, `ws.rs` and `grpc.rs` against local servers, and CLI tests in `tests/cli.rs`.

## Open questions

N/A: every question was settled in the decision log.
