---
title: check-and-send-fixes
date: 2026-12-17
status: approved
---

# check-and-send-fixes: Design

## Problem

`apic check` parses a contract but never validates it. A folder run decides by the method alone whether a contract is safe to send, so a gRPC contract marked `GET`, which `apic validate` refuses, is called without `--unsafe`.

A `HEAD` contract whose documented response has an example body always mismatches, because a `HEAD` reply has no body. A `HEAD` reply, or a 204 or 304, that carries `Content-Encoding: gzip` fails `send` and `check` with exit 4, because the empty body is handed to the gzip decoder.

A contract that documents a text response as a JSON string, which is what the Postman and Bruno imports write for one, mismatches with `body is not JSON` even when the server replies with that very text.

A contract file that is not UTF-8 exits 1 from `send`, `check`, `read`, `edit` and a single `export`, while `validate` reports the same file with exit 3 and the exit code table gives 3 to a contract that is not valid.

`apic check` prints paths relative to the project root. COMMAND.md promises paths relative to the working directory, the form `-f` accepts, and `list` and `validate` print that form.

## Goals

1. `apic check` refuses a contract that fails `apic_core::json::validate` before anything is sent. A single check exits 3 with an `invalid` error, a folder or project run reports the contract as an `error` row of kind `invalid` and goes on with the others. Criterion: a CLI test where a gRPC contract marked `GET` makes a folder run without `--unsafe` exit 3 while a listener at its URL receives no connection, and the same for a single check.
2. A `HEAD` contract passes `check` whatever example body it documents, while its status and required headers are still compared. Criterion: CLI tests for a pass and for a missing required header.
3. A reply to `HEAD`, or with status 204 or 304, is read as an empty body whatever its `Content-Encoding`. Criterion: an `http.rs` test for each of the three with `Content-Encoding: gzip`.
4. When the documented example body is a JSON string and the reply's `Content-Type` is not a JSON type, or is absent, `check` accepts a body that is non-empty UTF-8 text, including text that reads as a JSON number or boolean. An empty body, a body that is not UTF-8, and a body that is a JSON object or array are still one difference each. With a JSON `Content-Type` nothing changes. Criterion: unit tests for each case, and a CLI test that passes on `text/plain`.
5. A contract file that is not valid UTF-8, or is past the 5 MiB limit, exits 3 with kind `invalid` from `send`, `check`, `read`, `edit` and a single `export`. A file that cannot be opened stays exit 1. Criterion: a CLI test over those five commands, and a folder `check` that reports the file as an `error` row of kind `invalid`.
6. `apic check` prints each path relative to the working directory, in text and in `--json`. Criterion: a CLI test where the path of `contracts/api/ping.json` is `api/ping.json` in both forms and works as the `-f` argument.

## Non-goals

- Validating in `send`. It sends what it sends at the base commit, and a user names that one contract on purpose.
- Applying the project template's rules in `check`. `validate` owns them.
- Comparing the content of a text body. Only types are compared, as for JSON.
- A 200 reply with `Content-Encoding: gzip` and an empty body. `ureq` removes the length header, so it cannot be told from a cut off reply.
- The paths `apic vars --convert` prints, which cover templates outside the working directory.

## Constraints

- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: no simpler framing, the requirement is already minimal.

`send.rs` gets `read_contract`, which reads a contract file and gives an unreadable encoding or size the `invalid` kind. `load_contract`, `read`, `edit` and `vars --convert` use it, so the rule lives in one place.

`check` loads through its own step: read, validate with `apic_core::json::validate`, then parse. The method check after it can then trust that a gRPC contract is a `POST`.

`check` strips the working directory from each path, as `validate` does.

For a `HEAD` contract `check_one` drops the documented example bodies before comparing, since a response with no example already accepts any body. `http::execute` returns an empty body for replies that HTTP defines as having none.

`against` learns the text case from the example and the reply's `Content-Type`.

## Alternatives considered

- Validate inside `load_contract`, shared with `send` and `export`. One call fewer, and `send` would start refusing contracts it sends today.
- Treat every gRPC contract as unsafe whatever its method. It closes the reported hole only, and `check` would still send other contracts that `validate` refuses.
- Accept any body when the example is a string. Smaller, and a server that replies with nothing or with a JSON error object would pass.

## Testing

Unit tests in `check.rs` and `http.rs`, CLI tests in `tests/cli.rs` against local servers.

## Open questions

N/A: every question was settled in the decision log.
