# check-and-send-fixes: Implementation Plan

**Spec:** docs/specs/2026-12-17-check-and-send-fixes-design.md
**Goal:** `apic check` sends only valid contracts, judges `HEAD` and text replies correctly and prints paths `-f` accepts, and a contract file that is not UTF-8 exits 3 everywhere.
**Architecture:** `src/send.rs` gets one function that reads a contract file and picks the error kind, used by every command that reads one. `src/check.rs` loads through a validating step, strips the working directory from paths, and learns the `HEAD` and text cases. `apic_core::http::execute` returns an empty body for replies that HTTP defines as having none.

## Global constraints
- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose or docs. One paragraph is one line in docs.
- Commit by path, never `git add -A`. No Co-Authored-By or other attribution line in a commit message.
- A test server reads the whole request before it replies, including the final chunk of a chunked body. `serve_once` in `tests/cli.rs` and in the `http.rs` tests does.

### Task 1: an unreadable encoding is an invalid contract → verify: `cargo test --test cli not_utf8` exits 0 with at least 1 test passing, `git grep -n 'read_contract(' src/cli.rs` finds at least 3 matches, and `cargo test --workspace` exits 0

**Blocked by:** none

**Files:**
- Modify: `src/send.rs`
- Modify: `src/cli.rs`
- Modify: `tests/cli.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: In `tests/cli.rs`, after `check_connection_failure_exits_4`, add this test and run `cargo test --test cli not_utf8` to see it fail:

```rust
#[test]
fn a_contract_that_is_not_utf8_exits_3() {
    let dir = init_project("not_utf8");
    fs::write(dir.join("contracts/bad.json"), b"{\"name\":\"\xff\xfe\"}").unwrap();
    let commands: [&[&str]; 5] = [
        &["send", "-f", "bad"],
        &["check", "-f", "bad"],
        &["read", "-f", "bad"],
        &["edit", "-f", "bad", "http://h/"],
        &["export", "--postman", "out.json", "-f", "bad"],
    ];
    for args in commands {
        let out = apic(&dir).args(args).arg("--json").output().unwrap();
        assert_eq!(out.status.code(), Some(3), "{args:?}");
        assert_eq!(json_out(&out)["error"]["kind"], "invalid", "{args:?}");
    }

    let out = apic(&dir).args(["check", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    let doc = json_out(&out);
    assert_eq!(doc["results"][0]["result"], "error");
    assert_eq!(doc["results"][0]["error"]["kind"], "invalid");
}
```

- [x] Step 2: In `src/send.rs`, add above `load_contract`, and import `home_relative` and `to_slash` from `apic_core::file`:

```rust
/// Reads the contract file at `path`. One that is not UTF-8, or is over the
/// size limit, is an `invalid` error.
pub(crate) fn read_contract(path: &Path) -> Result<String, CliError> {
    read_file(path).map_err(|err| {
        let kind = match err.kind() {
            std::io::ErrorKind::InvalidData => ErrorKind::Invalid,
            _ => ErrorKind::Error,
        };
        let shown = home_relative(&sanitize(&to_slash(path)));
        CliError::new(kind, format!("Failed to read {shown}: {err}"))
    })
}
```

- [x] Step 3: In `load_contract`, replace the `read_file` statement with `let content = read_contract(path)?;`, and make its doc comment say that a file that does not read as text or does not parse is an `invalid` error. In `vars_cmd`, replace the `read_file` statement with `let content = read_contract(&path)?;`.

- [x] Step 4: In `src/cli.rs`, replace the `read_file(&path).map_err(...)?` expression in `read_template_cmd`, `read_cmd` and `edit_cmd` with `crate::send::read_contract(&path)?`. Remove imports that become unused. `validate_cmd` and `read_template` keep `read_file`.

- [x] Step 5: In the exit code table of `COMMAND.md`, change the `3` row to `a contract is not UTF-8, does not parse or fails the schema, or \`validate\` found failures` (plain backticks in the file). Under `## [Unreleased]`, `### Fixed` in `CHANGELOG.md`, add:

```
- A contract file that is not UTF-8 or is larger than 5 MiB exits 3 as `invalid` from `send`, `check`, `read`, `edit` and `export -f`, as it did from `validate`. It exited 1.
```

- [x] Step 6: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [x] Step 7: Commit the five files by path with the message `fix(cli): exit 3 for a contract that is not UTF-8`.

### Task 2: check validates first and prints working directory paths → verify: `cargo test --test cli check_` exits 0, `git grep -n 'load_for_edit' src/check.rs` finds at least 1 match, and `cargo test --workspace` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `src/check.rs`
- Modify: `tests/cli.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: In `tests/cli.rs`, after the test Task 1 added, add these tests and run `cargo test --test cli check_` to see them fail:

```rust
#[test]
fn check_never_sends_an_invalid_contract() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("grpc://{}", listener.local_addr().unwrap());
    let dir = grpc_project("check_invalid", &url, "Say", r#"[{"text":"hi"}]"#, "null");
    let path = dir.join("contracts/g.json");
    let marked_get = fs::read_to_string(&path).unwrap().replace("POST", "GET");
    fs::write(&path, marked_get).unwrap();

    let run = ["check", "--var", "tok=t", "--timeout", "2", "--json"];
    let out = apic(&dir).args(run).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    let doc = json_out(&out);
    assert_eq!(doc["failed"], 1);
    assert_eq!(doc["results"][0]["path"], "g.json");
    assert_eq!(doc["results"][0]["error"]["kind"], "invalid");

    let out = apic(&dir).args(run).args(["-f", "g"]).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(json_out(&out)["error"]["kind"], "invalid");

    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn check_prints_paths_that_dash_f_accepts() {
    let dir = check_project(
        "check_paths",
        "api/ping.json",
        "POST",
        "http://127.0.0.1:1/",
        CHECK_200,
    );
    let out = apic(&dir).args(["check", "--json"]).output().unwrap();
    assert_eq!(json_out(&out)["results"][0]["path"], "api/ping.json");
    apic(&dir)
        .arg("check")
        .assert()
        .success()
        .stdout(predicate::str::contains("skipped   api/ping.json   POST"));
    apic(&dir)
        .args(["read", "-f", "api/ping.json"])
        .assert()
        .success();
}
```

- [x] Step 2: In `src/check.rs`, add above `check_cmd`, and import `read_contract` in place of `load_contract`:

```rust
/// Reads the contract at `path`, refusing one that breaks the contract rules.
/// What the run then decides by the method holds for the request it sends: a
/// gRPC contract is always a `POST`.
fn load_valid(path: &Path) -> Result<JsonContent, CliError> {
    let text = read_contract(path)?;
    apic_core::json::load_for_edit(&text).map_err(|err| {
        CliError::new(
            ErrorKind::Invalid,
            format!("{} is not a valid contract: {err}", path.display()),
        )
    })
}
```

- [x] Step 3: In `check_cmd`, call `load_valid(path)` in place of `load_contract(path)`. Import `read_config_file` from `apic_core::config`, add `let root = read_config_file().and_then(|c| c.get_root_dir())?;` before the loop, and set `let shown = relative_slash(path, &root);`. `project_root` stays for `check_one`. Document `Row::path` as relative to the working directory.

- [x] Step 4: In the `apic check` section of `COMMAND.md`: after the paragraph that starts with `A folder or whole-project run sends only`, add the paragraph `A contract that breaks the contract rules, such as a gRPC contract marked \`GET\`, is never sent and counts as an error.` (plain backticks in the file), change `3 if a contract did not parse` to `3 if a contract is not valid`, and drop the leading `contracts/` from the three paths in the sample output.

- [x] Step 5: Under `### Fixed` in `CHANGELOG.md`, add:

```
- `apic check` validates each contract before sending it. A folder run called a gRPC contract marked `GET` without `--unsafe`.
- `apic check` prints paths relative to the working directory, the form `-f` accepts. They were relative to the project root.
```

- [x] Step 6: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [x] Step 7: Commit the four files by path with the message `fix(check): validate before sending and print working directory paths`.

### Task 3: HEAD and text replies → verify: `cargo test -p apic-core no_body` exits 0 with at least 1 test passing, `cargo test --bin apic text` exits 0 with at least 1 test passing, `cargo test --test cli check_` exits 0, and `cargo test --workspace` exits 0

**Blocked by:** Task 2

**Files:**
- Modify: `apic-core/src/http.rs`
- Modify: `src/check.rs`
- Modify: `tests/cli.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: In the tests of `apic-core/src/http.rs`, after `DONE` and `send_keyed` are defined, add this test and run `cargo test -p apic-core no_body` to see it fail:

```rust
    #[test]
    fn a_reply_with_no_body_ignores_its_content_encoding() {
        for (method, status) in [
            ("HEAD", "200 OK"),
            ("GET", "204 No Content"),
            ("GET", "304 Not Modified"),
        ] {
            let (listener, url) = bind();
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Encoding: gzip\r\nConnection: close\r\n\r\n"
            );
            let _rx = serve_on(listener, vec![reply]);
            let reply = send_keyed(method, &url, None).unwrap();
            assert!(status.starts_with(&reply.status.to_string()));
            assert!(reply.body.is_empty());
        }
    }
```

- [x] Step 2: In `execute`, replace the `let body = ...;` statement with:

```rust
    // These replies have no body, whatever length or encoding they name.
    let body = if *head.method() == Method::HEAD || matches!(status.as_u16(), 204 | 304) {
        Vec::new()
    } else {
        response
            .body_mut()
            .with_config()
            .limit(BODY_LIMIT)
            .read_to_vec()
            .map_err(|err| format!("Failed to read the response body: {err}"))?
    };
```

- [x] Step 3: In the tests of `src/check.rs`, after `an_empty_or_non_json_body_is_one_difference`, add this test and run `cargo test --bin apic text` to see it fail:

```rust
    #[test]
    fn a_text_example_accepts_a_text_body() {
        let r = response(json!({"code": 200, "description": "", "schema": "pong"}));
        let typed = |content_type: &str, body: &[u8]| {
            let mut reply = reply(200, body);
            if !content_type.is_empty() {
                reply
                    .headers
                    .push(("content-type".into(), content_type.into()));
            }
            lines(against(&r, &reply))
        };
        let none = Vec::<String>::new();
        assert_eq!(typed("text/plain; charset=utf-8", b"v1.2"), none);
        assert_eq!(typed("application/xml", b"<a/>"), none);
        assert_eq!(typed("", b"pong"), none);
        assert_eq!(typed("text/plain", b"42"), none);
        assert_eq!(typed("text/plain", b"true"), none);
        assert_eq!(typed("application/json", b"\"pong\""), none);

        assert_eq!(typed("text/plain", b""), vec!["$: body is not text"]);
        assert_eq!(typed("text/plain", b"\xff"), vec!["$: body is not text"]);
        assert_eq!(
            typed("text/plain", br#"{"error":1}"#),
            vec!["$: expected string, got object"]
        );
        assert_eq!(
            typed("text/plain", b"[1]"),
            vec!["$: expected string, got array"]
        );
        for json_type in ["application/json", "Application/Problem+JSON; charset=utf-8"] {
            assert_eq!(typed(json_type, b"pong"), vec!["$: body is not JSON"]);
            assert_eq!(
                typed(json_type, b"42"),
                vec!["$: expected string, got number"]
            );
        }
    }
```

- [x] Step 4: In `src/check.rs`, add above `against`:

```rust
/// Whether the `Content-Type` of `reply` names a JSON type.
fn is_json(reply: &http::Reply) -> bool {
    reply.headers.iter().any(|(name, value)| {
        let media = value.split(';').next().unwrap_or_default().trim();
        let media = media.to_ascii_lowercase();
        name.eq_ignore_ascii_case("content-type")
            && (media.ends_with("/json") || media.ends_with("+json"))
    })
}
```

and replace the `match` in `against` with:

```rust
        // A text body is documented as a JSON string.
        let text = example.is_string() && !is_json(reply);
        match serde_json::from_slice::<Value>(&reply.body) {
            // Text that reads as a number or another JSON scalar is still text.
            Ok(live) if text && !live.is_object() && !live.is_array() => {}
            Ok(live) => out.extend(compare(example, &live)),
            Err(_)
                if text
                    && !reply.body.is_empty()
                    && std::str::from_utf8(&reply.body).is_ok() => {}
            Err(_) if text => out.push(diff("$", "body is not text")),
            Err(_) => out.push(diff("$", "body is not JSON")),
        }
```

- [x] Step 5: In `check_one`, replace the returned value with:

```rust
    let mut responses = contract.responses.clone();
    if contract.method == Method::HEAD {
        // A `HEAD` reply never has a body to compare with the example.
        for response in &mut responses {
            response.schema = None;
        }
    }
    Ok(Outcome::Checked {
        code: reply.status,
        elapsed_ms: reply.elapsed.as_millis() as u64,
        differences: match_reply(&responses, &reply, args.status),
    })
```

- [x] Step 6: In `tests/cli.rs`, after `check_prints_paths_that_dash_f_accepts`, add:

```rust
#[test]
fn check_head_compares_status_and_headers_only() {
    let documented = r#"[{"code":200,"description":"ok","schema":{"id":1},
        "headers":[{"name":"X-Total","value":"1","required":true}]}]"#;
    for (reply, code) in [
        (
            "HTTP/1.1 200 OK\r\nX-Total: 5\r\nContent-Length: 11\r\nConnection: close\r\n\r\n",
            0,
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n",
            5,
        ),
    ] {
        let (url, _rx) = serve_once(reply);
        let dir = check_project("check_head", "ping.json", "HEAD", &url, documented);
        let out = apic(&dir)
            .args(["check", "-f", "ping", "--json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        if code == 5 {
            let found = &json_out(&out)["results"][0]["differences"];
            assert_eq!(found.as_array().unwrap().len(), 1);
            assert_eq!(found[0]["path"], "headers.X-Total");
        }
    }
}

#[test]
fn check_passes_a_documented_text_body() {
    let (url, _rx) = serve_once(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong",
    );
    let documented = r#"[{"code":200,"description":"ok","schema":"OK"}]"#;
    let dir = check_project("check_text_body", "ping.json", "GET", &url, documented);
    apic(&dir).args(["check", "-f", "ping"]).assert().success();
}
```

- [x] Step 7: In the `apic check` section of `COMMAND.md`, replace the line `Only types are compared, never values. A response with no example body, or a multipart one, accepts any body.` with these two paragraphs:

```
Only types are compared, never values. A response with no example body, or a multipart one, accepts any body. A `HEAD` reply has no body, so only its status and headers are compared.

A text response is documented as a JSON string. Unless the reply's `Content-Type` is a JSON type, such an example accepts any UTF-8 text that is not empty and is not a JSON object or array.
```

In the paragraph that starts with `A WebSocket contract is always reported as skipped`, drop `, whatever its method`, since one that is not a `GET` is not valid.

Under `### Fixed` in `CHANGELOG.md`, add:

```
- `apic check` no longer reports a `HEAD` contract with an example body, or a text reply documented as a string, as a mismatch.
- A reply to `HEAD`, or a 204 or 304, marked `Content-Encoding: gzip` is read as an empty body. It failed with exit 4.
```

- [x] Step 8: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [x] Step 9: Commit the five files by path with the message `fix(check): accept HEAD and text replies`.
