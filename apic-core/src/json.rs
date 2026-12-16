//! The contract data model plus parsing, validation, URL/JSON formatting, and
//! discovery of JSON contract files beneath a project root.

use crate::file::{FindFileResult, find_file_by_ext_downward};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[allow(clippy::upper_case_acronyms)]
pub enum Method {
    GET,
    POST,
    PUT,
    PATCH,
    DELETE,
    HEAD,
    OPTIONS,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct JsonContent {
    pub name: String,
    pub description: Option<String>,
    pub method: Method,
    /// Free-form request URL, e.g. `https://api.example.com/v1/users/{id}`.
    /// Path params are inline `{name}` tokens; no structured URL parts.
    pub url: String,
    /// Documented query parameters (`?key=value`), kept alongside the url.
    #[serde(default)]
    pub query: Vec<Query>,
    pub headers: Vec<Header>,
    /// The request body: the raw JSON payload directly (no wrapper key). `None`
    /// when the endpoint has no request body.
    #[serde(default)]
    pub request: Option<serde_json::Value>,
    /// A multipart request body, as a list of parts. Mutually exclusive with
    /// `request`: an HTTP request carries one body, and `validate` rejects a
    /// contract that sets both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multipart: Option<Vec<Part>>,
    /// A GraphQL request body. Mutually exclusive with `request` and
    /// `multipart`: `send` posts it as the JSON envelope [`GraphQL::envelope`]
    /// builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graphql: Option<GraphQL>,
    /// A WebSocket exchange. Mutually exclusive with `request`, `multipart`
    /// and `graphql`, and the method must be GET.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub websocket: Option<Websocket>,
    /// A gRPC call. Mutually exclusive with `request`, `multipart`, `graphql`
    /// and `websocket`, and the method must be POST.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grpc: Option<Grpc>,
    pub responses: Vec<Response>,
}

/// A documented query parameter: `name` is the key, `value` an example value,
/// `description` optional prose. Serializes with all three keys.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Query {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub required: bool,
}

/// A GraphQL request body. `query` is the document, `variables` a JSON
/// object, `operation_name` picks one operation when the document has several.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct GraphQL {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variables: Option<serde_json::Value>,
    #[serde(
        rename = "operationName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub operation_name: Option<String>,
}

impl GraphQL {
    /// The JSON body a GraphQL server expects: `query`, then `variables`
    /// mapped through `variables` when set, then `operationName` when set.
    /// `query` and `operationName` are copied as written.
    pub fn envelope(
        &self,
        variables: impl FnOnce(&serde_json::Value) -> serde_json::Value,
    ) -> serde_json::Value {
        let mut body = serde_json::Map::new();
        body.insert(
            "query".into(),
            serde_json::Value::String(self.query.clone()),
        );
        if let Some(v) = &self.variables {
            body.insert("variables".into(), variables(v));
        }
        if let Some(op) = &self.operation_name {
            body.insert(
                "operationName".into(),
                serde_json::Value::String(op.clone()),
            );
        }
        serde_json::Value::Object(body)
    }
}

/// The default listening window after the last message, in milliseconds.
pub const DEFAULT_WS_TIMEOUT_MS: u64 = 5000;

/// A WebSocket exchange: connect, send `messages` in order, then listen for
/// `timeout_ms` after the last send.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Websocket {
    #[serde(default)]
    pub messages: Vec<WsMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// The default time a gRPC call may take after connecting, in milliseconds.
pub const DEFAULT_GRPC_TIMEOUT_MS: u64 = 5000;

/// A gRPC call: `service`/`rpc` from the `.proto` at `proto` (a path from the
/// project root), sent with `messages` as JSON objects.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Grpc {
    pub proto: String,
    pub service: String,
    pub rpc: String,
    #[serde(default)]
    pub messages: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// One message to send, serialized as `{"name", "type", "content"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WsMessage {
    pub name: String,
    #[serde(flatten)]
    pub content: WsContent,
}

/// A message's content: `json` takes any JSON value, `text` a string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "content", rename_all = "lowercase")]
pub enum WsContent {
    Json(serde_json::Value),
    Text(String),
}

/// One part of a multipart body. A part carrying a `filename` is a file part
/// and one without is a text part, so there is no separate kind field that
/// could contradict the filename. `contentType` is the part's own media type,
/// e.g. `image/png`, distinct from the request's `Content-Type` header.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Part {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(
        rename = "contentType",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub content_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Header {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Response {
    pub code: u16,
    pub description: String,

    #[serde(default)]
    pub headers: Vec<Header>,

    /// The response body: the raw JSON payload for this response.
    #[serde(default)]
    pub schema: Option<serde_json::Value>,

    /// A multipart response body, as a list of parts. Mutually exclusive with
    /// `schema`, on the same rule as the request side.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multipart: Option<Vec<Part>>,
}

pub fn method_str(method: &Method) -> String {
    match method {
        Method::GET => "GET".to_string(),
        Method::POST => "POST".to_string(),
        Method::PUT => "PUT".to_string(),
        Method::PATCH => "PATCH".to_string(),
        Method::DELETE => "DELETE".to_string(),
        Method::HEAD => "HEAD".to_string(),
        Method::OPTIONS => "OPTIONS".to_string(),
    }
}

/// All HTTP methods in a fixed order, for offering every choice in a picker or dropdown.
pub fn method_all() -> [Method; 7] {
    [
        Method::GET,
        Method::POST,
        Method::PUT,
        Method::PATCH,
        Method::DELETE,
        Method::HEAD,
        Method::OPTIONS,
    ]
}

/// Pretty-prints a JSON string with four-space indentation, reformatting only
/// whitespace so numbers, key order, and string contents are preserved exactly
/// (unlike a serde round-trip). Input is assumed to be valid JSON; it is not
/// validated, invalid input simply yields rearranged whitespace.
///
/// This is a trimmed, dependency-free adaptation of the pretty-printer from
/// jsonxf (gamache/jsonxf, MIT/Apache-2.0), keeping only what apic uses.
pub fn pretty_json(input: &str) -> String {
    fn newline_indent(out: &mut Vec<u8>, depth: usize) {
        out.push(b'\n');
        for _ in 0..depth {
            out.extend_from_slice(b"    ");
        }
    }

    let mut out: Vec<u8> = Vec::with_capacity(input.len() + input.len() / 4);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut in_backslash = false;
    let mut empty = false; // inside a container that has no members yet

    for &b in input.as_bytes() {
        if in_string {
            out.push(b);
            if in_backslash {
                in_backslash = false;
            } else if b == b'\\' {
                in_backslash = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b' ' | b'\n' | b'\r' | b'\t' => {} // collapse insignificant whitespace
            b'[' | b'{' => {
                if empty {
                    newline_indent(&mut out, depth);
                }
                out.push(b);
                depth += 1;
                empty = true;
            }
            b']' | b'}' => {
                depth = depth.saturating_sub(1);
                if empty {
                    empty = false;
                } else {
                    newline_indent(&mut out, depth);
                }
                out.push(b);
            }
            b',' => {
                out.push(b',');
                newline_indent(&mut out, depth);
            }
            b':' => out.extend_from_slice(b": "),
            _ => {
                if empty {
                    newline_indent(&mut out, depth);
                    empty = false;
                }
                if b == b'"' {
                    in_string = true;
                }
                out.push(b);
            }
        }
    }
    // `out` is the input bytes plus ASCII whitespace, so it stays valid UTF-8.
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

// Scaffolding for the upcoming `method set` command; not yet wired in.
#[allow(dead_code)]
pub(crate) fn method_from_str(method: &str) -> Method {
    match method.to_uppercase().as_str() {
        "GET" => Method::GET,
        "POST" => Method::POST,
        "PUT" => Method::PUT,
        "PATCH" => Method::PATCH,
        "DELETE" => Method::DELETE,
        "HEAD" => Method::HEAD,
        "OPTIONS" => Method::OPTIONS,
        _ => Method::GET,
    }
}

/// Finds `.json` files under `root`.
///
/// Paths are returned absolute when `is_absolute` is `true`, otherwise
/// relative to `root`. Returns `None` when no JSON files exist.
pub fn scan_json_file(root: &Path, is_absolute: bool) -> Option<Vec<PathBuf>> {
    let json_file = match find_file_by_ext_downward(root.to_path_buf(), &["json"]) {
        FindFileResult::Found(files) => files,
        FindFileResult::NotFound => return None,
    };

    let files = json_file
        .into_iter()
        .map(|p| {
            if is_absolute {
                p
            } else {
                match p.strip_prefix(root) {
                    Ok(rel) => rel.to_path_buf(),
                    Err(_) => p,
                }
            }
        })
        .collect();

    Some(files)
}

/// Validates that `json` parses as a well-formed contract, then that no request
/// or response declares two bodies at once.
///
/// # Errors
///
/// Returns the parse error (with line/column) when the document does not
/// conform to the contract schema, or a message naming the offending request or
/// response when a JSON body and a multipart body are both set.
/// Whether a `multipart` field declares an actual body. An empty array
/// declares nothing, exactly as an absent key does, which is also how
/// `EditModel::to_json` writes it back: it omits the key when there are no
/// parts. `validate` has to agree, or a contract is rejected for a body it
/// does not have.
fn declares_parts(multipart: &Option<Vec<Part>>) -> bool {
    multipart.as_ref().is_some_and(|parts| !parts.is_empty())
}

pub fn validate(json: &str) -> Result<(), String> {
    let contract: JsonContent = serde_json::from_str(json).map_err(|err| err.to_string())?;
    if contract.request.is_some() && declares_parts(&contract.multipart) {
        return Err(
            "request sets both `request` and `multipart`: a request carries one body".to_string(),
        );
    }
    if let Some(graphql) = &contract.graphql {
        if contract.request.is_some() || declares_parts(&contract.multipart) {
            return Err(
                "request sets `graphql` together with `request` or `multipart`: a request carries one body"
                    .to_string(),
            );
        }
        if graphql.query.trim().is_empty() {
            return Err("`graphql.query` is empty".to_string());
        }
        if graphql.variables.as_ref().is_some_and(|v| !v.is_object()) {
            return Err("`graphql.variables` must be a JSON object".to_string());
        }
    }
    if contract.websocket.is_some() {
        if contract.request.is_some()
            || declares_parts(&contract.multipart)
            || contract.graphql.is_some()
        {
            return Err(
                "request sets `websocket` together with another body: a request carries one body"
                    .to_string(),
            );
        }
        if contract.method != Method::GET {
            return Err("a `websocket` contract must use GET".to_string());
        }
    }
    if let Some(grpc) = &contract.grpc {
        if contract.request.is_some()
            || declares_parts(&contract.multipart)
            || contract.graphql.is_some()
            || contract.websocket.is_some()
        {
            return Err(
                "request sets `grpc` together with another body: a request carries one body"
                    .to_string(),
            );
        }
        if contract.method != Method::POST {
            return Err("a `grpc` contract must use POST".to_string());
        }
        for (name, v) in [
            ("proto", &grpc.proto),
            ("service", &grpc.service),
            ("rpc", &grpc.rpc),
        ] {
            if v.trim().is_empty() {
                return Err(format!("`grpc.{name}` is empty"));
            }
        }
        if let Some(i) = grpc.messages.iter().position(|m| !m.is_object()) {
            return Err(format!("`grpc.messages[{i}]` must be a JSON object"));
        }
    }
    for response in &contract.responses {
        if response.schema.is_some() && declares_parts(&response.multipart) {
            return Err(format!(
                "response {} sets both `schema` and `multipart`: a response carries one body",
                response.code
            ));
        }
    }
    Ok(())
}

/// Parses a JSON contract, keeping only the responses whose code matches
/// `status` (all responses when `status` is `None`).
pub fn json_get(json: &str, status: Option<u16>) -> Result<JsonContent, serde_json::Error> {
    let mut json_content: JsonContent = serde_json::from_str(json)?;
    if let Some(status) = status {
        json_content.responses.retain(|r| r.code == status);
    }
    Ok(json_content)
}

/// Reads a contract for editing: validates first, then parses.
///
/// `json_get` alone parses without the semantic checks `validate` adds, so a
/// document that parses but declares two bodies would reach an editor and
/// fail only at save. Every front end that loads a contract into `EditModel`
/// goes through this.
///
/// # Errors
///
/// Returns the validation message, or the parse error as text.
pub fn load_for_edit(json: &str) -> Result<JsonContent, String> {
    validate(json)?;
    json_get(json, None).map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_empty_multipart_array_does_not_count_as_a_second_body() {
        // An empty array declares nothing, and `to_json` omits the key when a
        // model has no parts, so `validate` has to agree or a file is rejected
        // for a body it does not have.
        let contract = r#"{
            "name": "x", "method": "POST", "url": "https://h", "headers": [],
            "request": { "a": 1 },
            "multipart": [],
            "responses": [ { "code": 200, "description": "ok", "schema": { "b": 2 }, "multipart": [] } ]
        }"#;
        assert!(validate(contract).is_ok());
    }

    #[test]
    fn pretty_json_indents_with_four_spaces() {
        assert_eq!(pretty_json(r#"{"a":1}"#), "{\n    \"a\": 1\n}");
    }

    #[test]
    fn pretty_json_handles_nesting_and_empties() {
        assert_eq!(
            pretty_json(r#"{"empty":{},"one":[1]}"#),
            "{\n    \"empty\": {},\n    \"one\": [\n        1\n    ]\n}"
        );
    }

    #[test]
    fn pretty_json_preserves_string_punctuation_and_numbers() {
        // Braces/commas inside strings and exact number tokens are untouched.
        assert_eq!(
            pretty_json(r#"{"msg":"a, b: {c}","n":1.50}"#),
            "{\n    \"msg\": \"a, b: {c}\",\n    \"n\": 1.50\n}"
        );
    }

    const CONTRACT: &str = r#"{
        "name": "t",
        "method": "GET",
        "url": "https://api.example.com/t",
        "headers": [],
        "responses": [
            { "code": 200, "description": "ok", "schema": [] },
            { "code": 404, "description": "no", "schema": [] }
        ]
    }"#;

    #[test]
    fn url_is_a_string_and_query_headers_round_trip() {
        let json = r#"{
            "name": "u", "method": "GET",
            "url": "https://api.example.com/v1/users/{id}",
            "query": [{ "name": "page", "value": "2", "description": "page number" }],
            "headers": [],
            "responses": [
                { "code": 200, "description": "ok",
                  "headers": [{ "name": "X-Req", "value": "abc" }] }
            ]
        }"#;
        let c = json_get(json, None).unwrap();
        assert_eq!(c.url, "https://api.example.com/v1/users/{id}");
        assert_eq!(c.query[0].name, "page");
        assert_eq!(c.query[0].value, "2");
        assert_eq!(c.responses[0].headers[0].name, "X-Req");
        // query + response headers default to empty when absent
        let bare = r#"{ "name":"b","method":"GET","url":"/x","headers":[],
            "responses":[{ "code":200,"description":"ok" }] }"#;
        let b = json_get(bare, None).unwrap();
        assert!(b.query.is_empty());
        assert!(b.responses[0].headers.is_empty());
    }

    #[test]
    fn header_and_query_required_parse_and_default() {
        let json = r#"{
            "name": "u", "method": "GET", "url": "https://h/x",
            "query": [{ "name": "page", "value": "1", "required": true }],
            "headers": [
                { "name": "Content-Type", "value": "application/json", "required": true },
                { "name": "X-Optional", "value": "y" }
            ],
            "responses": []
        }"#;
        let c = json_get(json, None).unwrap();
        assert!(c.headers[0].required);
        assert!(!c.headers[1].required); // defaults false when absent
        assert!(c.query[0].required);
    }

    #[test]
    fn json_get_returns_all_responses_when_status_is_none() {
        let c = json_get(CONTRACT, None).unwrap();
        assert_eq!(c.responses.len(), 2);
        assert_eq!(c.name, "t");
    }

    #[test]
    fn json_get_filters_to_a_single_status() {
        let c = json_get(CONTRACT, Some(404)).unwrap();
        assert_eq!(c.responses.len(), 1);
        assert_eq!(c.responses[0].code, 404);
    }

    #[test]
    fn json_get_returns_empty_when_status_matches_nothing() {
        let c = json_get(CONTRACT, Some(500)).unwrap();
        assert!(c.responses.is_empty());
    }

    #[test]
    fn validate_accepts_well_formed_contract() {
        assert!(validate(CONTRACT).is_ok());
    }

    #[test]
    fn request_and_response_parse_body_json() {
        let json = r#"{
            "name": "login", "method": "POST",
            "url": "https://api.example.com/l",
            "headers": [],
            "request": { "username": "rizukirr", "password": "123qweA@" },
            "responses": [
                { "code": 200, "description": "ok",
                  "schema": { "status": 200, "message": "welcome" } }
            ]
        }"#;
        let c = json_get(json, None).unwrap();
        // The request body is the raw JSON directly; a response body is under `schema`.
        assert_eq!(c.request.unwrap()["username"], "rizukirr");
        assert_eq!(c.responses[0].schema.as_ref().unwrap()["status"], 200);
    }

    #[test]
    fn bodies_default_to_none_when_absent() {
        let json = r#"{
            "name": "t", "method": "POST", "url": "/x", "headers": [],
            "responses": [ { "code": 200, "description": "ok" } ]
        }"#;
        let c = json_get(json, None).unwrap();
        assert!(c.request.is_none());
        assert!(c.responses[0].schema.is_none());
    }

    #[test]
    fn validate_rejects_missing_required_field() {
        // Missing `method`, `url`, `headers`, `responses`.
        assert!(validate(r#"{ "name": "x" }"#).is_err());
    }

    #[test]
    fn json_get_errors_on_invalid_json() {
        assert!(json_get("{ not json", None).is_err());
    }

    #[test]
    fn json_get_rejects_deeply_nested_input_without_overflowing() {
        // serde_json enforces a recursion limit, so a pathologically nested
        // document returns an error instead of overflowing the stack.
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(json_get(&deep, None).is_err());
    }

    /// Creates a unique, empty temp directory for a single test and removes any
    /// leftover from a previous run.
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("apic_test_{tag}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scan_returns_absolute_paths() {
        let root = temp_dir("scan_abs");
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/x.json"), "{}").unwrap();
        fs::write(root.join("a/y.json"), "{}").unwrap();

        let files = scan_json_file(&root, true).unwrap();
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|f| f.is_absolute()));

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn scan_returns_relative_paths_when_not_absolute() {
        let root = temp_dir("scan_rel");
        fs::create_dir_all(root.join("a")).unwrap();
        fs::write(root.join("a/x.json"), "{}").unwrap();

        let files = scan_json_file(&root, false).unwrap();
        assert_eq!(files, vec![PathBuf::from("a/x.json")]);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn scan_reports_none_when_empty() {
        let root = temp_dir("scan_empty");
        assert!(scan_json_file(&root, true).is_none());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn multipart_parses_on_the_request_and_on_a_response() {
        let contract = r#"{
            "name": "Upload avatar",
            "method": "POST",
            "url": "https://h/u",
            "headers": [],
            "multipart": [
                { "name": "avatar", "filename": "photo.png", "contentType": "image/png", "required": true },
                { "name": "caption", "value": "my holiday" }
            ],
            "responses": [
                { "code": 200, "description": "ok", "multipart": [ { "name": "thumb", "filename": "t.png" } ] }
            ]
        }"#;
        assert!(validate(contract).is_ok());
        let parsed = json_get(contract, None).expect("parses");
        let parts = parsed.multipart.expect("request parts");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].filename.as_deref(), Some("photo.png"));
        assert_eq!(parts[0].content_type.as_deref(), Some("image/png"));
        assert!(parts[0].required);
        assert_eq!(parts[1].value, "my holiday");
        assert!(parts[1].filename.is_none());
        assert_eq!(
            parsed.responses[0]
                .multipart
                .as_ref()
                .expect("response parts")
                .len(),
            1
        );
    }

    #[test]
    fn a_request_setting_two_bodies_is_rejected() {
        let contract = r#"{
            "name": "x", "method": "POST", "url": "https://h", "headers": [],
            "request": { "a": 1 },
            "multipart": [ { "name": "f", "filename": "f.txt" } ],
            "responses": []
        }"#;
        let err = validate(contract).expect_err("two request bodies must be rejected");
        assert!(
            err.contains("request"),
            "message must name the request: {err}"
        );
    }

    #[test]
    fn a_response_setting_two_bodies_is_rejected_naming_its_code() {
        let contract = r#"{
            "name": "x", "method": "GET", "url": "https://h", "headers": [],
            "responses": [
                { "code": 200, "description": "ok" },
                { "code": 404, "description": "nope", "schema": { "a": 1 },
                  "multipart": [ { "name": "f", "filename": "f.txt" } ] }
            ]
        }"#;
        let err = validate(contract).expect_err("two response bodies must be rejected");
        // A contract with several responses has to say which one is wrong.
        assert!(err.contains("404"), "message must name the code: {err}");
    }

    #[test]
    fn a_contract_without_multipart_serializes_without_the_key() {
        // `skip_serializing_if` is what stops every existing file gaining a
        // `"multipart": null` line the first time it is opened and saved.
        let parsed = json_get(CONTRACT, None).expect("parses");
        let out = serde_json::to_string(&parsed).expect("serializes");
        assert!(!out.contains("multipart"), "unexpected key in: {out}");
    }

    #[test]
    fn load_for_edit_refuses_a_contract_that_parses_but_declares_two_bodies() {
        let two_bodies = r#"{
            "name": "x", "method": "POST", "url": "https://h", "headers": [],
            "request": { "a": 1 },
            "multipart": [ { "name": "f", "filename": "f.txt" } ],
            "responses": []
        }"#;
        // It parses, which is exactly why `json_get` alone is not enough here.
        assert!(json_get(two_bodies, None).is_ok());
        assert!(load_for_edit(two_bodies).is_err());
        assert!(load_for_edit(CONTRACT).is_ok());
    }

    fn gql(extra: &str) -> String {
        format!(
            r#"{{ "name": "g", "description": "", "method": "POST", "url": "http://x/api",
            "query": [], "headers": [], {extra} "responses": [] }}"#
        )
    }

    #[test]
    fn graphql_parses_and_round_trips_operation_name() {
        let src = gql(
            r#""graphql": { "query": "{ a }", "variables": { "x": 1 }, "operationName": "A" },"#,
        );
        let c: JsonContent = serde_json::from_str(&src).unwrap();
        let g = c.graphql.clone().unwrap();
        assert_eq!(g.query, "{ a }");
        assert_eq!(g.operation_name.as_deref(), Some("A"));
        assert!(
            serde_json::to_string(&c)
                .unwrap()
                .contains("\"operationName\"")
        );
        assert!(validate(&src).is_ok());
        let none: JsonContent = serde_json::from_str(&gql("")).unwrap();
        assert!(!serde_json::to_string(&none).unwrap().contains("graphql"));
    }

    fn ws(method: &str, extra: &str) -> String {
        format!(
            r#"{{ "name": "w", "description": "", "method": "{method}", "url": "ws://x/s",
            "query": [], "headers": [], {extra} "responses": [] }}"#
        )
    }

    #[test]
    fn websocket_round_trips() {
        let src = ws(
            "GET",
            r#""websocket": { "messages": [
                {"name":"a","type":"json","content":{"k":[1,"x"]}},
                {"name":"b","type":"text","content":"hi"}], "timeout_ms": 250 },"#,
        );
        let c: JsonContent = serde_json::from_str(&src).unwrap();
        let w = c.websocket.clone().unwrap();
        assert_eq!(w.messages.len(), 2);
        assert_eq!(w.messages[1].content, WsContent::Text("hi".into()));
        let before: serde_json::Value = serde_json::from_str(&src).unwrap();
        let after = serde_json::to_value(&c).unwrap();
        assert_eq!(after["websocket"], before["websocket"]);
        assert!(validate(&src).is_ok());
        let no_timeout = ws("GET", r#""websocket": { "messages": [] },"#);
        let c: JsonContent = serde_json::from_str(&no_timeout).unwrap();
        let out = serde_json::to_string(&c).unwrap();
        assert!(!out.contains("timeout_ms"));
        let none: JsonContent = serde_json::from_str(&ws("GET", "")).unwrap();
        assert!(!serde_json::to_string(&none).unwrap().contains("websocket"));
    }

    #[test]
    fn websocket_validate_rejects_bad_contracts() {
        for src in [
            ws("GET", r#""request": {"a":1}, "websocket": {},"#),
            ws("GET", r#""multipart": [{"name":"f"}], "websocket": {},"#),
            ws("GET", r#""graphql": {"query":"{ a }"}, "websocket": {},"#),
            ws("POST", r#""websocket": {},"#),
        ] {
            assert!(validate(&src).is_err(), "{src}");
        }
    }

    #[test]
    fn grpc_round_trips() {
        let g = |m: &str, extra: &str| ws(m, extra).replace("ws://", "grpc://");
        let src = g(
            "POST",
            r#""grpc": { "proto": "a.proto", "service": "p.S", "rpc": "R", "messages": [{"k":1}], "timeout_ms": 250 },"#,
        );
        let c: JsonContent = serde_json::from_str(&src).unwrap();
        assert_eq!(c.grpc.as_ref().unwrap().messages.len(), 1);
        let before: serde_json::Value = serde_json::from_str(&src).unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap()["grpc"], before["grpc"]);
        assert!(validate(&src).is_ok());
        let none: JsonContent = serde_json::from_str(&g("POST", "")).unwrap();
        assert!(!serde_json::to_string(&none).unwrap().contains("\"grpc\":"));
    }

    #[test]
    fn grpc_validate_rejects_bad_contracts() {
        let ok = r#""proto": "a.proto", "service": "p.S", "rpc": "R""#;
        for (m, extra) in [
            (
                "POST",
                format!(r#""request": {{"a":1}}, "grpc": {{{ok}}},"#),
            ),
            (
                "POST",
                format!(r#""multipart": [{{"name":"f"}}], "grpc": {{{ok}}},"#),
            ),
            (
                "POST",
                format!(r#""graphql": {{"query":"{{ a }}"}}, "grpc": {{{ok}}},"#),
            ),
            ("POST", format!(r#""websocket": {{}}, "grpc": {{{ok}}},"#)),
            ("GET", format!(r#""grpc": {{{ok}}},"#)),
            (
                "POST",
                r#""grpc": {"proto": " ", "service": "s", "rpc": "r"},"#.into(),
            ),
            (
                "POST",
                r#""grpc": {"proto": "p", "service": "", "rpc": "r"},"#.into(),
            ),
            (
                "POST",
                r#""grpc": {"proto": "p", "service": "s", "rpc": ""},"#.into(),
            ),
            (
                "POST",
                r#""grpc": {"proto": "p", "service": "s", "rpc": "r", "messages": [{}, 1]},"#
                    .into(),
            ),
        ] {
            assert!(validate(&ws(m, &extra)).is_err(), "{extra}");
        }
    }

    #[test]
    fn graphql_validate_rejects_bad_bodies() {
        for extra in [
            r#""request": {"a":1}, "graphql": { "query": "{ a }" },"#,
            r#""multipart": [{"name":"f"}], "graphql": { "query": "{ a }" },"#,
            r#""graphql": { "query": "  " },"#,
            r#""graphql": { "query": "{ a }", "variables": [1] },"#,
        ] {
            assert!(validate(&gql(extra)).is_err(), "{extra}");
        }
    }

    #[test]
    fn graphql_envelope_omits_absent_fields() {
        let g = GraphQL {
            query: "{ a }".into(),
            variables: None,
            operation_name: None,
        };
        assert_eq!(
            g.envelope(Clone::clone),
            serde_json::json!({ "query": "{ a }" })
        );
    }
}
