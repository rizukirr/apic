# variable-handling: Implementation Plan

**Spec:** docs/specs/2026-12-17-variable-handling-design.md
**Goal:** Converting variables never changes what is sent, an undefined `${name}` in a URL is sent as written, and the template and docs show a header that can be filled.
**Architecture:** `vars::fill_url` fills a URL and returns the path params with no value, copying undefined variables as written. `http::ready_url` wraps it for a contract and refuses a missing path param, for every sender. `convert_braces` scans with the `token` function sending uses and doubles a lone `$` before a converted name.

## Global constraints
- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose.

### Task 1: an undefined `${name}` in a URL is not a path param → verify: `cargo test --workspace undefined_braced` exits 0 with at least 4 tests passing, `git grep -n fill_path_params -- ':!docs' ':!apic-core/src/vars.rs'` finds nothing, and `cargo test --workspace` exits 0

**Blocked by:** none

**Files:**
- Modify: `apic-core/src/vars.rs`
- Modify: `apic-core/src/http.rs`
- Modify: `apic-core/src/ws.rs`
- Modify: `apic-core/src/grpc.rs`
- Modify: `apic-core/src/export/mod.rs` (test only)
- Modify: `apic-gui/src/features/contracts/ui/send.rs`
- Modify: `tests/cli.rs`

- [x] Step 1: Add the tests below and see them fail (the `vars.rs` ones do not compile until Step 2).

  In `vars.rs`, replace the test `path_params_fill_and_list_but_skip_double_braces` with:

```rust
    #[test]
    fn fill_url_fills_path_params_and_lists_the_missing_ones() {
        let v = vars(&[("id", "5")]);
        let (url, missing) = fill_url("https://h/{{base}}/u/{id}/p/{pid}/{pid}", &v);
        assert_eq!(url, "https://h/{{base}}/u/5/p/{pid}/{pid}");
        assert_eq!(missing, ["pid"]);
    }

    #[test]
    fn fill_url_copies_an_undefined_braced_variable() {
        let v = vars(&[("id", "5")]);
        let (url, missing) = fill_url("https://${host}/u/{id}/${a}{b}", &v);
        assert_eq!(url, "https://${host}/u/5/${a}{b}");
        assert_eq!(missing, ["b"]);
    }

    /// `$$` is an escaped dollar, so the braces after it are a path param.
    #[test]
    fn fill_url_reads_a_path_param_after_an_escaped_dollar() {
        let url = "https://h/$${id}";
        assert_eq!(
            fill_url(url, &vars(&[("id", "5")])),
            ("https://h/$5".to_string(), vec![])
        );
        assert_eq!(fill_url(url, &Vars::new()).1, ["id"]);
    }

    #[test]
    fn fill_url_fills_a_path_param_inside_a_value() {
        let mut v = vars(&[("base", "https://h/{tenant}")]);
        assert_eq!(fill_url("$base/x", &v).1, ["tenant"]);
        v.insert("tenant".into(), "t".into());
        assert_eq!(fill_url("$base/x", &v).0, "https://h/t/x");
    }

    #[test]
    fn path_params_skips_an_undefined_braced_variable() {
        assert_eq!(path_params("${host}/{{v}}/u/{id}/{id}"), ["id"]);
    }
```

  In the `tests` module of `http.rs`:

```rust
    #[test]
    fn undefined_braced_variable_in_the_url_is_sent_as_written() {
        let c = contract(
            r#"{"name":"n","method":"GET","url":"http://h/${a}/x","headers":[],"responses":[]}"#,
        );
        let p = prepare(&c, &Vars::new(), Path::new(".")).unwrap();
        assert_eq!(p.url, "http://h/${a}/x");
        let shown = preview(&c, &Vars::new(), Path::new(".")).unwrap();
        assert_eq!(shown.undefined, ["a"]);
    }
```

  In the `tests` module of `export/mod.rs`, after `rewrites_variables_and_path_params`:

```rust
    #[test]
    fn undefined_braced_variable_is_not_a_postman_path_variable() {
        let contract: JsonContent = serde_json::from_value(json!({
            "name": "n", "method": "GET", "url": "${host}/users/{id}",
            "headers": [], "responses": [],
        }))
        .unwrap();
        let req = request(&contract, &mut BTreeSet::new());
        assert_eq!(
            req["url"]["variable"],
            json!([{ "key": "id", "value": "" }])
        );
    }
```

  In the `tests` module of the GUI's `send.rs`, after `an_unfilled_path_param_asks_first_then_sends`:

```rust
    #[test]
    fn undefined_braced_variable_is_sent_without_a_popup() {
        let (url, rx) = serve_once(OK);
        let contract = CALL_WITH_ID.replace("{id}", "${id}");
        let (mut state, paths) = open_contract(&url, &contract);

        state.handle(ContractsAction::Send, Some(&paths));

        assert!(state.send.prompt.is_none());
        settle_send(&mut state);
        assert!(received(&rx).starts_with("get /users/${id} "));
    }
```

  In `tests/cli.rs`, after `send_dry_run_refuses_an_unfilled_path_param`:

```rust
#[test]
fn send_undefined_braced_variable_in_the_url_warns_and_sends() {
    let dir = init_project("undefined_braced");
    let (base, rx) = serve_once(SEND_OK);
    fs::write(
        dir.join("contracts/user.json"),
        format!(
            r#"{{"name":"user","method":"GET","url":"{base}/u/${{id}}","headers":[],"responses":[]}}"#
        ),
    )
    .unwrap();
    let out = apic(&dir)
        .args(["send", "-f", "user", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_out(&out)["undefined"], serde_json::json!(["id"]));
    apic(&dir)
        .args(["send", "-f", "user"])
        .assert()
        .success()
        .stderr(predicate::str::contains("$id is not defined"));
    let raw = rx.recv().unwrap();
    assert!(raw.starts_with("GET /u/${id} "), "{raw}");
}
```

  Match the type `rx.recv()` gives in the neighbouring tests.

- [x] Step 2: In `vars.rs`, replace `fill_path_params` and `path_params` with the code below, and point the module doc's last sentence at [`fill_url`].

```rust
/// Fills one stretch of a URL that holds no undefined variable: variables
/// first, then `{name}` path params. Adds the path params with no value to
/// `missing`, each once.
fn fill_url_part(part: &str, vars: &Vars, missing: &mut Vec<String>) -> String {
    let filled = map_path_params(&substitute(part, vars).0, |name| vars.get(name).cloned());
    map_path_params(&filled, |name| {
        if !missing.iter().any(|n| n == name) {
            missing.push(name.to_string());
        }
        None
    });
    filled
}

/// Fills the variables and the `{name}` path params of `url` from `vars`.
///
/// An undefined `$name`, `${name}` or `{{name}}` is copied as written. The
/// braces of `${name}` belong to the variable, so it is never a path param.
///
/// # Arguments
///
/// * `url` - the URL as written in the contract
/// * `vars` - the values to fill it with
///
/// # Returns
///
/// The filled URL, and the names of the path params that have no value, each
/// once. Those stay in the URL as `{name}`.
///
/// # Examples
///
/// ```
/// use apic_core::vars::{Vars, fill_url};
/// let vars = Vars::from([("id".to_string(), "7".to_string())]);
/// let (url, missing) = fill_url("https://${host}/u/{id}/{tab}", &vars);
/// assert_eq!(url, "https://${host}/u/7/{tab}");
/// assert_eq!(missing, ["tab"]);
/// ```
pub fn fill_url(url: &str, vars: &Vars) -> (String, Vec<String>) {
    let mut out = String::with_capacity(url.len());
    let mut missing = Vec::new();
    let mut at = 0;
    for t in tokens(url) {
        let raw = &url[t.range.clone()];
        let variable = raw.starts_with('$') || raw.starts_with("{{");
        if variable && !vars.contains_key(&t.name) {
            out.push_str(&fill_url_part(&url[at..t.range.start], vars, &mut missing));
            out.push_str(raw);
            at = t.range.end;
        }
    }
    out.push_str(&fill_url_part(&url[at..], vars, &mut missing));
    (out, missing)
}

/// The names of the `{name}` path params in `url`, as written in the
/// contract, each once.
pub fn path_params(url: &str) -> Vec<String> {
    fill_url(url, &Vars::new()).1
}
```

- [x] Step 3: In `http.rs`, import `fill_url as fill_url_text` in place of `fill_path_params` and `path_params`, make the body of `fill_url` `fill_url_text(&contract.url, vars).0`, and add below it:

```rust
/// Like [`fill_url`], but refuses a URL with an unfilled `{name}` path param.
pub(crate) fn ready_url(contract: &JsonContent, vars: &Vars) -> Result<String, String> {
    let (url, missing) = fill_url_text(&contract.url, vars);
    match missing.first() {
        None => Ok(url),
        Some(name) => Err(format!(
            "The URL needs a value for {{{name}}}: set `{name}` in the environment or pass --var {name}=VALUE"
        )),
    }
}
```

  Replace each `fill_url` call followed by the `path_params(&url).first()` check with `ready_url(contract, vars)?`: in `http::prepare`, in the gRPC branch of `http::preview`, in `ws::prepare` and in `grpc::prepare`. Fix the imports of `ws.rs` and `grpc.rs`.
- [x] Step 4: In the GUI's `send.rs`, replace the two lines that compute `url` and `missing` with `let missing = fill_url(&contract.url, &vars).1;` and fix the import.
- [x] Step 5: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [x] Step 6: Commit

### Task 2: `vars --convert` keeps the dollar of `${{name}}` → verify: `cargo test --workspace convert_keeps` exits 0 with at least 2 tests passing, and `cargo test --workspace` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-core/src/vars.rs`
- Modify: `tests/cli.rs`
- Modify: `SENDING.md`

- [ ] Step 1: Add the tests below and see them fail.

  In the `tests` module of `vars.rs`:

```rust
    #[test]
    fn convert_keeps_what_is_sent() {
        let v = vars(&[("a", "X"), ("b", "Y")]);
        for text in [
            "${{a}}",
            "$${{a}}",
            "$$${{a}}",
            "$$$${{a}}",
            "${{a}}x",
            "${{ a }}${{b}}",
            "{{{a}}}",
            "${{{a}}}",
            "$b{{a}}",
            "${b}{{a}}",
            "{{a}}$$b",
            "$5{{a}} ${{not a name}} $",
        ] {
            let (converted, count) = convert_braces(text);
            assert_eq!(
                substitute(&converted, &v),
                substitute(text, &v),
                "{text} became {converted}"
            );
            assert!(count > 0, "{text}");
            assert_eq!(convert_braces(&converted), (converted.clone(), 0));
        }
        assert_eq!(convert_braces("${{a}}").0, "$$$a");
    }
```

  In `tests/cli.rs`, after `vars_convert_is_dry_until_write`:

```rust
#[test]
fn vars_convert_keeps_a_dollar_before_a_variable() {
    let dir = init_project("vars_convert_dollar");
    let file = dir.join("contracts/a.json");
    fs::write(
        &file,
        r#"{"name":"a","method":"POST","url":"http://h/x","headers":[],"request":{"price":"${{amount}}"},"responses":[]}"#,
    )
    .unwrap();
    apic(&dir)
        .args(["vars", "--convert", "--write"])
        .assert()
        .success();
    let converted = fs::read_to_string(&file).unwrap();
    assert!(converted.contains(r#""price":"$$$amount""#), "{converted}");
}
```

- [ ] Step 2: Replace `convert_braces` and its doc comment with:

```rust
/// Rewrites every `{{name}}` in `text` to `$name`, or to `${name}` when a name
/// character follows. A `$` right before one is written `$$`, because it would
/// otherwise join the new `$name`, so `${{name}}` becomes `$$$name` and is
/// still filled as a dollar and the value. Returns the new text and how many
/// were rewritten.
pub fn convert_braces(text: &str) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut rest = text;
    while let Some(i) = rest.find(['$', '{']) {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let len = match token(tail) {
            Some((len, Some(name))) if tail.starts_with("{{") => {
                if tail[len..].chars().next().is_some_and(is_name) {
                    out.push_str(&format!("${{{name}}}"));
                } else {
                    out.push('$');
                    out.push_str(name);
                }
                count += 1;
                len
            }
            Some((len, _)) => {
                out.push_str(&tail[..len]);
                len
            }
            None => {
                // `$` and `{` are one byte each. A `$` that is no token itself
                // can only be followed by a `{{name}}` one.
                if tail.starts_with('$') && token(&tail[1..]).is_some() {
                    out.push('$');
                }
                out.push_str(&tail[..1]);
                1
            }
        };
        rest = &tail[len..];
    }
    out.push_str(rest);
    (out, count)
}
```

- [ ] Step 3: In `SENDING.md`, end the paragraph that starts "It covers every contract and the project templates." with: `` A dollar sign right before a variable is escaped, so `${{price}}` turns into `$$$price` and still sends a dollar sign and the value. ``
- [ ] Step 4: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [ ] Step 5: Commit

### Task 3: the template and docs use `Bearer $token` → verify: `git grep -n 'Bearer {token}' -- ':!docs'` finds nothing, `git grep -n 'Bearer $token' -- apic-core/src/templates/contract.json CONTRACT.md COMMAND.md` finds at least 4 matches, and `cargo test --workspace` exits 0

**Blocked by:** none

**Files:**
- Modify: `apic-core/src/templates/contract.json:9`
- Modify: `CONTRACT.md`
- Modify: `COMMAND.md:63`

- [x] Step 1: Replace `Bearer {token}` with `Bearer $token` at `apic-core/src/templates/contract.json:9`, `CONTRACT.md:26`, `CONTRACT.md:85`, `CONTRACT.md:232` and `COMMAND.md:63`.
- [x] Step 2: In the `value` row at `CONTRACT.md:85`, end the description with: `` `$token` is filled when the request is sent, see [Variables and environments](#variables-and-environments). ``
- [x] Step 3: In `CONTRACT.md`, under "Variables and environments", end the sentence "Path params written `{name}` are filled from the same values" with `, in the URL only`.
- [x] Step 4: Run `cargo test --workspace`
- [x] Step 5: Commit
