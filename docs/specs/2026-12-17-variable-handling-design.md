---
title: variable-handling
date: 2026-12-17
status: approved
---

# variable-handling: Design

## Problem

`apic vars --convert --write` rewrites `${{name}}` to `$$name`. The first form sends a dollar sign and the value, the second sends the text `$name`, so a converted contract sends something else.

A URL is filled in two passes: variables, then `{name}` path params. An undefined `${name}` is left as written by the first pass, and the second one reads its braces as a path param. `apic send` then refuses the contract and the GUI opens the path-param popup, while an undefined `$name` or `{{name}}` is sent as written with a warning. The Postman export has the same fault: `${host}/users/{id}` lists `host` as a path variable.

The built-in template and the docs show the header `Bearer {token}`. `{name}` is filled only in the URL, so that header goes out as the text `Bearer {token}` with no warning.

## Goals

1. `vars --convert` keeps what is sent for `${{name}}` when `name` is defined. Criterion: a `vars.rs` test fills a set of texts, among them `${{a}}`, `$${{a}}`, `$$${{a}}`, `${{a}}x` and `{{{a}}}`, before and after `convert_braces` and gets the same text, and a CLI test runs `vars --convert --write` on a contract holding `${{name}}` and finds `$$$name` in the file.
2. An undefined `${name}` in a URL is sent as written with the warning, like `$name`. Criterion: `http::prepare` accepts `http://h/${a}/x` with no variables and keeps that URL, `apic send --dry-run --json` exits 0 and lists the name under `undefined`, and the GUI's send opens no popup for it.
3. A `{name}` path param with no value is still refused, next to an undefined `${other}`, after an escaped dollar (`$${id}`), and inside a variable's value. Criterion: `vars.rs` tests.
4. The Postman export lists only `{name}` params under `url.variable`. Criterion: a test in `export/mod.rs` with `${host}/users/{id}`.
5. The built-in template and every doc write the header as `Bearer $token`. Criterion: `git grep -n 'Bearer {token}' -- ':!docs'` finds nothing.

## Non-goals

- Filling `{name}` in headers, query or bodies.
- Changing templates and contracts that projects already have.
- Expanding variables inside a variable's value.
- Percent-encoding of path values, dash or dot in param names, and the exit code of a bad URI. They belong to the URL building task.
- `vars --convert` on an undefined name, on a `$` or a name character written as a JSON `\u` escape, and on text apic never fills, such as header names and GraphQL queries.

## Constraints

- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: no simpler framing, the requirement is already minimal.

`vars::fill_url(url, vars)` becomes the one function that fills a URL. It returns the filled URL and the path params with no value. It cuts the URL at each undefined variable reference, fills the parts between them, and copies the reference as written, so its braces are never looked at again. It replaces the public `fill_path_params`. `path_params(url)` stays, for an unfilled URL, and is `fill_url` with no variables.

`http::ready_url` fills a contract's URL and refuses an unfilled path param. The HTTP, WebSocket, gRPC and dry-run paths, which each carry a copy of that check, call it. The GUI reads the missing names from `vars::fill_url`.

`convert_braces` scans with the same `token` function that sending uses. A lone `$` right before a converted `{{name}}` is doubled, so `${{name}}` becomes `$$$name`: an escaped dollar, then the variable.

## Alternatives considered

- Skip a `{` that follows a `$` in the path param pass. One line, but after the first pass `$${id}` also reads `${id}`, so its real path param would be sent unfilled without a word.
- Leave `${{name}}` unconverted. It sends the same bytes, but the file keeps the old form.

## Testing

Unit tests in `vars.rs`, `http.rs`, `export/mod.rs` and the GUI's `send.rs`, and CLI tests in `tests/cli.rs`.

## Open questions

N/A: every question was settled in the decision log.
