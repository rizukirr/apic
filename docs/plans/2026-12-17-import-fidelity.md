# import-fidelity: Implementation Plan

**Spec:** docs/specs/2026-12-17-import-fidelity-design.md
**Goal:** A request imported from Postman or Bruno is the request those tools send, and importing an OpenAPI spec with heavily shared `$ref`s finishes.
**Architecture:** `http.rs` gets `wire_body`, which decides from a contract's `Content-Type` and `request` whether the body goes out as JSON, text or a form. `prepare`, `preview`, the Postman export and the OpenAPI import ask it. `convert.rs` maps every Postman body mode from loose JSON, and shares its raw text and GraphQL mapping with the Bruno import. The OpenAPI example generator counts its steps and rebuilds an example that is too large with less nesting.

## Global constraints
- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose or docs. One paragraph is one line in docs you add.
- Commit by path, never `git add -A`. No Co-Authored-By or other attribution line in a commit message.
- Never weaken an existing test's assertion. A call site or constructor in a test may be updated for a changed signature.
- The code in a step is the intended code. Fix a compile or clippy error in it with the smallest change that keeps its behaviour, and say so in `concerns`.

### Task 1: Text and form bodies on the wire → verify: `cargo test -p apic-core wire_` exits 0 with at least 3 tests passing, `cargo test --workspace` exits 0, and `cargo clippy --workspace --all-targets -- -D warnings` exits 0

**Blocked by:** none

**Files:**
- Modify: `apic-core/src/http.rs`
- Modify: `apic-core/src/export/mod.rs`
- Modify: `src/send.rs`
- Modify: `src/check.rs`
- Modify: `tests/cli.rs`
- Modify: `SENDING.md`
- Modify: `CONTRACT.md`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [ ] Step 1: In `apic-core/src/http.rs`, add above `build_headers`:

```rust
/// The media type of a form body.
pub(crate) const FORM: &str = "application/x-www-form-urlencoded";

/// The media type in a `Content-Type` value, in lower case and without its
/// parameters.
fn media_type(content_type: &str) -> String {
    let media = content_type.split(';').next().unwrap_or_default();
    media.trim().to_ascii_lowercase()
}

/// Whether a `Content-Type` value names a JSON type.
pub fn is_json_media(content_type: &str) -> bool {
    let media = media_type(content_type);
    media.ends_with("/json") || media.ends_with("+json")
}

/// Whether a `Content-Type` value names the form type, [`FORM`].
pub(crate) fn is_form_media(content_type: &str) -> bool {
    media_type(content_type) == FORM
}

/// How a contract's `request` goes out.
pub(crate) enum WireBody<'a> {
    Json,
    /// The text itself, without JSON quotes.
    Text(&'a str),
    /// Form fields in order, not encoded.
    Form(Vec<(&'a str, String)>),
}

/// How `body` goes out under `content_type`: a string as text when the type is
/// set and not JSON, an object as form fields under [`FORM`], and anything
/// else as JSON. An array repeats its field, `null` is empty, and a nested
/// value is its JSON text.
pub(crate) fn wire_body<'a>(content_type: &str, body: &'a Value) -> WireBody<'a> {
    let field = |value: &Value| match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    match body {
        Value::String(text)
            if !media_type(content_type).is_empty() && !is_json_media(content_type) =>
        {
            WireBody::Text(text)
        }
        Value::Object(fields) if is_form_media(content_type) => WireBody::Form(
            fields
                .iter()
                .flat_map(|(name, value)| match value {
                    Value::Array(values) => {
                        values.iter().map(|v| (name.as_str(), field(v))).collect()
                    }
                    value => vec![(name.as_str(), field(value))],
                })
                .collect(),
        ),
        _ => WireBody::Json,
    }
}

/// Form fields as `name=value` pairs, percent-encoded.
fn form_text(fields: &[(&str, String)]) -> String {
    let pairs: Vec<String> = fields
        .iter()
        .map(|(name, value)| format!("{}={}", encode_component(name), encode_component(value)))
        .collect();
    pairs.join("&")
}

/// The value of the first `Content-Type` in `headers`, empty without one.
fn content_type(headers: &[(String, String)]) -> &str {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map_or("", |(_, value)| value)
}
```

- [ ] Step 2: In `prepare`, replace the `contract.request` branch of `let body = ...` with:

```rust
    let body = if let Some(json) = &contract.request {
        let filled = substitute_json(json, vars);
        Some(match wire_body(content_type(&headers), &filled) {
            WireBody::Text(text) => text.as_bytes().to_vec(),
            WireBody::Form(fields) => form_text(&fields).into_bytes(),
            WireBody::Json => serde_json::to_vec(&filled)
                .map_err(|err| format!("Failed to encode the request body: {err}"))?,
        })
    } else if ...
```

Add the variant `/// A text or form body, redacted.` `Text(String),` to `PreviewBody` after `Json`. In `preview`, replace the `contract.request` branch with one that picks the same form from the real headers:

```rust
        json_undefined(json, vars, &mut undefined);
        let shown = substitute_json(json, &masked);
        let media = prepared.as_ref().map_or("", |p| content_type(&p.headers));
        match wire_body(media, &shown) {
            WireBody::Text(text) => PreviewBody::Text(text.to_string()),
            // Redacted names read `$name`, not `%24name`.
            WireBody::Form(fields) => PreviewBody::Text(form_text(&fields).replace("%24", "$")),
            WireBody::Json => PreviewBody::Json(shown),
        }
```

Update the doc comment of `build_headers` only if it became wrong.

- [ ] Step 3: Add to the tests of `http.rs`, next to the other `prepare` tests and using their `contract` and `vars` helpers:

```rust
    /// The body `prepare` and the body `preview` show for a request under a
    /// content type.
    fn wire(content_type: Option<&str>, request: &str) -> (String, PreviewBody) {
        let headers = content_type.map_or(String::new(), |ct| {
            format!(r#"{{"name":"content-type","value":"{ct}"}}"#)
        });
        let c = contract(&format!(
            r#"{{"name":"n","method":"POST","url":"http://h/","headers":[{headers}],"request":{request},"responses":[]}}"#
        ));
        let v = vars(&[("pw", "a&b+c%"), ("ct", "text/xml")]);
        let sent = prepare(&c, &v, Path::new(".")).unwrap().body.unwrap();
        let shown = preview(&c, &v, Path::new(".")).unwrap().body;
        (String::from_utf8(sent).unwrap(), shown)
    }

    #[test]
    fn wire_text_is_sent_without_quotes() {
        for ct in ["text/plain", "Application/XML; charset=utf-8", "$ct"] {
            let (sent, shown) = wire(Some(ct), r#""<a b=\"c\">$pw</a>\n""#);
            assert_eq!(sent, "<a b=\"c\">a&b+c%</a>\n", "{ct}");
            let PreviewBody::Text(text) = shown else {
                panic!("{shown:?}")
            };
            assert_eq!(text, "<a b=\"c\">$pw</a>\n", "{ct}");
        }
    }

    #[test]
    fn wire_string_stays_json_under_a_json_type_or_none() {
        for ct in [
            None,
            Some(""),
            Some("application/json; charset=utf-8"),
            Some("text/json"),
            Some("application/vnd.api+json"),
        ] {
            let (sent, shown) = wire(ct, r#""hi""#);
            assert_eq!(sent, r#""hi""#, "{ct:?}");
            assert!(matches!(shown, PreviewBody::Json(_)), "{ct:?}");
        }
        // Only a string is text, so an object under another type stays JSON.
        assert_eq!(wire(Some("text/xml"), r#"{"a":1}"#).0, r#"{"a":1}"#);
    }

    #[test]
    fn wire_form_encodes_filled_values() {
        let request = r#"{"user name":"é","pw":"$pw","tag":["a","b"],"n":1,"none":null,"o":{"k":true}}"#;
        let (sent, shown) = wire(Some(FORM), request);
        assert_eq!(
            sent,
            "user%20name=%C3%A9&pw=a%26b%2Bc%25&tag=a&tag=b&n=1&none=&o=%7B%22k%22%3Atrue%7D"
        );
        let PreviewBody::Text(text) = shown else {
            panic!("{shown:?}")
        };
        assert!(text.contains("pw=$pw&"), "{text}");
        assert_eq!(wire(Some(FORM), r#""a=1&b=2""#).0, "a=1&b=2");
    }
```

- [ ] Step 4: In `src/send.rs`, handle `PreviewBody::Text(text)` in both matches: in `preview_json` as `doc["body"] = serde_json::json!(text)`, and in `dry_run` as a blank line followed by each of `text.lines()` through `sanitize`. In `src/check.rs`, make `is_json` use `http::is_json_media(value)` in place of its own media type parsing.

- [ ] Step 5: In `tests/cli.rs`, add one test that writes a contract with `Content-Type: application/xml` and `"request": "<a>$id</a>"` into an initialised project, runs `apic send -f <it> --var id=7 --dry-run` and asserts that stdout has the line `<a>$id</a>` without quotes, and runs the same with `--json` and asserts that `body` is the string `<a>$id</a>`. Follow the setup other tests in that file use.

- [ ] Step 6: In `apic-core/src/export/mod.rs`, replace the last branch of the body chain in `request`:

```rust
    } else if let Some(body) = &contract.request {
        let content_type = contract
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("content-type"))
            .map_or("", |h| h.value.as_str());
        req["body"] = match wire_body(content_type, body) {
            WireBody::Json => json!({
                "mode": "raw",
                "raw": to_postman(&pretty(body), false, used),
                "options": { "raw": { "language": "json" } },
            }),
            WireBody::Text(text) => {
                let xml = content_type.to_ascii_lowercase().contains("xml");
                json!({
                    "mode": "raw",
                    "raw": to_postman(text, false, used),
                    "options": { "raw": { "language": if xml { "xml" } else { "text" } } },
                })
            }
            WireBody::Form(fields) => {
                let fields: Vec<Value> = fields
                    .iter()
                    .map(|(name, value)| {
                        json!({ "key": name, "value": to_postman(value, false, used), "type": "text" })
                    })
                    .collect();
                json!({ "mode": "urlencoded", "urlencoded": fields })
            }
        };
    }
```

Add a test `text_and_form_bodies_are_exported_as_sent`: a contract with `Content-Type: application/xml` and request `"<a>$x</a>"` gives `raw` equal to `<a>{{x}}</a>` and language `xml`, and one with the form type and request `{"a": "$x", "b": ["1", "2"]}` gives `mode` `urlencoded` and three entries whose keys are `a`, `b`, `b` and whose first value is `{{x}}`.

- [ ] Step 7: Docs. In the `SENDING.md` table, after the `JSON body` row, add a `text body` row: `request` when it is a string and the contract sets a `Content-Type` that is not JSON, sent as the text itself, without quotes. Add a `form body` row: `request` when it is an object and the `Content-Type` is `application/x-www-form-urlencoded`, sent as `name=value` pairs, with each value percent-encoded after its variables are filled, an array repeating its field and `null` empty. In `CONTRACT.md`, extend the description in the `request` row of the fields table: with a `Content-Type` that is not JSON a string is sent as plain text, and with `application/x-www-form-urlencoded` an object is sent as form fields. In `COMMAND.md`, in the `apic export --postman` section, after the sentence about a multipart body, add: A string body under a `Content-Type` that is not JSON is exported as its text, and a form body as `urlencoded`. In `CHANGELOG.md` under `### Fixed` of `## [Unreleased]`, add: `apic send` sends a string body as plain text when the contract's `Content-Type` is not JSON, and an object under `application/x-www-form-urlencoded` as form fields. Both went out as JSON with a false label. The dry run and the Postman export show the same.

- [ ] Step 8: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [ ] Step 9: Commit the changed files by path with the message `fix(send): send text and form bodies as their Content-Type says`.

### Task 2: Postman and Bruno bodies → verify: `cargo test -p apic-core postman_body` exits 0 with at least 4 tests passing, `cargo test --workspace` exits 0, and `cargo clippy --workspace --all-targets -- -D warnings` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-core/src/convert.rs`
- Modify: `apic-core/src/converter/v1_0_0/mod.rs`
- Modify: `apic-core/src/converter/v2_0_0/mod.rs`
- Modify: `apic-core/src/converter/v2_1_0/mod.rs`
- Modify: `apic-core/src/openapi.rs`
- Modify: `apic-core/src/export/mod.rs`
- Modify: `apic-core/src/bruno/mod.rs`
- Modify: `apic-core/src/bruno/bru.rs`
- Modify: `apic-core/src/bruno/yml.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [ ] Step 1: In both v2 models, delete `struct Body` and make the field `/// Kept loose so an unusual shape never fails the whole import.` `pub(crate) body: Option<serde_json::Value>`. In the v1 `Request`, add four `Option<serde_json::Value>` fields, each with a short doc comment: `data` (form entries, or the raw text in older exports), `data_mode` renamed `dataMode`, `data_options` renamed `dataOptions`, `graphql_mode_data` renamed `graphqlModeData`. Update the doc comment of `raw_mode_data` if it became wrong.

- [ ] Step 2: In `apic-core/src/openapi.rs`, make `scalar_text` `pub(crate)`. Move `put_header` from `apic-core/src/bruno/mod.rs` to `apic-core/src/convert.rs` as `pub(crate)` and import it in the Bruno module.

- [ ] Step 3: In `convert.rs`, add after `body_example`:

```rust
/// Turns raw body text into a contract's `request`.
///
/// The text is JSON when the `Content-Type` in `headers` says so, or without
/// one when `media_type` does, the type the source tool adds itself. It stays
/// text otherwise, and `media_type` is added to `headers` when they set none.
/// With no type known, or one a variable fills, the text is JSON when it
/// parses. JSON that does not parse stays a string, with a warning.
pub(crate) fn raw_body(
    text: &str,
    media_type: &str,
    name: &str,
    headers: &mut Vec<Header>,
    warnings: &mut Vec<String>,
) -> Option<serde_json::Value> {
    if text.trim().is_empty() {
        return None;
    }
    let set = headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("content-type"))
        .map(|h| h.value.clone())
        .filter(|v| !v.trim().is_empty());
    let media = set.as_deref().unwrap_or(media_type);
    let json = is_json_media(media);
    if (json || media.is_empty() || media.contains("{{"))
        && let Ok(value) = serde_json::from_str(text)
    {
        return Some(value);
    }
    if json {
        warnings.push(format!(
            "{name}: the body is not valid JSON, so it is sent as a JSON string"
        ));
    } else if set.is_none() {
        let media_type = if media_type.is_empty() {
            "text/plain"
        } else {
            media_type
        };
        put_header(headers, "Content-Type", media_type);
    }
    Some(serde_json::Value::String(text.to_string()))
}

/// A GraphQL body from its query and its variables as JSON text. `None`
/// without a query. Variables that are not a JSON object are left out with a
/// warning.
pub(crate) fn graphql_body(
    query: &str,
    variables: &str,
    operation_name: Option<&str>,
    name: &str,
    warnings: &mut Vec<String>,
) -> Option<GraphQL> {
    if query.trim().is_empty() {
        return None;
    }
    let parsed = serde_json::from_str::<serde_json::Value>(variables)
        .ok()
        .filter(|v| v.is_object());
    if parsed.is_none() && !variables.trim().is_empty() {
        warnings.push(format!(
            "{name}: GraphQL variables are not a JSON object, left out"
        ));
    }
    Some(GraphQL {
        query: query.to_string(),
        variables: parsed,
        operation_name: operation_name
            .filter(|n| !n.is_empty())
            .map(str::to_string),
    })
}

/// The enabled entries of a Postman `formdata` or `urlencoded` list that have
/// a name, with their names.
fn form_entries(list: &serde_json::Value) -> impl Iterator<Item = (&str, &serde_json::Value)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["disabled"] != true && e["enabled"] != false)
        .filter_map(|e| Some((e["key"].as_str()?, e)))
        .filter(|(key, _)| !key.is_empty())
}

/// Postman `formdata` as parts. A file entry gives one part per file, its path
/// taken from `src`, or from `value` in a v1 collection.
fn form_parts(list: &serde_json::Value) -> Option<Vec<Part>> {
    let mut parts = Vec::new();
    for (key, entry) in form_entries(list) {
        let is_file = entry["type"] == "file";
        let values: Vec<String> = match &entry["src"] {
            serde_json::Value::Array(files) if is_file && !files.is_empty() => {
                files.iter().map(scalar_text).collect()
            }
            serde_json::Value::String(file) if is_file => vec![file.clone()],
            _ => vec![scalar_text(&entry["value"])],
        };
        for value in values {
            parts.push(Part {
                name: key.to_string(),
                filename: is_file.then(|| {
                    let name = value.rsplit(['/', '\\']).next();
                    name.unwrap_or_default().to_string()
                }),
                value,
                content_type: entry["contentType"]
                    .as_str()
                    .filter(|c| !c.is_empty())
                    .map(str::to_string),
                description: doc_text(&entry["description"]).map(str::to_string),
                required: false,
            });
        }
    }
    (!parts.is_empty()).then_some(parts)
}

/// Postman `urlencoded` entries as an object, a repeated name as an array.
fn form_fields(list: &serde_json::Value) -> Option<serde_json::Value> {
    use serde_json::Value;
    let mut fields = serde_json::Map::new();
    for (key, entry) in form_entries(list) {
        let value = Value::String(scalar_text(&entry["value"]));
        match fields.get_mut(key) {
            None => {
                fields.insert(key.to_string(), value);
            }
            Some(Value::Array(values)) => values.push(value),
            Some(first) => *first = Value::Array(vec![first.take(), value]),
        }
    }
    (!fields.is_empty()).then_some(Value::Object(fields))
}
```

Import `GraphQL` and `Part` from `crate::json`, `is_json_media`, `is_form_media` and `FORM` from `crate::http`, and `scalar_text` from `crate::openapi`. Extract from `query_docs` the helper both use:

```rust
/// A Postman description: a string, or an object with `content`.
fn doc_text(doc: &serde_json::Value) -> Option<&str> {
    doc.as_str().or_else(|| doc["content"].as_str())
}
```

- [ ] Step 4: Make `RawRequest.body` `/// The Postman `body` object in its v2 shape, if any.` `body: Option<serde_json::Value>`. Make the signature `fn build_contract(raw: RawRequest, warnings: &mut Vec<String>) -> JsonContent`, with `let mut headers: Vec<Header>` and, in place of the old `request`:

```rust
    let body = raw.body.unwrap_or_default();
    let (mut request, mut multipart, mut graphql) = (None, None, None);
    match body["mode"].as_str().unwrap_or("raw") {
        _ if body["disabled"] == true => {}
        "raw" => {
            let media_type = match body["options"]["raw"]["language"].as_str() {
                Some("json") => "application/json",
                Some("xml") => "application/xml",
                Some("html") => "text/html",
                Some("javascript") => "application/javascript",
                Some("text") => "text/plain",
                _ => "",
            };
            let text = body["raw"].as_str().unwrap_or_default();
            request = raw_body(text, media_type, &raw.name, &mut headers, warnings);
        }
        "formdata" => multipart = form_parts(&body["formdata"]),
        "urlencoded" => {
            request = form_fields(&body["urlencoded"]);
            let set = headers
                .iter()
                .any(|h| h.name.eq_ignore_ascii_case("content-type") && is_form_media(&h.value));
            if request.is_some() && !set {
                put_header(&mut headers, "Content-Type", FORM);
            }
        }
        "graphql" => {
            let g = &body["graphql"];
            graphql = graphql_body(
                g["query"].as_str().unwrap_or_default(),
                &scalar_text(&g["variables"]),
                g["operationName"].as_str(),
                &raw.name,
                warnings,
            );
        }
        "none" => {}
        mode => warnings.push(format!(
            "{}: {mode} body is not supported, left out",
            raw.name
        )),
    }
```

Pass `multipart` and `graphql` into the `JsonContent`. Replace the comment on a response's `multipart: None` that speaks of a later stage with one that says Postman saves a response body as text.

The three walkers repeat the same code to build a `MappedContract`. Replace it with one function they all call:

```rust
/// Maps one request to a contract in `dir`, under a file name not in `taken`.
fn mapped(raw: RawRequest, dir: &Path, taken: &mut HashSet<String>) -> MappedContract {
    let slug = unique_slug(taken, &slugify(&raw.name));
    let mut warnings: Vec<String> = method_warning(&raw.method, &raw.name).into_iter().collect();
    let contract = build_contract(raw, &mut warnings);
    MappedContract {
        rel_path: dir.join(format!("{slug}.json")),
        contract,
        warning: (!warnings.is_empty()).then(|| warnings.join(", ")),
    }
}
```

In both v2 `raw_request_*`, set `body: req.body.clone()`. In `raw_request_v1`, put the v1 fields in the v2 shape:

```rust
    // v1 calls form data `params` and lists every form body under `data`.
    let mode = match req.data_mode.as_ref().and_then(|m| m.as_str()) {
        Some("params") => "formdata",
        Some(mode) => mode,
        None => "raw",
    };
    let raw_text = [&req.raw_mode_data, &req.data]
        .into_iter()
        .flatten()
        .find(|v| v.is_string());
    let body = serde_json::json!({
        "mode": mode,
        "raw": raw_text,
        "options": req.data_options,
        "formdata": req.data,
        "urlencoded": req.data,
        "graphql": req.graphql_mode_data,
    });
```

Update the two test call sites of `build_contract` with `&mut Vec::new()`.

- [ ] Step 5: In `bruno/mod.rs`, make the variant `/// A text, XML or SPARQL body, as written, and the media type Bruno sends it with.` `Text(String, &'static str)`. `bru.rs` and `yml.rs` fill it with `text/plain`, `application/xml` and `application/sparql-query` by kind, and their tests check the type for each kind. In `request`, map `Body::Json(t)` with `convert::raw_body(t, "application/json", &name, &mut headers, &mut self.warnings)` and `Body::Text(t, media)` with the same call and `media`. Replace the code of the `Body::Graphql` arm with `convert::graphql_body(query, variables, None, &name, &mut self.warnings)`. Remove imports that became unused.

- [ ] Step 6: Tests in `convert.rs`. Add a helper that wraps one request `body` (and optional `header` list) into a v2.1 collection named `R`, maps it and returns the `MappedContract`, then:
  - `postman_body_formdata_becomes_parts`: text, file with `src` string, file with `src` array of two, file with `src` null, a disabled entry, a `contentType`, and descriptions as a string and as an object. Assert names, values, filenames (`/tmp/a.png` gives `a.png`, `C:\\x\\b.txt` gives `b.txt`), content type, descriptions and that the disabled one is gone.
  - `postman_body_urlencoded_becomes_form_fields`: two entries, a repeated one and a disabled one give an object with an array, and the `Content-Type` is the form type. An existing `content-type` of `application/x-www-form-urlencoded; charset=utf-8` is kept as it is and no second one is added.
  - `postman_body_graphql`: query, variables as a JSON string, `operationName`. Variables `[1]` warn. An empty query gives no body.
  - `postman_body_raw_keeps_text`: language `xml` with `"<a/>\n"` gives that string and `application/xml`. Language `text` with `{"a":1}` gives the string and `text/plain`. No language with `{"a":1}` gives the object and no header, and with `hi` gives the string and `text/plain`. Language `json` with `{"id": {{id}}}` gives a string and a warning. A `Content-Type: text/xml` header with language `json` keeps the text and the header. A `Content-Type: application/json` header with language `text` gives the object.
  - `postman_body_unsupported_or_disabled_is_left_out`: mode `file` warns and names the request, `disabled: true` gives no body and no warning.
  - `postman_body_v1_and_v2_0`: a v1 collection with one request per `dataMode` `params` (a text entry, a file entry whose path is in `value`, and one with `"enabled": false`), `urlencoded`, `graphql` and `raw`, and a v2.0 collection with a `formdata` body.

  Every contract a test builds passes `crate::json::validate` after `serde_json::to_string`.

  In `bruno/mod.rs`, add `text_and_xml_bodies_carry_their_content_type`: for both formats, an XML body gets `Content-Type: application/xml`, a collection or request header `content-type: text/xml` wins with no second header, and a JSON body that does not parse stays a string with a warning.

  In `export/mod.rs`, add `bodies_import_back_unchanged`: contracts with an XML text body, a form body with a repeated field, a multipart body, a GraphQL body with variables and an operation name and a JSON body are exported, written to a temporary file, imported with `crate::convert::run` and read back. Their `request`, `multipart`, `graphql` and headers are the same as before. Export `operationName` in the Postman GraphQL body when it is set, which the export leaves out today.

- [ ] Step 7: Docs. In `COMMAND.md`, in the `apic convert --postman` section, add one paragraph after the one that starts with `Each Postman folder becomes a directory`: form-data bodies become `multipart` parts, `x-www-form-urlencoded` bodies a `request` object with that `Content-Type`, GraphQL bodies a `graphql` body, and text, XML and other raw bodies keep their text with the `Content-Type` Postman would send. A file part keeps the path Postman stored, which apic reads from the project root, so it may need changing. A binary file body is left out with a warning, and so are GraphQL variables that are not a JSON object. A body marked as JSON that does not parse, for example because a variable stands outside quotes, is imported as a JSON string with a warning. In the Bruno `**Requests.**` paragraph, add after the sentence on bodies: A text, XML or SPARQL body gets the `Content-Type` Bruno sends it with, unless the request sets one. In `CHANGELOG.md` under `### Fixed` of `## [Unreleased]`, add: `apic convert --postman` imports form-data, `x-www-form-urlencoded` and GraphQL bodies from v1 and v2 collections, which it dropped without a warning, and warns about a file body. And: text and XML bodies from Postman and Bruno keep their text and get the `Content-Type` those tools send. They were sent as a quoted JSON string.

- [ ] Step 8: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [ ] Step 9: Commit the changed files by path with the message `fix(convert): import every Postman body and keep text bodies as text`.

### Task 3: Bounded OpenAPI examples → verify: `cargo test -p apic-core openapi::tests` exits 0, `git grep -n 'fn schema_example' apic-core/src/openapi.rs` finds at least 1 match, `cargo test --workspace` exits 0, and `cargo clippy --workspace --all-targets -- -D warnings` exits 0

**Blocked by:** Task 1, Task 2

**Files:**
- Modify: `apic-core/src/openapi.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [ ] Step 1: Add the tests first, in the module's tests:
  - `shared_schema_refs_are_bounded`: 11 schemas `S0` to `S10` built in a loop, each an object with an `id` integer and ten properties that `$ref` the next one, the last with only `id`. `S0` is the response body of `GET /s`. The import returns, the body has every one of the 11 top level keys, `id` is `0`, at least one top level property is an object, the body's compact text is under 1,000,000 bytes, and there is one warning, which names the operation.
  - `shared_example_refs_are_bounded`: the same shape with `components/examples` whose `value` holds ten `{"$ref": ...}` properties each, used as the response example. Same assertions on size, time and the single warning.
  - `a_large_example_is_imported_whole`: a schema with two properties, one whose `example` is an array of 20,000 numbers and one string. The import keeps all 20,000 numbers and the string, with no warning.
  - `form_and_text_bodies_do_not_warn`: an OpenAPI 3 operation with an `application/x-www-form-urlencoded` object body, one with a `text/plain` string body, and a Swagger 2.0 one with `consumes: ["application/x-www-form-urlencoded"]` and two string `formData` parameters import without a warning. The first and the last have the form `Content-Type` and an object `request`, and the Swagger one has a single `Content-Type` even when a header parameter is named that. An `application/octet-stream` body with `format: binary` still warns, and so does an `application/xml` body with an object schema.

  Run the first two with a timeout, such as `timeout 60 cargo test -p apic-core bounded`, and see them fail.

- [ ] Step 2: Add to `openapi.rs`:

```rust
/// How many steps one example may take, a step being a value or a merged
/// `allOf` part, so a schema used many times cannot grow it without end.
const MAX_STEPS: usize = 10_000;
```

and to `Mapper`, set in `new`:

```rust
    /// How deep the example being built may nest, at most [`MAX_DEPTH`].
    nesting: usize,
    /// Steps left for the example being built.
    steps: usize,
    /// Whether the example being built ran out of steps.
    cut: bool,
    /// Values of the spec already copied into the example being built.
    copied: HashSet<*const Value>,
    /// Whether the operation being mapped holds an example that was cut.
    incomplete: bool,
```

with these methods and this free function:

```rust
    /// Starts counting for a new example.
    fn start(&mut self) {
        self.steps = MAX_STEPS;
        self.cut = false;
        self.copied.clear();
    }

    /// Takes `count` steps, or refuses when none are left.
    fn take(&mut self, count: usize) -> bool {
        if self.steps == 0 {
            self.cut = true;
            return false;
        }
        self.steps = self.steps.saturating_sub(count);
        true
    }

    /// Whether `value`, written in the spec, may be copied into the example.
    /// The first copy is free, so a large value is never cut on its own, and
    /// each further one takes a step for every value in it.
    fn may_copy(&mut self, value: &'a Value) -> bool {
        self.copied.insert(value) || self.take(size(value))
    }

    /// Builds an example from a schema, with less nesting when it would take
    /// more than [`MAX_STEPS`], so its upper levels stay whole.
    fn schema_example(&mut self, schema: &'a Value) -> Value {
        self.nesting = MAX_DEPTH;
        loop {
            self.start();
            let out = self.example(schema, &mut Vec::new(), 0);
            if !self.cut || self.nesting == 0 {
                return out;
            }
            self.incomplete = true;
            self.nesting -= 1;
        }
    }

    /// Copies an example value written in the spec, following the `$ref`s in
    /// it. One followed again past [`MAX_STEPS`] gives `null`.
    fn written_example(&mut self, value: &'a Value) -> Value {
        self.start();
        let out = self.inline_refs(value, 0);
        self.incomplete |= self.cut;
        out
    }

/// How many values `value` holds, itself included.
fn size(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(size).sum(),
        Value::Object(map) => map.values().map(size).sum(),
        _ => 0,
    }
}
```

- [ ] Step 3: In `example`, start with `if !self.take(1) || depth > self.nesting { return Value::Null; }`. In its `$ref` branch, add `self.steps += 1;` with the comment `// The target takes the step instead.` right before the recursive call. Where it clones `example`, `const`, `default`, the first of `examples` or the first of `enum`, return the clone only when `self.may_copy(v)` and `Value::Null` otherwise. In `inline_refs`, in the `Some(target)` arm after the `value` lookup, return `Value::Null` when `!self.may_copy(target)`. Replace every `self.example(x, &mut Vec::new(), 0)` outside `schema_example` with `self.schema_example(x)`, and every `self.inline_refs(x, 0)` outside `written_example` with `self.written_example(x)`.

- [ ] Step 4: At the end of `operation`, before the contract is built, add:

```rust
        if std::mem::take(&mut self.incomplete) {
            self.warnings.push(format!(
                "request {name:?} has an example too large to import whole, its deeper parts are null"
            ));
        }
```

placed after `self.responses(op)` has run.

- [ ] Step 5: In `request_body`, replace the final `else` with a match on `wire_body(media_type, &json)` from `crate::http`: a form, or a text that is not empty, gives no warning. An empty text warns `request {name:?} sends {base}, imported with an empty body`, and JSON warns as today. In the Swagger 2.0 branch that builds a urlencoded body, drop the warning, remove any header named `Content-Type` in any case from `headers` and push `Content-Type: application/x-www-form-urlencoded` (`crate::http::FORM`), required, as OpenAPI 3 bodies do. Update the doc comments of `map` and `request_body` where they became wrong.

- [ ] Step 6: Docs. In the `COMMAND.md` section on `--openapi`, in the `**Bodies.**` item, add: A body is limited to about 10,000 values. One that would be larger is built with less nesting, its deeper parts `null`, and a warning names the request. In the same item, add that a form body becomes an object sent as form fields and a text example a string sent as text. Rewrite the sentence that starts with `These are imported with a warning` so that form-urlencoded and `text/plain` are gone, a binary type such as `application/octet-stream` is imported with an empty body, and any other type apic cannot write, such as an XML body described by a schema, is imported as a JSON body. Change the sample warning below it to what is printed now. In `CHANGELOG.md` under `### Fixed` of `## [Unreleased]`, add: `apic convert --openapi` finishes on a spec whose schemas or examples use the same `$ref` many times. Each body is limited to about 10,000 values, with a warning when parts are left out. It could use all memory. Add one more: a form body from an OpenAPI or Swagger spec is sent as a form.

- [ ] Step 7: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [ ] Step 8: Commit the changed files by path with the message `fix(openapi): bound examples built from shared refs`.
