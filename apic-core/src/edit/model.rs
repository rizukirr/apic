//! Mutable working copy of a contract while it is being edited.
//!
//! Mirrors [`crate::json::JsonContent`] but stores free-text, numeric, and
//! example fields as raw `String` buffers so half-typed input is always a
//! valid in-memory state. Conversion to a real contract happens only on save.

use super::raw::{RawMembers, RawObject, array, object, quoted};
use crate::json::Method;

/// The GraphQL request body under edit. `variables` is raw JSON text, empty
/// for none, and `operation` is empty for no `operationName`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditGraphql {
    pub query: String,
    pub variables: String,
    pub operation: String,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

/// The WebSocket exchange under edit. `timeout_ms` is a whole number of
/// milliseconds, empty for the default.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditWebsocket {
    pub messages: Vec<EditWsMessage>,
    pub timeout_ms: String,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

/// The gRPC call under edit. Each message is pretty printed JSON text and
/// `timeout_ms` is a whole number of milliseconds, empty for the default.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EditGrpc {
    pub proto: String,
    pub service: String,
    pub rpc: String,
    pub messages: Vec<String>,
    pub timeout_ms: String,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

/// One WebSocket message under edit. `content` is raw text, pretty printed
/// JSON when `json` is set.
#[derive(Debug, Clone, PartialEq)]
pub struct EditWsMessage {
    pub name: String,
    pub json: bool,
    pub content: String,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

/// The whole contract under edit.
#[derive(Debug, Clone, PartialEq)]
pub struct EditModel {
    pub name: String,
    pub description: String, // empty => None
    pub method: Method,
    pub url: String,
    pub query: Vec<EditQuery>,
    pub headers: Vec<EditHeader>,
    pub request: Option<EditBody>,
    pub multipart: Vec<EditPart>, // empty => no multipart body
    pub graphql: Option<EditGraphql>,
    pub websocket: Option<EditWebsocket>,
    pub grpc: Option<EditGrpc>,
    pub responses: Vec<EditResponse>,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditHeader {
    pub name: String,
    pub value: String,
    pub required: bool,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditQuery {
    pub name: String,
    pub value: String,
    pub description: String, // empty => None
    pub required: bool,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditPart {
    pub name: String,
    pub value: String,
    pub filename: String, // empty => None, and a file part is one with a filename
    pub content_type: String, // empty => None
    pub description: String, // empty => None
    pub required: bool,
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditBody {
    pub example: String, // raw JSON text; empty => None
}

#[derive(Debug, Clone, PartialEq)]
pub struct EditResponse {
    pub code: String, // numeric text; parsed to u16 on save
    pub description: String,
    pub headers: Vec<EditHeader>,
    pub example: String,          // raw JSON text; empty => None
    pub multipart: Vec<EditPart>, // empty => no multipart body
    /// Members apic does not know, kept as written.
    pub extra: RawMembers,
}

impl EditBody {
    /// A request body with no example.
    pub fn empty() -> Self {
        EditBody {
            example: String::new(),
        }
    }
}

impl EditResponse {
    /// A new response shell defaulting to `200`, the most common code (editable).
    pub fn blank() -> Self {
        EditResponse {
            code: "200".to_string(),
            description: String::new(),
            headers: Vec::new(),
            example: String::new(),
            multipart: Vec::new(),
            extra: Vec::new(),
        }
    }
}

use crate::json::{Header, JsonContent, Part, Query, Response, WsContent, pretty_json};
use serde_json::Value;

/// Pretty-prints a JSON example value to raw text (4-space indent), or empty
/// string when absent. Mirrors the on-disk formatting.
fn example_to_text(value: Option<&Value>) -> String {
    match value {
        Some(v) => crate::template::render_pretty(v).unwrap_or_default(),
        None => String::new(),
    }
}

fn opt_to_string(opt: Option<String>) -> String {
    opt.unwrap_or_default()
}

/// Lifts contract parts into their editable form, mapping absent optional
/// strings to empty buffers the way `opt_to_string` does for every other
/// optional field on the model.
fn parts_in(parts: Vec<Part>) -> Vec<EditPart> {
    parts
        .into_iter()
        .map(|p| EditPart {
            name: p.name,
            value: p.value,
            filename: opt_to_string(p.filename),
            content_type: opt_to_string(p.content_type),
            description: opt_to_string(p.description),
            required: p.required,
            extra: Vec::new(),
        })
        .collect()
}

impl EditModel {
    /// Lifts a parsed contract into an editable working copy.
    pub fn from_contract(c: JsonContent) -> Self {
        EditModel {
            name: c.name,
            description: opt_to_string(c.description),
            method: c.method,
            url: c.url,
            query: c
                .query
                .into_iter()
                .map(|q: Query| EditQuery {
                    name: q.name,
                    value: q.value,
                    description: opt_to_string(q.description),
                    required: q.required,
                    extra: Vec::new(),
                })
                .collect(),
            headers: c
                .headers
                .into_iter()
                .map(|h: Header| EditHeader {
                    name: h.name,
                    value: h.value,
                    required: h.required,
                    extra: Vec::new(),
                })
                .collect(),
            request: c.request.map(|body: Value| EditBody {
                example: example_to_text(Some(&body)),
            }),
            multipart: c.multipart.map(parts_in).unwrap_or_default(),
            graphql: c.graphql.map(|g| EditGraphql {
                query: g.query,
                variables: example_to_text(g.variables.as_ref()),
                operation: opt_to_string(g.operation_name),
                extra: Vec::new(),
            }),
            websocket: c.websocket.map(|w| EditWebsocket {
                messages: w
                    .messages
                    .into_iter()
                    .map(|msg| match msg.content {
                        WsContent::Json(v) => EditWsMessage {
                            name: msg.name,
                            json: true,
                            content: example_to_text(Some(&v)),
                            extra: Vec::new(),
                        },
                        WsContent::Text(t) => EditWsMessage {
                            name: msg.name,
                            json: false,
                            content: t,
                            extra: Vec::new(),
                        },
                    })
                    .collect(),
                timeout_ms: w.timeout_ms.map(|t| t.to_string()).unwrap_or_default(),
                extra: Vec::new(),
            }),
            grpc: c.grpc.map(|g| EditGrpc {
                proto: g.proto,
                service: g.service,
                rpc: g.rpc,
                messages: g
                    .messages
                    .iter()
                    .map(|v| example_to_text(Some(v)))
                    .collect(),
                timeout_ms: g.timeout_ms.map(|t| t.to_string()).unwrap_or_default(),
                extra: Vec::new(),
            }),
            responses: c
                .responses
                .into_iter()
                .map(|r: Response| EditResponse {
                    code: r.code.to_string(),
                    description: r.description,
                    headers: r
                        .headers
                        .into_iter()
                        .map(|h: Header| EditHeader {
                            name: h.name,
                            value: h.value,
                            required: h.required,
                            extra: Vec::new(),
                        })
                        .collect(),
                    example: example_to_text(r.schema.as_ref()),
                    multipart: r.multipart.map(parts_in).unwrap_or_default(),
                    extra: Vec::new(),
                })
                .collect(),
            extra: Vec::new(),
        }
    }

    /// Reads a contract file for editing, refusing one that does not validate.
    ///
    /// Bodies keep the file's own text, so numbers stay as written, and each
    /// object keeps the members apic does not know in its `extra`.
    ///
    /// # Errors
    ///
    /// Returns the validation message, or the parse error as text.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let mut model = Self::from_contract(crate::json::load_for_edit(text)?);
        model.keep_raw(text);
        Ok(model)
    }

    /// Fills the bodies and every `extra` from `text`, the document this model
    /// was just parsed from, so arrays line up by position.
    fn keep_raw(&mut self, text: &str) {
        let mut root = RawObject::parse(text);
        if let (Some(body), Some(raw)) = (&mut self.request, root.take("request")) {
            body.example = pretty_json(&raw);
        }
        for (q, raw) in self.query.iter_mut().zip(root.take_items("query")) {
            q.extra = RawObject::parse(&raw).unknown(&["name", "value", "description", "required"]);
        }
        keep_raw_headers(&mut self.headers, root.take_items("headers"));
        keep_raw_parts(&mut self.multipart, root.take_items("multipart"));
        if let (Some(g), Some(raw)) = (&mut self.graphql, root.take("graphql")) {
            let mut raw = RawObject::parse(&raw);
            g.variables = body_text(raw.take("variables"));
            g.extra = raw.unknown(&["query", "operationName"]);
        }
        if let (Some(w), Some(raw)) = (&mut self.websocket, root.take("websocket")) {
            let mut raw = RawObject::parse(&raw);
            for (msg, raw) in w.messages.iter_mut().zip(raw.take_items("messages")) {
                let mut raw = RawObject::parse(&raw);
                if let (true, Some(content)) = (msg.json, raw.take("content")) {
                    msg.content = pretty_json(&content);
                }
                msg.extra = raw.unknown(&["name", "type", "content"]);
            }
            w.extra = raw.unknown(&["timeout_ms"]);
        }
        if let (Some(g), Some(raw)) = (&mut self.grpc, root.take("grpc")) {
            let mut raw = RawObject::parse(&raw);
            for (msg, raw) in g.messages.iter_mut().zip(raw.take_items("messages")) {
                *msg = pretty_json(&raw);
            }
            g.extra = raw.unknown(&["proto", "service", "rpc", "timeout_ms"]);
        }
        for (r, raw) in self.responses.iter_mut().zip(root.take_items("responses")) {
            let mut raw = RawObject::parse(&raw);
            r.example = body_text(raw.take("schema"));
            keep_raw_headers(&mut r.headers, raw.take_items("headers"));
            keep_raw_parts(&mut r.multipart, raw.take_items("multipart"));
            r.extra = raw.unknown(&["code", "description"]);
        }
        self.extra = root.unknown(&[
            "name",
            "description",
            "method",
            "url",
            "request",
            "graphql",
            "websocket",
            "grpc",
        ]);
    }
}

/// The edit buffer for an optional body: empty when absent or `null`.
fn body_text(raw: Option<String>) -> String {
    raw.filter(|text| text != "null")
        .map(|text| pretty_json(&text))
        .unwrap_or_default()
}

fn keep_raw_headers(headers: &mut [EditHeader], raw: Vec<String>) {
    for (h, raw) in headers.iter_mut().zip(raw) {
        h.extra = RawObject::parse(&raw).unknown(&["name", "value", "required"]);
    }
}

fn keep_raw_parts(parts: &mut [EditPart], raw: Vec<String>) {
    for (p, raw) in parts.iter_mut().zip(raw) {
        p.extra = RawObject::parse(&raw).unknown(&[
            "name",
            "value",
            "filename",
            "contentType",
            "description",
            "required",
        ]);
    }
}

use std::path::Path;

fn str_opt(s: &str) -> Option<&str> {
    if s.trim().is_empty() { None } else { Some(s) }
}

/// Checks that a raw example buffer is valid JSON and returns its text, or
/// `None` when blank. Returns a contextual error (mentioning "example") on
/// malformed input.
fn checked_example(raw: &str, ctx: &str) -> Result<Option<String>, String> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str::<Value>(raw)
        .map(|_| Some(raw.to_string()))
        .map_err(|err| format!("{ctx} example is not valid JSON: {err}"))
}

/// The text of a timeout buffer's number, or `None` when blank.
fn timeout_out(raw: &str, ctx: &str) -> Result<Option<String>, String> {
    str_opt(raw)
        .map(|t| {
            t.trim()
                .parse::<u64>()
                .map(|t| t.to_string())
                .map_err(|_| format!("{ctx} timeout '{t}' is not a whole number of milliseconds"))
        })
        .transpose()
}

/// Serializes editable headers back to a `headers` array.
fn headers_out(headers: &[EditHeader]) -> String {
    array(headers.iter().map(|h| {
        object(
            vec![
                ("name", quoted(&h.name)),
                ("value", quoted(&h.value)),
                ("required", h.required.to_string()),
            ],
            &h.extra,
        )
    }))
}

/// Serializes editable parts back to a `multipart` array, omitting each
/// optional string whose buffer is blank so a part never gains an empty key.
fn parts_out(parts: &[EditPart]) -> String {
    array(parts.iter().map(|p| {
        let mut m = vec![("name", quoted(&p.name))];
        if let Some(v) = str_opt(&p.value) {
            m.push(("value", quoted(v)));
        }
        m.push(("required", p.required.to_string()));
        if let Some(f) = str_opt(&p.filename) {
            m.push(("filename", quoted(f)));
        }
        if let Some(c) = str_opt(&p.content_type) {
            m.push(("contentType", quoted(c)));
        }
        if let Some(d) = str_opt(&p.description) {
            m.push(("description", quoted(d)));
        }
        object(m, &p.extra)
    }))
}

impl EditModel {
    /// Serializes the model to a pretty, valid contract string.
    ///
    /// The document is put together as text, so a body keeps its numbers as
    /// typed. Every object ends with its `extra` members.
    ///
    /// Returns `Err` (never panics) when an example buffer is malformed JSON, a
    /// response code is non-numeric, or the assembled document fails contract
    /// validation. The error is suitable for display in a status line or a CLI error.
    pub fn to_json(&self) -> Result<String, String> {
        let mut root = vec![("name", quoted(&self.name))];
        if let Some(d) = str_opt(&self.description) {
            root.push(("description", quoted(d)));
        }
        root.push(("method", quoted(&crate::json::method_str(&self.method))));
        root.push(("url", quoted(&self.url)));

        if !self.query.is_empty() {
            let query = self.query.iter().map(|q| {
                let mut m = vec![
                    ("name", quoted(&q.name)),
                    ("value", quoted(&q.value)),
                    ("required", q.required.to_string()),
                ];
                if let Some(d) = str_opt(&q.description) {
                    m.push(("description", quoted(d)));
                }
                object(m, &q.extra)
            });
            root.push(("query", array(query)));
        }

        // headers (always present, possibly empty array)
        root.push(("headers", headers_out(&self.headers)));

        // request (optional): the raw body value written directly under
        // `request`, only when there is one (an empty buffer is not persisted).
        if let Some(req) = &self.request
            && let Some(body) = checked_example(&req.example, "request")?
        {
            root.push(("request", body));
        }

        // multipart (optional): omitted when empty, the same way `query` is,
        // so a contract that has no parts never gains the key.
        if !self.multipart.is_empty() {
            root.push(("multipart", parts_out(&self.multipart)));
        }

        // graphql (optional): written whenever the request is a GraphQL body,
        // so an empty query is caught by `validate` instead of dropped.
        if let Some(g) = &self.graphql {
            let mut m = vec![("query", quoted(&g.query))];
            if let Some(vars) = checked_example(&g.variables, "graphql variables")? {
                m.push(("variables", vars));
            }
            if let Some(op) = str_opt(&g.operation) {
                m.push(("operationName", quoted(op.trim())));
            }
            root.push(("graphql", object(m, &g.extra)));
        }

        // websocket (optional): written whenever the request is a WebSocket
        // body, so validation sees it.
        if let Some(w) = &self.websocket {
            let mut messages = Vec::new();
            for (i, msg) in w.messages.iter().enumerate() {
                let (kind, content) = if msg.json {
                    serde_json::from_str::<Value>(&msg.content).map_err(|err| {
                        format!(
                            "websocket message #{} `{}` is not valid JSON: {err}",
                            i + 1,
                            msg.name
                        )
                    })?;
                    ("json", msg.content.clone())
                } else {
                    ("text", quoted(&msg.content))
                };
                let m = vec![
                    ("name", quoted(&msg.name)),
                    ("type", quoted(kind)),
                    ("content", content),
                ];
                messages.push(object(m, &msg.extra));
            }
            let mut m = vec![("messages", array(messages))];
            if let Some(t) = timeout_out(&w.timeout_ms, "websocket")? {
                m.push(("timeout_ms", t));
            }
            root.push(("websocket", object(m, &w.extra)));
        }

        // grpc (optional): written whenever the request is a gRPC body, so
        // validation sees it. Each message must be a JSON object.
        if let Some(g) = &self.grpc {
            for (i, text) in g.messages.iter().enumerate() {
                if !serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_object()) {
                    return Err(format!("grpc message #{} is not a JSON object", i + 1));
                }
            }
            let mut m = vec![
                ("proto", quoted(&g.proto)),
                ("service", quoted(&g.service)),
                ("rpc", quoted(&g.rpc)),
                ("messages", array(g.messages.iter().cloned())),
            ];
            if let Some(t) = timeout_out(&g.timeout_ms, "grpc")? {
                m.push(("timeout_ms", t));
            }
            root.push(("grpc", object(m, &g.extra)));
        }

        // responses (always present, possibly empty)
        let mut responses = Vec::new();
        for (i, r) in self.responses.iter().enumerate() {
            let code: u16 = r.code.trim().parse().map_err(|_| {
                format!(
                    "response #{}: status code '{}' is not a number (e.g. 200)",
                    i + 1,
                    r.code
                )
            })?;
            let mut m = vec![
                ("code", code.to_string()),
                ("description", quoted(&r.description)),
            ];
            if !r.headers.is_empty() {
                m.push(("headers", headers_out(&r.headers)));
            }
            if let Some(body) = checked_example(&r.example, &format!("response {code}"))? {
                m.push(("schema", body));
            }
            if !r.multipart.is_empty() {
                m.push(("multipart", parts_out(&r.multipart)));
            }
            responses.push(object(m, &r.extra));
        }
        root.push(("responses", array(responses)));

        let contract = pretty_json(&object(root, &self.extra));
        crate::json::validate(&contract).map_err(|err| format!("invalid contract: {err}"))?;
        Ok(contract)
    }

    /// Serializes and writes the contract to `path`, creating parent dirs.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let contract = self.to_json()?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create {}: {err}", parent.display()))?;
        }
        std::fs::write(path, contract)
            .map_err(|err| format!("failed to write {}: {err}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::json_get;

    const FULL: &str = r#"{
        "name": "login",
        "description": "Log a user in",
        "method": "POST",
        "url": "https://api.example.com/auth/{id}",
        "query": [{ "name": "page", "value": "1", "description": "Page", "required": true }],
        "headers": [{ "name": "Content-Type", "value": "application/json", "required": true }],
        "request": { "user": { "email": "a@b.c" } },
        "responses": [{ "code": 200, "description": "ok", "schema": { "token": "x" } }]
    }"#;

    #[test]
    fn websocket_round_trips_and_reports_save_errors() {
        const WS: &str = r#"{
            "name": "w", "method": "GET", "url": "ws://h/s", "headers": [],
            "websocket": { "messages": [
                {"name":"a","type":"json","content":{"k":1}},
                {"name":"b","type":"text","content":"hi"}], "timeout_ms": 250 },
            "responses": []
        }"#;
        let mut m = EditModel::from_contract(json_get(WS, None).unwrap());
        let w = m.websocket.clone().unwrap();
        assert!(w.messages[0].json && w.messages[0].content.contains("\"k\": 1"));
        assert!(!w.messages[1].json);
        assert_eq!(w.timeout_ms, "250");
        let out: Value = serde_json::from_str(&m.to_json().unwrap()).unwrap();
        let orig: Value = serde_json::from_str(WS).unwrap();
        assert_eq!(out["websocket"], orig["websocket"]);

        m.websocket.as_mut().unwrap().timeout_ms.clear();
        let out: Value = serde_json::from_str(&m.to_json().unwrap()).unwrap();
        assert!(out["websocket"].get("timeout_ms").is_none());

        m.websocket.as_mut().unwrap().timeout_ms = "soon".into();
        assert!(m.to_json().unwrap_err().contains("timeout"));
        m.websocket.as_mut().unwrap().timeout_ms.clear();
        m.websocket.as_mut().unwrap().messages[0].content = "{nope".into();
        assert!(m.to_json().unwrap_err().contains("`a`"));
    }

    #[test]
    fn grpc_round_trips_and_reports_save_errors() {
        const G: &str = r#"{
            "name": "g", "method": "POST", "url": "http://h:50051", "headers": [],
            "grpc": { "proto": "p.proto", "service": "pkg.Svc", "rpc": "Call",
                "messages": [{"a":1},{"b":"x"}], "timeout_ms": 250 },
            "responses": []
        }"#;
        let mut m = EditModel::from_contract(json_get(G, None).unwrap());
        let g = m.grpc.clone().unwrap();
        assert_eq!(g.messages.len(), 2);
        assert!(g.messages[0].contains("\"a\": 1"));
        assert_eq!(g.timeout_ms, "250");
        let out: Value = serde_json::from_str(&m.to_json().unwrap()).unwrap();
        let orig: Value = serde_json::from_str(G).unwrap();
        assert_eq!(out["grpc"], orig["grpc"]);

        m.grpc.as_mut().unwrap().timeout_ms.clear();
        let out: Value = serde_json::from_str(&m.to_json().unwrap()).unwrap();
        assert!(out["grpc"].get("timeout_ms").is_none());

        m.grpc.as_mut().unwrap().timeout_ms = "soon".into();
        assert!(m.to_json().unwrap_err().contains("timeout"));
        m.grpc.as_mut().unwrap().timeout_ms.clear();
        m.grpc.as_mut().unwrap().messages[1] = "[1]".into();
        assert!(m.to_json().unwrap_err().contains("#2"));
        m.grpc.as_mut().unwrap().messages[1] = "{nope".into();
        assert!(m.to_json().unwrap_err().contains("#2"));
    }

    /// Every object apic models, each with an unknown key, and numbers a
    /// `Value` cannot hold as written.
    const UNKNOWN: &str = r#"{
        "owner": { "team": "core", "id": 12345678901234567890123 },
        "name": "n", "method": "POST", "url": "https://h",
        "query": [{ "name": "q", "value": "1", "x-query": 1.50 }],
        "headers": [{ "name": "A", "value": "1", "x-a": "a" }, { "name": "B", "value": "2", "x-b": ["b"] }],
        "responses": [{
            "code": 200, "description": "ok", "x-response": null,
            "headers": [{ "name": "R", "value": "1", "x-r": true }],
            "multipart": [{ "name": "p", "value": "1", "x-part": {} }]
        }]
    }"#;

    /// `UNKNOWN` with the request body `body`, as `"key": value` text.
    fn unknown_with(method: &str, body: &str) -> String {
        UNKNOWN.replacen(
            r#""method": "POST","#,
            &format!(r#""method": "{method}", {body},"#),
            1,
        )
    }

    /// Edits `text` without a change and returns the saved text with all
    /// whitespace removed.
    fn resaved(text: &str) -> String {
        let out = EditModel::from_json(text).unwrap().to_json().unwrap();
        out.split_whitespace().collect()
    }

    #[test]
    fn unknown_keys_stay_in_their_object() {
        let out = resaved(UNKNOWN);
        for kept in [
            r#"{"name":"q","value":"1","required":false,"x-query":1.50}"#,
            r#"{"name":"A","value":"1","required":false,"x-a":"a"}"#,
            r#"{"name":"B","value":"2","required":false,"x-b":["b"]}"#,
            r#"{"name":"R","value":"1","required":false,"x-r":true}"#,
            r#"{"name":"p","value":"1","required":false,"x-part":{}}"#,
            r#"],"x-response":null}"#,
            r#"],"owner":{"team":"core","id":12345678901234567890123}}"#,
        ] {
            assert!(out.contains(kept), "{kept} not in {out}");
        }
    }

    #[test]
    fn unknown_keys_and_numbers_stay_in_every_body() {
        const N: &str = r#"{"a":12345678901234567890123,"b":[1.50,1e3]}"#;
        for (method, body) in [
            ("POST", format!(r#""request":{N}"#)),
            (
                "POST",
                format!(r#""multipart":[{{"name":"m","value":"1","required":true,"x-m":{N}}}]"#),
            ),
            (
                "POST",
                format!(r#""graphql":{{"query":"{{a}}","variables":{N},"x-g":{N}}}"#),
            ),
            (
                "GET",
                format!(
                    r#""websocket":{{"messages":[{{"name":"m","type":"json","content":{N},"x-m":{N}}},{{"name":"t","type":"text","content":"1.50","x-t":1}}],"timeout_ms":5,"x-w":{N}}}"#
                ),
            ),
            (
                "POST",
                format!(
                    r#""grpc":{{"proto":"p","service":"s","rpc":"r","messages":[{N}],"timeout_ms":5,"x-g":{N}}}"#
                ),
            ),
        ] {
            let out = resaved(&unknown_with(method, &body));
            assert!(out.contains(&body), "{body} not in {out}");
        }
        let schema = format!(r#""schema":{N}"#);
        let text = FULL.replace(r#""schema": { "token": "x" }"#, &schema);
        assert!(resaved(&text).contains(&schema));
    }

    #[test]
    fn an_unknown_key_goes_with_its_header() {
        let mut m = EditModel::from_json(UNKNOWN).unwrap();
        m.headers.remove(0);
        let out = m.to_json().unwrap();
        assert!(!out.contains("x-a") && out.contains("x-b"), "{out}");
    }

    #[test]
    fn from_json_refuses_what_validate_refuses() {
        let two = UNKNOWN.replacen('{', r#"{ "request": {}, "graphql": { "query": "{a}" },"#, 1);
        assert_eq!(
            EditModel::from_json(&two).unwrap_err(),
            crate::json::validate(&two).unwrap_err()
        );
    }

    /// A `null` body is no body, and serde reads a header from an array too.
    #[test]
    fn from_json_takes_null_bodies_and_array_objects() {
        let text = r#"{ "name": "n", "method": "GET", "url": "u", "request": null,
            "headers": [["A", "1", true]],
            "responses": [{ "code": 200, "description": "", "schema": null }] }"#;
        let m = EditModel::from_json(text).unwrap();
        assert!(m.request.is_none() && m.responses[0].example.is_empty());
        assert_eq!(m.headers[0].name, "A");
        assert!(m.to_json().is_ok());
    }

    #[test]
    fn from_contract_lifts_all_fields() {
        // A dedicated contract, not `FULL`: it adds a `multipart` array on the
        // request and on a response so both arrive on the model, without
        // disturbing `FULL`'s use by the other tests below.
        const WITH_MULTIPART: &str = r#"{
            "name": "login",
            "description": "Log a user in",
            "method": "POST",
            "url": "https://api.example.com/auth/{id}",
            "query": [{ "name": "page", "value": "1", "description": "Page", "required": true }],
            "headers": [{ "name": "Content-Type", "value": "application/json", "required": true }],
            "request": { "user": { "email": "a@b.c" } },
            "multipart": [{ "name": "avatar", "value": "", "filename": "photo.png", "contentType": "image/png", "required": true }],
            "responses": [{ "code": 200, "description": "ok", "schema": { "token": "x" },
                "multipart": [{ "name": "thumb", "value": "", "filename": "t.png", "required": false }] }]
        }"#;
        let contract = json_get(WITH_MULTIPART, None).unwrap();
        let m = EditModel::from_contract(contract);

        assert_eq!(m.name, "login");
        assert_eq!(m.description, "Log a user in");
        assert_eq!(m.method, Method::POST);
        assert_eq!(m.url, "https://api.example.com/auth/{id}");
        assert_eq!(m.query[0].name, "page");
        assert_eq!(m.query[0].value, "1");
        assert_eq!(m.headers[0].name, "Content-Type");

        let req = m.request.as_ref().unwrap();
        // example is pretty-printed raw text containing the key
        assert!(req.example.contains("\"email\""));

        assert_eq!(m.multipart[0].name, "avatar");
        assert_eq!(m.multipart[0].filename, "photo.png");

        assert_eq!(m.responses[0].code, "200");
        assert!(m.responses[0].example.contains("\"token\""));
        assert_eq!(m.responses[0].multipart[0].filename, "t.png");
    }

    #[test]
    fn roundtrip_preserves_contract() {
        let contract = json_get(FULL, None).unwrap();
        let model = EditModel::from_contract(contract);
        let json = model.to_json().expect("valid model serializes");
        // Re-parse: the produced JSON must be a valid contract with the same shape.
        let back = json_get(&json, None).unwrap();
        assert_eq!(back.name, "login");
        assert_eq!(back.url, "https://api.example.com/auth/{id}");
        assert_eq!(back.query[0].value, "1");
        assert!(back.headers[0].required);
        assert!(back.query[0].required);
        assert_eq!(back.responses[0].code, 200);
        assert_eq!(back.request.unwrap()["user"]["email"], "a@b.c");
    }

    #[test]
    fn invalid_example_is_rejected() {
        let contract = json_get(FULL, None).unwrap();
        let mut model = EditModel::from_contract(contract);
        model.responses[0].example = "{ not json".to_string();
        let err = model.to_json().unwrap_err();
        assert!(err.to_lowercase().contains("example"));
    }

    #[test]
    fn empty_request_body_is_omitted() {
        let contract = json_get(FULL, None).unwrap();
        let mut model = EditModel::from_contract(contract);
        model.request.as_mut().unwrap().example = String::new();
        let json = model.to_json().unwrap();
        let back = json_get(&json, None).unwrap();
        // A request body with no example is dropped entirely.
        assert!(back.request.is_none());
    }

    #[test]
    fn non_numeric_response_code_is_rejected() {
        let contract = json_get(FULL, None).unwrap();
        let mut model = EditModel::from_contract(contract);
        model.responses[0].code = "2xx".to_string();
        let err = model.to_json().unwrap_err();
        assert!(err.to_lowercase().contains("code"));
    }

    #[test]
    fn roundtrip_preserves_multipart_parts() {
        // `to_json` builds its map by hand rather than serializing
        // `JsonContent`, so a key it was never taught about is dropped in
        // silence. This is the check that catches that.
        let contract = r#"{
            "name": "Upload avatar",
            "method": "POST",
            "url": "https://h/u",
            "headers": [],
            "multipart": [
                { "name": "avatar", "value": "", "filename": "photo.png", "contentType": "image/png", "required": true },
                { "name": "caption", "value": "my holiday", "required": false }
            ],
            "responses": [
                { "code": 200, "description": "ok",
                  "multipart": [ { "name": "thumb", "value": "", "filename": "t.png", "required": false } ] }
            ]
        }"#;
        let model =
            EditModel::from_contract(crate::json::json_get(contract, None).expect("parses"));
        let out = model.to_json().expect("serializes");
        let back = crate::json::json_get(&out, None).expect("reparses");

        let parts = back.multipart.expect("request parts survived");
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].name, "avatar");
        assert_eq!(parts[0].filename.as_deref(), Some("photo.png"));
        assert_eq!(parts[0].content_type.as_deref(), Some("image/png"));
        assert!(parts[0].required);
        assert_eq!(parts[1].value, "my holiday");
        assert!(parts[1].filename.is_none());
        assert!(parts[1].content_type.is_none());

        let rparts = back.responses[0]
            .multipart
            .as_ref()
            .expect("response parts survived");
        assert_eq!(rparts[0].filename.as_deref(), Some("t.png"));
    }

    #[test]
    fn example_contracts_roundtrip_without_gaining_a_multipart_key() {
        // The real contracts people have on disk, not a synthetic fixture. A
        // wrong `skip_serializing_if` or an unconditional insert would add a
        // multipart key to every one of them on first save.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../example");
        let paths = crate::json::scan_json_file(&dir, true).expect("example contracts found");
        assert!(
            !paths.is_empty(),
            "no example contracts under {}",
            dir.display()
        );
        for path in paths {
            let text = std::fs::read_to_string(&path).expect("readable");
            let model = EditModel::from_contract(
                crate::json::json_get(&text, None)
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display())),
            );
            let out = model
                .to_json()
                .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(
                text.contains("\"graphql\"") || !out.contains("graphql"),
                "{} gained a graphql key",
                path.display()
            );
            let had_multipart = text.contains("\"multipart\"");
            assert!(
                had_multipart || !out.contains("multipart"),
                "{} gained a multipart key",
                path.display()
            );
            crate::json::validate(&out)
                .unwrap_or_else(|e| panic!("{} no longer validates: {e}", path.display()));
        }
    }

    #[test]
    fn a_file_part_is_written_without_an_empty_value() {
        // A file part has no text value, and writing `"value": ""` puts a
        // field in the file that means nothing and reads as if the part had
        // an empty text value.
        let contract = r#"{
            "name": "x", "method": "POST", "url": "https://h", "headers": [],
            "multipart": [{ "name": "avatar", "filename": "a.png", "required": true }],
            "responses": []
        }"#;
        let model =
            EditModel::from_contract(crate::json::json_get(contract, None).expect("parses"));
        let out = model.to_json().expect("serializes");
        assert!(!out.contains("\"value\""), "empty value was written: {out}");

        // The part itself still has to survive the omission.
        let back = crate::json::json_get(&out, None).expect("reparses");
        let parts = back.multipart.expect("parts survived");
        assert_eq!(parts[0].filename.as_deref(), Some("a.png"));
        assert!(parts[0].required);
    }

    #[test]
    fn graphql_body_roundtrips() {
        let text = r#"{ "name": "g", "method": "POST", "url": "https://x.test/graphql", "headers": [],
            "graphql": { "query": "query Q { a }", "variables": { "id": 1 }, "operationName": "Q" },
            "responses": [{ "code": 200, "description": "ok" }] }"#;
        let model = EditModel::from_contract(crate::json::json_get(text, None).unwrap());
        let g = model.graphql.clone().expect("graphql loaded");
        assert_eq!(g.query, "query Q { a }");
        assert_eq!(g.operation, "Q");
        let out = model.to_json().expect("serializes");
        let back = EditModel::from_contract(crate::json::json_get(&out, None).unwrap());
        assert_eq!(back.graphql, model.graphql);
        assert!(back.request.is_none());
    }

    #[test]
    fn graphql_non_object_variables_fail_to_save() {
        let mut m = EditModel::from_contract(
            crate::json::json_get(
                r#"{ "name": "g", "method": "POST", "url": "https://x.test/g", "headers": [],
                "graphql": { "query": "{ a }" }, "responses": [{ "code": 200, "description": "ok" }] }"#,
                None,
            )
            .unwrap(),
        );
        m.graphql.as_mut().unwrap().variables = "[1]".into();
        assert!(m.to_json().is_err() || crate::json::validate(&m.to_json().unwrap()).is_err());
    }
}
