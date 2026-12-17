---
title: edit-fidelity
date: 2026-12-17
status: approved
---

# edit-fidelity: Design

## Problem

`apic edit` parses a contract into typed fields and writes those fields back. A key apic does not know, such as `"owner"` on the contract or `"description"` on a header, is gone after any edit. Bodies pass through `serde_json::Value`, which holds numbers as 64-bit values, so `12345678901234567890123` in a body is written back as `1.2345678901234568e22` and `1.50` as `1.5`. The GUI saves through the same model and loses the same data.

`apic validate` reports a header of the project template as missing from a contract even when the template marks it `"required": false`. The built-in template marks `Authorization` that way, so every contract without it fails.

## Goals

1. Editing keeps every unknown key at each level apic models as an object: the contract, each header, query parameter, multipart part and response, the headers and parts of a response, and the `graphql`, `websocket`, WebSocket message and `grpc` objects. Criterion: a `model.rs` test loads a contract with an unknown key at each of those levels, saves it, and finds each key with its value in the same object. A CLI test runs `apic edit` with `--name` and finds an unknown root key and an unknown header key in the file.
2. Editing keeps every number in a body or an unknown value as written. Criterion: a `model.rs` test round-trips `12345678901234567890123`, `1.50` and `1e3` in `request`, a response `schema`, `graphql.variables`, a JSON WebSocket message, a gRPC message and an unknown key, and a CLI test does it for `request` through `apic edit`, and for a message given with `--grpc-message`.
3. An unknown key goes with the entry that holds it. Criterion: a test deletes the first of two headers that each hold an unknown key, and only the second one's key is in the saved text.
4. The GUI keeps the same data when it opens and saves a contract or a template. Criterion: a test in `files.rs` loads and saves a contract with an unknown key and a large integer, and loads a template with an unknown key.
5. `apic validate` does not report a template header marked `"required": false`. A template header marked `true`, or with no `required` key, is still reported. Criterion: `template.rs` tests for the three cases, and a CLI test where a contract with no `Authorization` header passes under the built-in template and one with no `Content-Type` exits 3.

## Non-goals

- Keeping the key order, the whitespace or the empty optional fields of the file. An edit writes known fields in apic's order, then the unknown ones.
- Query parameters and responses a template declares: they stay enforced whatever `required` says.
- Unknown keys of a template in a contract made by `apic create`.
- Large integers in a template, in `apic read`, in what `apic send` sends, and in the GUI field diff.
- Showing unknown keys in the GUI.

## Constraints

- No new dependency. Turning on the `raw_value` feature of `serde_json`, which is already a dependency, is allowed.
- A contract with no unknown key and only ordinary numbers is written with the bytes it was written with before. Every file under `example/` covers it.
- Body text is the file's own text, so a string escape such as `\u00e9` and a repeated key in a body also stay as written. The line above is about a body with neither.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: no simpler framing, the requirement is already minimal.

`EditModel` already keeps bodies as text. `EditModel::from_json(text)` validates and parses as today, then reads the same text a second time as raw JSON, where each value is a slice of the file. It fills the body buffers from those slices through `json::pretty_json`, which changes whitespace only, and puts the members whose name apic does not know in a new `extra` field, a list of name and raw text, on each edited object. Arrays line up by position because the model was just parsed from the same text.

`to_json` assembles the contract as text from quoted strings, checked body buffers and the `extra` members, and runs `pretty_json` over it. No body passes through a `Value` on the way out, except to check that it is valid JSON.

`apic edit`, the GUI contract loader and the GUI template loader call `from_json`.

`check_headers` skips a template header whose `required` is `false`.

## Alternatives considered

- The `arbitrary_precision` feature of `serde_json` with a flattened map on every contract struct. One line keeps the numbers, but the feature changes how numbers deserialize for the whole workspace: the YAML export writes each number as a map, and `prost-reflect` refuses `1.50`.
- Patch the original text, replacing only what a flag names. It keeps the order too, but the GUI edits the whole model, so it would need a second save path.

## Testing

Unit tests in `edit/model.rs`, `template.rs` and the GUI's `files.rs`, CLI tests in `tests/cli.rs`, and a byte comparison of every example contract after an edit against a build of the base commit.

## Open questions

N/A: every question was settled in the decision log.
