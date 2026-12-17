---
title: import-fidelity
date: 2026-12-17
status: approved
---

# import-fidelity: Design

## Problem

A request imported from Postman or Bruno is not always the request those tools send.

The Postman import reads only `body.raw`. A `formdata`, `urlencoded` or `graphql` body, and a v1 collection's form body, disappears without a warning.

A text or XML body is imported as a JSON string, and `apic send` always encodes `request` as JSON. `<a/>` goes out as `"<a/>"` in quotes, marked `application/json`.

The OpenAPI example generator stops at a recursive `$ref` and at depth 12, but not at a `$ref` used many times. Ten schemas that each use the next one in four properties ask for over a million values per body, and a few more use all memory. References inside example values grow the same way.

## Goals

1. The Postman import (v1.0.0, v2.0.0 and v2.1.0) maps a form-data body to `multipart` parts with text and file parts, names, values, part content types and descriptions, one part per file when an entry has several, and no disabled entries. Criterion: `convert.rs` tests for each version.
2. The Postman import maps a `graphql` body to a `graphql` body with its query, variables and operation name. Variables that are not a JSON object are left out with a warning, as in the Bruno import. A body with no query is no body. Criterion: `convert.rs` tests.
3. The Postman import maps a `urlencoded` body to a `request` object with one string per field, an array for a repeated field, and a `Content-Type: application/x-www-form-urlencoded` header. `apic send` encodes an object under that header as a form: each value is filled from the variables and then percent-encoded, an array repeats its field, `null` is empty, and a nested value is its JSON text. Criterion: `convert.rs` and `http.rs` tests, and one request sent to a local server.
4. `apic send`, `apic check` and the GUI send a `request` that is a string as its plain text when the contract sets a `Content-Type` that is not JSON. With no `Content-Type`, an empty one or a JSON one (`application/json`, `text/json`, `+json`), the body stays JSON as before. `--dry-run` shows the text or the form the same way, with variable values redacted. Criterion: `http.rs` and `send` tests.
5. A raw body from Postman and a text, XML or SPARQL body from Bruno arrive as the text they hold, unchanged, with the `Content-Type` the source tool adds when the request sets none: `text/plain`, `application/xml`, `text/html`, `application/javascript`, `application/sparql-query`. A body whose header or language says JSON is imported as JSON. When it does not parse, it stays a string and a warning says so. A Postman raw body with neither a language nor a `Content-Type` is JSON when it parses and text otherwise. Criterion: tests in `convert.rs` and `bruno/mod.rs`.
6. A Postman body apic cannot map (`file` or an unknown mode) is left out with a warning, and a body marked `disabled` is left out. Criterion: `convert.rs` test.
7. Building one OpenAPI example from a schema stops after 10,000 steps, a step being one value or one merged `allOf` part. The first use of each part of the spec is free, so only repeated parts count and a schema that repeats nothing is never cut. An example that needs more is built again with less nesting until it fits, so its upper levels stay whole and the deeper parts are `null`. An example value written in the spec is copied whole the first time, and each further copy counts all its values. A `$ref` inside an example value that is followed again past the limit gives `null`. One warning per operation names it. Criterion: `openapi.rs` tests with a schema and with example values that would need millions of values, each finishing within a test run, and the contracts imported from GitHub's REST spec are the same before and after.
8. The Postman export writes what `apic send` sends: a text body as `raw` text, a form body as `urlencoded`. Exporting and importing again gives the same contract. Criterion: `export/mod.rs` test.
9. The OpenAPI import no longer warns about a form or text body that apic now sends as such, and the Swagger 2.0 import of a form body sets its `Content-Type`. Criterion: `openapi.rs` tests.

## Non-goals

- The form-urlencoded and file bodies of a Bruno collection, which still warn.
- Variables in the field names of a form. Object keys are sent as written, as in a JSON body.
- Escaping a literal `$` in imported text. No import does that for any field today.
- A limit over a whole OpenAPI spec. The size grows with the number of bodies in it.
- A new key in the contract format.

## Constraints

- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: no simpler framing. Importing text without changing the send would keep the quotes.

The contract format already has what is needed: `request` takes any JSON value and the contract carries its `Content-Type`. One function in `http.rs` decides from those two how the body goes out: JSON, text or form. `prepare`, `preview` and the Postman export all ask it, so they cannot disagree. Today a string or an object sent under such a header is always JSON with a false label, so no working contract depends on it.

The Postman models keep `body` as loose JSON and one function maps it for every version. A v1 request is first put in the v2 shape. A second shared function turns raw text and its media type into a `request`, and the Bruno import calls it too.

The OpenAPI generator counts the values it makes and refuses to follow more once the limit is spent.

## Alternatives considered

- A `text` body key in the contract format. Explicit, but it changes the format, the template, the editor and both exports for something the `Content-Type` already says.
- Importing a urlencoded body as the string `a=1&b=2`. Less code, but a variable value holding `&`, `+` or `%`, such as a password, would break the form.
- Remembering the example of each `$ref`. It saves time but not size, since the written example still holds every copy.
- Cutting the example at the first value past the limit. Simpler, but the first property takes the whole limit and the later top level properties are lost.

## Testing

Unit tests next to the code, and one end-to-end pass of the built binary: import, dry run and send to a local server that records the bytes, and a comparison of the GitHub spec import between the base commit and this change.

## Open questions

N/A: every question was settled in the decision log.
