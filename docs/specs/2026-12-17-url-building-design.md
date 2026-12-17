---
title: url-building
date: 2026-12-17
status: approved
---

# url-building: Design

## Problem

apic encodes every query entry when it sends. `apic create`/`edit` with a URL and the Postman and Bruno imports split a URL that is already encoded and store its text as it is, so `?q=a%20b` goes out as `q=a%2520b`.

A filled `{name}` path param is written into the URL as it is. A value with `/`, `?`, `#` or a space changes the path, adds a query or makes the URL invalid.

`{user-id}` and `{user.id}` are never filled and never reported as missing, so the braces go to the server. OpenAPI specs and Postman collections use such names.

A URL that does not parse is refused only by the network layer, so `apic send` exits 4, the code for a failed connection, and `--dry-run` accepts it. The same holds for a header name or value HTTP does not allow.

The Postman export writes query text unencoded into the URL, so a value with `&`, `#` or `%` changes the query.

## Goals

1. A query split off a URL is stored decoded and sent encoded once. `%XX` is decoded in names and values, and `+` becomes a space. Criterion: unit tests for the split, a CLI test where `apic create -f x 'http://h/p?q=a%20b%26c'` followed by `send --dry-run --json` shows `q=a%20b%26c`, and import tests for a Postman request and a Bruno request, with the descriptions of Postman query params kept when the key is encoded.
2. Decoding never creates or changes a variable. Criterion: `%24filter=x` is stored with the name `$$filter`, `$ab%63` is stored as `${ab}c`, and filling the stored text with `$filter`, `ab` and `abc` defined gives the decoded text with only `ab` filled.
3. Text that is not valid percent-encoding, or does not decode to UTF-8, is stored as written. Criterion: unit tests with `100%`, `%zz`, `%+5` and `%FF`.
4. A Bruno request whose settings make Bruno encode the query (`encodeUrl`) is imported with its query text as written. Criterion: a `.bru` and a YAML test.
5. A `{name}` path param's value is percent-encoded when it stands after the host, and written as is when it stands in or before the host. Criterion: `vars.rs` tests where `id` = `a/b c?` gives `a%2Fb%20c%3F`, `https://{host}/x` with `host` = `h:8080` gives `https://h:8080/x`, and `{base}/u/{id}` with `base` = `https://h/v1` keeps the base as is.
6. `{user-id}` and `{user.id}` are path params: filled, reported when missing, and coloured by the GUI like any other. Criterion: `vars.rs` tests for `fill_url`, `path_params` and `tokens`.
7. A URL or header that cannot be sent is refused before connecting, with exit 1, for HTTP, WebSocket and gRPC contracts, and `apic send --dry-run` refuses a bad URL too. Criterion: CLI tests for exit 1 with the kind `error` for `http://h/a b` and for `ws://` and `grpc://` URLs with a space in the host, while a refused connection still exits 4. The message holds no variable's value.
8. The Postman export writes query names and values encoded, with `{{name}}` kept as it is, in both the raw URL and the query list. A contract URL that already holds a `?` gets its query entries after `&`. Criterion: an export test with a value of `a b&c=$tok`, and a test that an exported query imports back to the same names and values.
9. The dry run still shows a path param as `$name`, and shows no value. Criterion: the existing preview tests pass unchanged.

## Non-goals

- Encoding the value of `$name`, `${name}` or `{{name}}` in a URL. A value such as `https://h/v1` has to go in as it is.
- Dash or dot in `$name`, `${name}` and `{{name}}`.
- Contracts already stored with encoded query text.
- Text that decodes to `{{name}}`. apic has no way to write that as plain text.
- Dropping a `#fragment` from a URL given to `apic create` or `apic edit`.
- Which values the gRPC URL errors that exist today show. That belongs to the sending task of this run.

## Constraints

- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: no simpler framing, the requirement is already minimal.

A private-to-the-workspace module `apic-core/src/url.rs` holds the URL text rules: `encode_component` (moved from `http.rs`), `percent_decode` (moved from `grpc.rs`, strict about the two hex digits), `decode_query` for one name or value as stored in a contract, and `split_query` for a whole query string. `flags.rs`, `convert.rs` and the Bruno import use `split_query` and `decode_query`.

`decode_query` returns text with nothing to decode unchanged. Otherwise it copies variable references as written, decodes the text between them, and writes every dollar sign there as `$$`. A `$name` followed by a decoded name character becomes `${name}`.

`vars::fill_url` encodes a path param's value when the URL built so far already has a `/`, `?` or `#` after its `://`. The dry run uses the same function without encoding, since it fills in `$name` in place of values. One function reads a `{name}` path param for both filling and `tokens`.

`http::prepare`, `ws::prepare` and `grpc::prepare` build the request head, which checks the URL and the headers, and sending uses the same builder. Errors from `prepare` already exit 1. The gRPC URL checks move to one function that the dry run shares.

The Postman export encodes the text between variable references. The query list carries the same text as the raw URL, because Postman sends the list and encodes neither `%` nor `+` in it.

## Alternatives considered

- Store the query as written and skip encoding of text that looks encoded when sending. A value that really holds `%20` could then not be sent.
- Let `execute` return a typed error. It leaves the dry run accepting a URL that cannot be sent.

## Testing

Unit tests in `url.rs`, `vars.rs`, `http.rs`, `ws.rs`, `grpc.rs`, `convert.rs`, `bruno/` and `export/mod.rs`, and CLI tests in `tests/cli.rs`.

## Open questions

N/A: every question was settled in the decision log.
