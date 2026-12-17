# url-building: Implementation Plan

**Spec:** docs/specs/2026-12-17-url-building-design.md
**Goal:** A URL is built from a contract with every query entry and path value encoded exactly once, and one that cannot be sent is refused with exit 1.
**Architecture:** `apic-core/src/url.rs` holds the encoding and decoding of URL text, used by the CLI flags, the imports, the Postman export and sending. `vars::fill_url` encodes path params that stand after the host. The `prepare` functions build the request head, so a bad URL or header is refused before connecting and by the dry run.

## Global constraints
- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose.
- Commit by path, never `git add -A`. No Co-Authored-By or other attribution line in a commit message.
- A test server reads the whole request before it replies, including the final chunk of a chunked body.

### Task 1: a query split off a URL is stored decoded → verify: `cargo test --workspace decode` exits 0 with at least 6 tests passing, `git grep -n 'fn percent_decode\|fn encode_component' -- '*.rs'` finds matches only in `apic-core/src/url.rs`, and `cargo test --workspace` exits 0

**Blocked by:** none

**Files:**
- Create: `apic-core/src/url.rs`
- Modify: `apic-core/src/lib.rs`
- Modify: `apic-core/src/vars.rs`
- Modify: `apic-core/src/http.rs`
- Modify: `apic-core/src/grpc.rs`
- Modify: `apic-core/src/convert.rs`
- Modify: `apic-core/src/bruno/mod.rs`
- Modify: `apic-core/src/bruno/bru.rs`
- Modify: `apic-core/src/bruno/yml.rs`
- Modify: `src/flags.rs`
- Modify: `tests/cli.rs`
- Modify: `COMMAND.md`

- [x] Step 1: Create `apic-core/src/url.rs` with the code below and add `pub mod url;` to `lib.rs` after `pub mod template;`. Move `encode_component` out of `http.rs` and `percent_decode` out of `grpc.rs`. `http.rs` imports `crate::url::encode_component`. `grpc.rs` reads the message with `String::from_utf8_lossy(&percent_decode(&val)).into_owned()`.

```rust
//! Percent-encoding of the text in a contract's URL and query.
//!
//! A contract stores query names and values decoded, and sending encodes
//! them. Text split off a URL therefore goes through [`decode_query`] first.

use crate::vars::{is_name, variables};

/// Percent-encodes `s` for a URL query entry or path segment, keeping RFC 3986
/// unreserved characters.
pub(crate) fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decodes every `%XX` in `s`. A `%` without two hex digits after it stays.
pub(crate) fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let hex = |i: usize| bytes.get(i).and_then(|b| char::from(*b).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

/// Splits a query string into its names and values, as written. An entry
/// without `=` has an empty value.
pub fn query_pairs(query: &str) -> impl Iterator<Item = (&str, &str)> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
}

/// Decodes one query name or value taken from a URL into the text a contract
/// stores: `%XX` is decoded and `+` becomes a space.
///
/// Variable references are copied as written. A dollar sign outside them is
/// written `$$`, so decoded text is never read as a variable, and `$name`
/// becomes `${name}` when a decoded name character follows it.
///
/// # Arguments
///
/// * `text` - a name or a value, as written in the URL
///
/// # Returns
///
/// The decoded text, or `text` unchanged when it holds nothing to decode or
/// does not decode to UTF-8.
///
/// # Examples
///
/// ```
/// use apic_core::url::decode_query;
/// assert_eq!(decode_query("a%20b+c"), "a b c");
/// assert_eq!(decode_query("%24filter"), "$$filter");
/// assert_eq!(decode_query("$id"), "$id");
/// ```
// vibekit: text that decodes to `{{name}}` reads as a variable, because
// contracts have no escape for `{{`. Escape it here once they do.
pub fn decode_query(text: &str) -> String {
    let decode = |s: &str| percent_decode(&s.replace('+', " "));
    if decode(text) == text.as_bytes() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut variable = 0..0;
    let end = text.len()..text.len();
    for next in variables(text).map(|t| t.range).chain([end]) {
        let between = text[variable.end..next.start].replace("$$", "$");
        let Ok(between) = String::from_utf8(decode(&between)) else {
            return text.to_string();
        };
        let raw = &text[variable];
        match raw.strip_prefix('$') {
            Some(name) if !name.starts_with('{') && between.starts_with(is_name) => {
                out.push_str(&format!("${{{name}}}"));
            }
            _ => out.push_str(raw),
        }
        out.push_str(&between.replace('$', "$$"));
        variable = next;
    }
    out
}
```

  In `vars.rs`, make `is_name` `pub(crate)` and add next to `tokens`, then use it in `fill_url` in place of its own filter:

```rust
/// The variable references in `text`, as [`tokens`] finds them, without the
/// `{name}` path params.
pub(crate) fn variables(text: &str) -> impl Iterator<Item = Token> {
    tokens(text).into_iter().filter(|t| {
        let raw = &text[t.range.clone()];
        raw.starts_with('$') || raw.starts_with("{{")
    })
}
```

- [x] Step 2: Add a `tests` module to `url.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::vars::{Vars, substitute};

    #[test]
    fn decode_query_reads_percent_and_plus() {
        for (written, stored) in [
            ("a%20b%26c", "a b&c"),
            ("a+b%2Bc", "a b+c"),
            ("caf%C3%A9", "café"),
            ("plain", "plain"),
            ("", ""),
        ] {
            assert_eq!(decode_query(written), stored);
        }
    }

    #[test]
    fn decode_query_keeps_text_that_is_not_an_encoding() {
        for text in ["100%", "%zz", "%", "%2", "$5 100%", "%FF", "%FF+a"] {
            assert_eq!(decode_query(text), text);
        }
        assert_eq!(decode_query("%+5"), "% 5");
    }

    #[test]
    fn decode_query_never_makes_or_changes_a_variable() {
        for (written, stored) in [
            ("%24filter", "$$filter"),
            ("$%24x", "$$$$x"),
            ("$$a%20", "$$a "),
            ("$ab%63", "${ab}c"),
            ("${ab}%63", "${ab}c"),
            ("{{ ab }}%63", "{{ ab }}c"),
            ("$ab%20$ab", "$ab $ab"),
            ("%24{{ab}}", "$${{ab}}"),
        ] {
            assert_eq!(decode_query(written), stored);
        }
        let vars: Vars = ["filter", "ab", "abc", "x", "a"]
            .map(|n| (n.to_string(), format!("<{n}>")))
            .into();
        let filled = |text: &str| substitute(&decode_query(text), &vars);
        assert_eq!(filled("%24filter").0, "$filter");
        assert_eq!(filled("$ab%63").0, "<ab>c");
        assert_eq!(filled("%24{{ab}}").0, "$<ab>");
        assert_eq!(filled("$%24x").0, "$$x");
    }

    #[test]
    fn decode_query_undoes_encode_component() {
        let text = "a b&c=d+e/f%20?é";
        assert_eq!(decode_query(&encode_component(text)), text);
    }

    #[test]
    fn query_pairs_splits_on_the_first_equals() {
        let pairs: Vec<_> = query_pairs("a=b=c&&flag&x=").collect();
        assert_eq!(pairs, [("a", "b=c"), ("flag", ""), ("x", "")]);
    }
}
```

- [x] Step 3: In `convert.rs`, give `split_raw_url` a second parameter `read: fn(&str) -> String`, documented as how a query name or value is read, `decode_query` for one that is percent-encoded. Build the `Query` entries from `query_pairs(q)` with `name: read(k)` and `value: read(v)`. `build_contract` passes `decode_query`. `query_docs` returns `decode_query(key)` as the name, so descriptions still match. In the test `url_with_port_and_tricky_query`, the spec changes the stored value: rename the comment to say the value is stored decoded and expect `x y`. Extend `v2_1_keeps_query_docs_and_response_headers` with a second, separate test:

```rust
    #[test]
    fn postman_query_is_decoded_with_its_docs() {
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "item": [
            { "name": "List",
              "request": { "method": "GET",
                "url": { "raw": "https://h/x?sort%20by=a%26b&t={{tok}}",
                  "query": [ { "key": "sort%20by", "value": "a%26b", "description": "Order" } ] } } }
          ]
        }"#;
        let mapped = map_v2_1(&v2_1_collection(json));
        let q = &mapped[0].contract.query;
        assert_eq!((q[0].name.as_str(), q[0].value.as_str()), ("sort by", "a&b"));
        assert_eq!(q[0].description.as_deref(), Some("Order"));
        assert_eq!(q[1].value, "{{tok}}");
    }
```

- [x] Step 4: Add to `BrunoRequest`:

```rust
    /// Whether Bruno percent-encodes the query when it sends, so the query
    /// text in the file is plain.
    pub(crate) encodes_query: bool,
```

  In `bru.rs` it is `value(dict(&blocks, "settings"), "encodeUrl") == Some("true")`. In `yml.rs` it is true when the root has a `settings` mapping whose `encodeUrl` is true or absent, since Bruno defaults it to true there, and false without `settings`. In `bruno/mod.rs`, pick the reader once, pass it to `split_raw_url` and use it for the name and value of each entry of `req.query`, the comparison with `e.name` included:

```rust
        let read: fn(&str) -> String = if req.encodes_query {
            str::to_string
        } else {
            decode_query
        };
```

  Add a test to `bruno/mod.rs` that writes a `bruno.json` collection with two `.bru` requests of the same URL `http://h/u?q=a%20b` and the same `params:query {\n  q: a%20b\n}`, one with `settings {\n  encodeUrl: true\n}`, converts it, and expects one `query` entry each, `a%20b` for the one with the setting and `a b` for the other. Name it `bru_query_is_decoded_unless_bruno_encodes_it`. Add the same for YAML in `bruno/yml.rs` on `parse_request`, checking `encodes_query` for `settings: {encodeUrl: false}`, `settings: {timeout: 0}` and no `settings`, named `decode_follows_the_encode_url_setting`.
- [x] Step 5: In `src/flags.rs`, loop `set_url` over `query_pairs(query)` and decode both parts with `decode_query` before they are compared or set. Say in its doc comment that the names and values are stored decoded.
- [x] Step 6: Add to `tests/cli.rs`, after `create_with_curl_flags_writes_a_readable_contract`:

```rust
#[test]
fn create_decodes_the_query_and_send_encodes_it_once() {
    let dir = init_project("decode_query");
    apic(&dir)
        .args(["create", "-f", "q.json", "http://h/p?q=a%20b%26c&%24top=5"])
        .assert()
        .success();
    let text = fs::read_to_string(dir.join("contracts/q.json")).unwrap();
    let contract: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(contract["query"][0]["value"], "a b&c");
    let out = apic(&dir)
        .args(["send", "-f", "q", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(json_out(&out)["url"], "http://h/p?q=a%20b%26c&$top=5");
}
```

  The project template may seed query entries. If it does, find the entry by name instead of by index and check the URL with `contains`.
- [x] Step 7: In `COMMAND.md`, at the `<url>` bullet of `apic edit`, add after "each added or updated by name": the text is stored decoded, so `%20` and `+` become a space, and `apic send` encodes it again.
- [x] Step 8: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [x] Step 9: Commit as `fix: store the query split off a URL decoded`

### Task 2: path params are encoded, and dash and dot names are filled → verify: `cargo test -p apic-core --lib path_param` exits 0 with at least 5 tests passing, and `cargo test --workspace` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-core/src/vars.rs`
- Modify: `apic-core/src/http.rs`
- Modify: `SENDING.md`
- Modify: `CONTRACT.md`

- [x] Step 1: Add these tests to `vars.rs` and see them fail:

```rust
    #[test]
    fn path_param_values_are_encoded_after_the_host() {
        let v = vars(&[
            ("id", "a/b c?"),
            ("host", "h:8080"),
            ("base", "https://h/v1"),
            ("raw", "x/y"),
        ]);
        for (url, filled) in [
            ("https://h/u/{id}", "https://h/u/a%2Fb%20c%3F"),
            ("https://{host}/x", "https://h:8080/x"),
            ("https://{host}/u/{id}", "https://h:8080/u/a%2Fb%20c%3F"),
            ("{base}/u/{id}", "https://h/v1/u/a%2Fb%20c%3F"),
            ("$base/u/{id}", "https://h/v1/u/a%2Fb%20c%3F"),
            ("$nope/u/{id}", "$nope/u/a%2Fb%20c%3F"),
            ("https://h?q={id}", "https://h?q=a%2Fb%20c%3F"),
            ("https://h/$raw", "https://h/x/y"),
        ] {
            assert_eq!(fill_url(url, &v), (filled.to_string(), vec![]), "{url}");
        }
    }

    #[test]
    fn path_param_names_take_dash_and_dot() {
        let url = "https://h/{user-id}/{user.name}/{-x}/{1}";
        assert_eq!(path_params(url), ["user-id", "user.name"]);
        let v = vars(&[("user-id", "7"), ("user.name", "ann")]);
        assert_eq!(fill_url(url, &v).0, "https://h/7/ann/{-x}/{1}");
        let names: Vec<String> = tokens(url).into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["user-id", "user.name"]);
    }
```

- [x] Step 2: In `vars.rs`:
  - Add a helper and use it in both `map_path_params` and `tokens`, where it replaces the `name_len` check after a single `{`:

```rust
/// The name of the `{name}` path param at the start of `tail`. It starts like
/// a variable name and may also hold `-` and `.`.
fn path_param(tail: &str) -> Option<&str> {
    let body = tail.strip_prefix('{')?;
    let end = body.find(|c| !is_name(c) && !matches!(c, '-' | '.'))?;
    (body.starts_with(is_start) && body[end..].starts_with('}')).then(|| &body[..end])
}
```

  - Let `map_path_params` append to an `out: &mut String` passed in and call `f(name, written)`, where `written` is `out` up to the token.
  - Add, and use it when filling:

```rust
/// Whether `written`, the URL text so far, has reached past the host.
fn is_past_host(written: &str) -> bool {
    written
        .split_once("://")
        .map_or(written, |(_, rest)| rest)
        .contains(['/', '?', '#'])
}
```

  - Split `fill_url` into `pub(crate) fn fill_url_with(url: &str, vars: &Vars, encode: &dyn Fn(&str) -> String) -> (String, Vec<String>)`, which holds the current body, and `pub fn fill_url`, which calls it with `encode_component`. `fill_url_part` appends to the whole URL's `out`, writes `encode(value)` for a path param past the host and the value itself before that, and then collects the names still missing from the part it appended, as it does now.
  - Say in the doc comment of `fill_url` that a path param's value is percent-encoded when it stands after the host, and that `$name` values go in as they are. Say in the module doc that a path param name may also hold `-` and `.`.
- [x] Step 3: In `http.rs`, replace `fill_url` with a function used only for the dry run's text, and compute `real_url` in `preview` with `ready_url(contract, vars)?`:

```rust
/// The contract's URL with each name in `masked` shown as its `$name` text,
/// not encoded.
fn shown_url(contract: &JsonContent, masked: &Vars) -> String {
    fill_url_with(&contract.url, masked, &str::to_string).0
}
```

  Add a test `path_param_is_encoded_when_sent_and_shown_by_name` that prepares and previews `http://h/u/{user-id}` with `user-id` = `a/b`, expecting `http://h/u/a%2Fb` and `http://h/u/$user-id`. The existing preview tests pass unchanged.
- [x] Step 4: Docs. In `SENDING.md`, the `{name}` row of the variable table ends with "percent-encoded, so `a/b` is sent as `a%2Fb`". After the paragraph "A name starts with a letter or `_`", add: "A path param name may also hold `-` and `.`, as in `{user-id}`. In an environment file a name with a dot needs quotes: `"user.id" = "7"`. A path param in the host, such as `https://{host}/users`, is not encoded, and neither is `$name`, which is the form to use for a value that holds several path segments." In `CONTRACT.md`, after "string as `{name}` (e.g. `{id}` in `.../users/{id}`)", add that the name starts with a letter or `_` and may hold letters, digits, `_`, `-` and `.`.
- [x] Step 5: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [x] Step 6: Commit as `fix: encode path params and fill names with a dash or dot`

### Task 3: a URL or header that cannot be sent exits 1 → verify: `cargo test --workspace unsendable` exits 0 with at least 4 tests passing, and `cargo test --workspace` exits 0

**Blocked by:** Task 2

**Files:**
- Modify: `apic-core/src/http.rs`
- Modify: `apic-core/src/ws.rs`
- Modify: `apic-core/src/grpc.rs`
- Modify: `apic-core/src/bruno/yml.rs` (comment only)
- Modify: `tests/cli.rs`
- Modify: `SENDING.md`
- Modify: `COMMAND.md`

- [x] Step 1: Add the tests and see them fail. In `tests/cli.rs`, after `send_to_a_closed_port_is_network_with_exit_4`:

```rust
#[test]
fn send_an_unsendable_url_or_header_exits_1() {
    let dir = init_project("send_unsendable");
    let get = |url: &str, headers: &str, extra: &str| {
        format!(
            r#"{{"name":"bad","method":"GET","url":"{url}","headers":[{headers}],{extra}"responses":[]}}"#
        )
    };
    let ws = r#""websocket":{"messages":[],"timeout_ms":50},"#;
    for contract in [
        get("http://127.0.0.1:1/$v", "", ""),
        get("http://127.0.0.1:99999/", "", ""),
        get("http://:80/", "", ""),
        get(
            "http://127.0.0.1:1/",
            r#"{"name":"X Y","value":"1"}"#,
            "",
        ),
        get("ws://$v/", "", ws),
        get("ws://127.0.0.1:1/", r#"{"name":"X Y","value":"1"}"#, ws),
    ] {
        fs::write(dir.join("contracts/bad.json"), &contract).unwrap();
        for dry_run in [false, true] {
            let mut cmd = apic(&dir);
            cmd.args(["send", "-f", "bad", "--json", "--var", "v=se cret"]);
            if dry_run {
                cmd.arg("--dry-run");
            }
            let out = cmd.output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{contract}");
            let error = &json_out(&out)["error"];
            assert_eq!(error["kind"], "error", "{contract}");
            assert!(!error.to_string().contains("se cret"), "{error}");
        }
    }
}

#[test]
fn send_an_unsendable_grpc_url_exits_1() {
    for (tag, url) in [("space", "grpc://$tok"), ("port", "grpc://127.0.0.1:99999")] {
        let dir = grpc_project(
            &format!("grpc_unsendable_{tag}"),
            url,
            "Say",
            r#"[{"text":"hi"}]"#,
            "null",
        );
        for extra in [&[][..], &["--dry-run"][..]] {
            apic(&dir)
                .args(["send", "-f", "g", "--var", "tok=se cret"])
                .args(extra)
                .assert()
                .code(1)
                .stderr(predicate::str::contains("se cret").not());
        }
    }
}
```

  In `http.rs`, a test `unsendable_urls_are_refused_by_prepare` over `http://h/a b`, `http://h:99999/`, `http://h:ab/`, `http://:80/`, and one that `http://h:/`, `http://[::1]:80/` and `http://u:p@h:8080/` are accepted. In `grpc.rs`, a test `unsendable_metadata_is_refused_by_prepare` with a header named `x y`.
- [x] Step 2: In `http.rs`, add and use:

```rust
/// Parses a filled URL, refusing one that cannot be requested. The error never
/// quotes the URL, which may hold a variable's value.
pub(crate) fn parse_url(url: &str) -> Result<Uri, String> {
    let invalid = |why: &dyn std::fmt::Display| {
        format!("The URL is not valid after filling variables: {why}")
    };
    let uri: Uri = url.parse().map_err(|err| invalid(&err))?;
    let host = uri.host().unwrap_or_default();
    if host.is_empty() {
        return Err(invalid(&"it has no host"));
    }
    // `Uri` reads a port that is not a number below 65536 as no port.
    let authority = uri.authority().map_or("", |a| a.as_str());
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let port = host_port[host.len()..].trim_start_matches(':');
    if !port.is_empty() && uri.port_u16().is_none() {
        return Err(invalid(&"the port is not a number from 0 to 65535"));
    }
    Ok(uri)
}

/// The request line and headers of `prepared`, with no body. Refuses a URL or
/// a header that cannot be sent.
fn request_head(prepared: &Prepared) -> Result<Request<()>, String> {
    let mut builder = Request::builder()
        .method(prepared.method.as_str())
        .uri(parse_url(&prepared.url)?);
    for (name, value) in &prepared.headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    builder
        .body(())
        .map_err(|err| format!("Invalid request: {err}"))
}
```

  `Uri` and `Request` come from `ureq::http`. `prepare` binds its `Prepared`, calls `request_head(&prepared)?` and returns it. `execute` starts from `request_head(prepared)?` and runs `head.map(|()| bytes.clone())` or `head`. The doc comment of `prepare` names the new refusals.
- [x] Step 3: In `ws.rs`, move the building of the client request and its headers out of `run` into `fn handshake(prepared: &PreparedWs) -> Result<tungstenite::handshake::client::Request, String>`, which calls `parse_url(&prepared.url)?` first. `prepare` calls it on the value it returns, and `run` uses its result. Error texts for a header stay, naming the header and never its value.
- [x] Step 4: In `grpc.rs`, move the URL part of `prepare` into

```rust
/// Where a contract's call goes: whether it uses TLS, the host without
/// brackets, and the port.
pub(crate) fn endpoint(contract: &JsonContent, vars: &Vars) -> Result<(bool, String, u16), String>
```

  It calls `ready_url`, checks the scheme with the error text that exists today, and reads the host and port from `parse_url` (`trim_matches(['[', ']'])`, lowercase, default port 443 with TLS and 80 without). The manual authority splitting goes away. `http::preview` calls `crate::grpc::endpoint(contract, vars)?` in place of its copy of those checks. Move the request building of `exchange`, with the URI that `connect_and_exchange` formats, into `fn request_head(p: &PreparedCall) -> Result<Request<()>, String>`. `prepare` calls it on the value it returns, and `exchange` uses its result and loses its `uri` parameter.
- [x] Step 5: Comments. The doc comment of `ready_url` in `http.rs` starts: "The contract's URL filled from `vars`. Refuses a URL with an unfilled `{name}` path param." In `bruno/yml.rs`, the comment above `encodes_query` reads: "With a `settings` mapping Bruno encodes the query unless `encodeUrl` is false. Without one it sends the query as written."
- [x] Step 6: Docs. In the exit code table of `SENDING.md`, code 1 reads "the send was refused, for example an unfilled path param or a URL that is not valid". In `COMMAND.md`, the gRPC paragraph's list of what exits 1 gains "a URL or header that is not valid".
- [x] Step 7: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [x] Step 8: Commit as `fix: refuse a URL or header that cannot be sent before connecting`

### Task 4: the Postman export encodes the query → verify: `cargo test -p apic-core --lib exported_query` exits 0 with at least 2 tests passing, and `cargo test --workspace` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-core/src/export/mod.rs`
- Modify: `COMMAND.md`

- [x] Step 1: Add these tests to `export/mod.rs` and see them fail:

```rust
    #[test]
    fn exported_query_is_encoded_around_variables() {
        let contract = contract(json!({
            "name": "n", "method": "GET", "url": "https://h/x?v=1",
            "query": [
                {"name": "q r", "value": "a b&c=$tok"},
                {"name": "$$top", "value": "{id}"}
            ],
            "headers": [], "responses": [],
        }));
        let mut used = BTreeSet::new();
        let url = &request(&contract, &mut used)["url"];
        assert_eq!(
            url["raw"],
            "https://h/x?v=1&q%20r=a%20b%26c%3D{{tok}}&%24top=%7Bid%7D"
        );
        assert_eq!(url["query"][0]["key"], "q%20r");
        assert_eq!(url["query"][0]["value"], "a%20b%26c%3D{{tok}}");
        assert!(used.contains("tok"));
    }

    #[test]
    fn exported_query_imports_back_unchanged() {
        let query = json!([
            {"name": "q r", "value": "50% + a&b=é", "description": "Text"},
            {"name": "$$top", "value": "{{tok}} x"}
        ]);
        let original = contract(json!({
            "name": "n", "method": "GET", "url": "https://h/x", "query": query,
            "headers": [], "responses": [],
        }));
        let req = request(&original, &mut BTreeSet::new());
        let (url, back) =
            crate::convert::split_raw_url(str_of(&req["url"]["raw"]), crate::url::decode_query);
        assert_eq!(url, "https://h/x");
        let pairs = |list: &[crate::json::Query]| -> Vec<(String, String)> {
            list.iter().map(|q| (q.name.clone(), q.value.clone())).collect()
        };
        assert_eq!(pairs(&back), pairs(&original.query));
    }
```

- [x] Step 2: Add beside `to_postman` and use it for the `key` and `value` of each query entry:

```rust
/// A query name or value in Postman's form: variables as in [`to_postman`],
/// and the text around them percent-encoded, because Postman sends `%`, `+`
/// and `&` in a query entry as they are.
fn query_to_postman(text: &str, used: &mut BTreeSet<String>) -> String {
    let encoded = |s: &str| encode_component(&s.replace("$$", "$"));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for token in variables(text) {
        out.push_str(&encoded(&text[at..token.range.start]));
        out.push_str(&format!("{{{{{}}}}}", token.name));
        used.insert(token.name);
        at = token.range.end;
    }
    out.push_str(&encoded(&text[at..]));
    out
}
```

  Join the entries to `raw_base` with `&` when it already holds a `?`, else with `?`.
- [x] Step 3: In `COMMAND.md`, in the Postman export paragraph after "a `{id}` path param in the URL becomes `:id`", add: "Query names and values are percent-encoded around their variables, as Postman stores them."
- [x] Step 4: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [x] Step 5: Commit as `fix: encode the query in the Postman export`
