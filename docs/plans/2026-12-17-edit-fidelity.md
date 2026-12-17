# edit-fidelity: Implementation Plan

**Spec:** docs/specs/2026-12-17-edit-fidelity-design.md
**Goal:** An edit keeps unknown keys and numbers as written, and `apic validate` lets a contract leave out an optional template header.
**Architecture:** `EditModel::from_json` parses a contract as before, then reads the same text as raw JSON slices to fill the body buffers and an `extra` list of unknown members on each edited object. `to_json` assembles the contract as text and pretty prints it, so no body passes through a `Value` on the way out. `check_headers` skips a template header marked `"required": false`.

## Global constraints
- No new dependency. Turning on the `raw_value` feature of `serde_json`, which is already a dependency, is allowed.
- A contract with no unknown key and only ordinary numbers is written with the bytes it was written with before. Every file under `example/` covers it.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose.

Each task's change is given as a patch against the tree the task starts from. Both patches were applied, built and tested in a scratch copy. Save the block's content to a file outside the worktree and run `git apply` on it, or make the same edits by hand.

### Task 1: an edit keeps unknown keys and numbers → verify: `cargo test --workspace unknown_key`, `cargo test --workspace from_json` and `cargo test -p apic-cli --test cli edit_` exit 0 with at least 1 test passing in each, `cargo test --workspace` exits 0, and `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` exit 0

**Blocked by:** none

**Files:**
- Create: `apic-core/src/edit/raw.rs`
- Modify: `apic-core/Cargo.toml`
- Modify: `Cargo.lock` (only if cargo rewrites it, `raw_value` brings in no crate)
- Modify: `apic-core/src/edit/mod.rs`
- Modify: `apic-core/src/edit/model.rs`
- Modify: `apic-core/src/edit/action.rs`
- Modify: `apic-gui/src/features/contracts/data/files.rs`
- Modify: `apic-gui/src/features/contracts/ui/state.rs` (test only)
- Modify: `apic-gui/src/features/contracts/ui/view/editor.rs`
- Modify: `apic-gui/src/features/git/domain/diff.rs`
- Modify: `src/cli.rs`
- Modify: `src/flags.rs`
- Modify: `tests/cli.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: Add the two tests of the patch's `tests/cli.rs` part and run `cargo test -p apic-cli --test cli edit_keeps`. Both fail. The unit tests call `from_json`, so they compile only after Step 2.
- [x] Step 2: Apply the rest of the patch:

~~~~diff
diff --git a/CHANGELOG.md b/CHANGELOG.md
index 501f5b8..3428786 100644
--- a/CHANGELOG.md
+++ b/CHANGELOG.md
@@ -14,6 +14,10 @@ and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0
 - `apic convert --bruno <dir>` imports a Bruno collection folder, in the `.bru` or the YAML OpenCollection format, as one contract per HTTP or GraphQL request in the same folders. Collection and folder headers and bearer auth are carried into each contract, and the collection's environments are written to `.apic/env`, with secret names in `<env>.local.toml` to fill in. Scripts, tests, assertions, other auth modes, gRPC requests without a proto file, form-urlencoded and file bodies are left out with a warning. COMMAND.md lists what is mapped.
 - GraphQL contracts. A request can carry a `graphql` body with a `query`, `variables` and an operation name instead of a JSON or multipart one. `apic create` and `apic edit` author it with `--graphql`, `--variables` and `--operation`, `apic read` and `apic send --dry-run` show it, and `apic send` and `apic check` post it as the standard JSON envelope with `$name` filled in the variables only. The desktop GUI edits it with a GraphQL option in the body-type dropdown, and Postman and OpenAPI exports carry it.
 
+### Fixed
+
+- `apic edit` and the GUI keep the keys of a contract they do not know, at every level, and write numbers in bodies as they were written. Before, unknown keys were dropped and an integer past 64 bits was rounded.
+
 ## [1.2.1] - 2026-11-30
 
 An agent skill release. The skill that `apic skill` prints and installs now has the agent set up the project template before writing contracts, and lists the checks a production-ready contract must pass. The CLI, the GUI and the contract format are unchanged.
diff --git a/COMMAND.md b/COMMAND.md
index d259e4b..21709cb 100644
--- a/COMMAND.md
+++ b/COMMAND.md
@@ -51,6 +51,8 @@ changes only the fields the flags name, leaving the rest of the contract as it
 is. The result is validated before it is written, and on success it prints
 `updated <path>`. An ambiguous query fails and lists the candidates.
 
+Keys apic does not know stay in the object that holds them, after the known ones, and numbers in bodies stay as written, however large.
+
 The same flags work on `apic create`:
 
 - `<url>`, the request URL. A `?a=1&b=2` query string is split off into query
diff --git a/apic-core/Cargo.toml b/apic-core/Cargo.toml
index 3cf7954..0c3b367 100644
--- a/apic-core/Cargo.toml
+++ b/apic-core/Cargo.toml
@@ -10,7 +10,7 @@ repository = "https://github.com/rizukirr/apic"
 
 [dependencies]
 serde = { version = "1.0.229", features = ["derive"] }
-serde_json = { version = "1.0.151", features = ["preserve_order"] }
+serde_json = { version = "1.0.151", features = ["preserve_order", "raw_value"] }
 toml = "1.1.2"
 walkdir = "2.5.0"
 ureq = "3.5.1"
diff --git a/apic-core/src/edit/action.rs b/apic-core/src/edit/action.rs
index 8be5ec1..9012783 100644
--- a/apic-core/src/edit/action.rs
+++ b/apic-core/src/edit/action.rs
@@ -230,6 +230,7 @@ fn add(model: &mut EditModel, field: &Field) -> bool {
             value: String::new(),
             description: String::new(),
             required: false,
+            extra: Vec::new(),
         }),
         Field::ResponseHeaderAdd(r) => {
             if let Some(resp) = model.responses.get_mut(*r) {
@@ -237,6 +238,7 @@ fn add(model: &mut EditModel, field: &Field) -> bool {
                     name: String::new(),
                     value: String::new(),
                     required: false,
+                    extra: Vec::new(),
                 });
             }
         }
@@ -244,6 +246,7 @@ fn add(model: &mut EditModel, field: &Field) -> bool {
             name: String::new(),
             value: String::new(),
             required: false,
+            extra: Vec::new(),
         }),
         Field::ResponseAdd => model.responses.push(EditResponse::blank()),
         Field::PartAdd(loc) => match parts_mut(model, loc) {
@@ -254,6 +257,7 @@ fn add(model: &mut EditModel, field: &Field) -> bool {
                 content_type: String::new(),
                 description: String::new(),
                 required: false,
+                extra: Vec::new(),
             }),
             None => return false,
         },
diff --git a/apic-core/src/edit/mod.rs b/apic-core/src/edit/mod.rs
index bc9d509..1a451c6 100644
--- a/apic-core/src/edit/mod.rs
+++ b/apic-core/src/edit/mod.rs
@@ -2,7 +2,7 @@
 //! any front-end can apply to it.
 //!
 //! - [`model`] holds [`EditModel`], the free-text working copy of a contract and
-//!   its `from_contract`/`to_json`/`save` conversions.
+//!   its `from_json`/`from_contract`/`to_json`/`save` conversions.
 //! - [`address`] holds [`Field`]/[`BodyLoc`], the UI-agnostic way to point at a
 //!   part of the model.
 //! - [`action`] holds [`EditAction`] and [`apply`], the one place that defines
@@ -11,6 +11,7 @@
 pub mod action;
 pub mod address;
 pub mod model;
+mod raw;
 
 pub use action::{EditAction, apply};
 pub use address::{BodyKind, BodyLoc, Field};
@@ -18,3 +19,4 @@ pub use model::{
     EditBody, EditGraphql, EditGrpc, EditHeader, EditModel, EditPart, EditQuery, EditResponse,
     EditWebsocket, EditWsMessage,
 };
+pub use raw::RawMembers;
diff --git a/apic-core/src/edit/model.rs b/apic-core/src/edit/model.rs
index 82ec2da..4805610 100644
--- a/apic-core/src/edit/model.rs
+++ b/apic-core/src/edit/model.rs
@@ -4,6 +4,7 @@
 //! example fields as raw `String` buffers so half-typed input is always a
 //! valid in-memory state. Conversion to a real contract happens only on save.
 
+use super::raw::{RawMembers, RawObject, array, object, quoted};
 use crate::json::Method;
 
 /// The GraphQL request body under edit. `variables` is raw JSON text, empty
@@ -13,6 +14,8 @@ pub struct EditGraphql {
     pub query: String,
     pub variables: String,
     pub operation: String,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 /// The WebSocket exchange under edit. `timeout_ms` is a whole number of
@@ -21,6 +24,8 @@ pub struct EditGraphql {
 pub struct EditWebsocket {
     pub messages: Vec<EditWsMessage>,
     pub timeout_ms: String,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 /// The gRPC call under edit. Each message is pretty printed JSON text and
@@ -32,6 +37,8 @@ pub struct EditGrpc {
     pub rpc: String,
     pub messages: Vec<String>,
     pub timeout_ms: String,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 /// One WebSocket message under edit. `content` is raw text, pretty printed
@@ -41,6 +48,8 @@ pub struct EditWsMessage {
     pub name: String,
     pub json: bool,
     pub content: String,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 /// The whole contract under edit.
@@ -58,6 +67,8 @@ pub struct EditModel {
     pub websocket: Option<EditWebsocket>,
     pub grpc: Option<EditGrpc>,
     pub responses: Vec<EditResponse>,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 #[derive(Debug, Clone, PartialEq)]
@@ -65,6 +76,8 @@ pub struct EditHeader {
     pub name: String,
     pub value: String,
     pub required: bool,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 #[derive(Debug, Clone, PartialEq)]
@@ -73,6 +86,8 @@ pub struct EditQuery {
     pub value: String,
     pub description: String, // empty => None
     pub required: bool,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 #[derive(Debug, Clone, PartialEq)]
@@ -83,6 +98,8 @@ pub struct EditPart {
     pub content_type: String, // empty => None
     pub description: String, // empty => None
     pub required: bool,
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 #[derive(Debug, Clone, PartialEq)]
@@ -97,6 +114,8 @@ pub struct EditResponse {
     pub headers: Vec<EditHeader>,
     pub example: String,          // raw JSON text; empty => None
     pub multipart: Vec<EditPart>, // empty => no multipart body
+    /// Members apic does not know, kept as written.
+    pub extra: RawMembers,
 }
 
 impl EditBody {
@@ -117,11 +136,12 @@ impl EditResponse {
             headers: Vec::new(),
             example: String::new(),
             multipart: Vec::new(),
+            extra: Vec::new(),
         }
     }
 }
 
-use crate::json::{Header, JsonContent, Part, Query, Response, WsContent};
+use crate::json::{Header, JsonContent, Part, Query, Response, WsContent, pretty_json};
 use serde_json::Value;
 
 /// Pretty-prints a JSON example value to raw text (4-space indent), or empty
@@ -150,6 +170,7 @@ fn parts_in(parts: Vec<Part>) -> Vec<EditPart> {
             content_type: opt_to_string(p.content_type),
             description: opt_to_string(p.description),
             required: p.required,
+            extra: Vec::new(),
         })
         .collect()
 }
@@ -170,6 +191,7 @@ impl EditModel {
                     value: q.value,
                     description: opt_to_string(q.description),
                     required: q.required,
+                    extra: Vec::new(),
                 })
                 .collect(),
             headers: c
@@ -179,6 +201,7 @@ impl EditModel {
                     name: h.name,
                     value: h.value,
                     required: h.required,
+                    extra: Vec::new(),
                 })
                 .collect(),
             request: c.request.map(|body: Value| EditBody {
@@ -189,6 +212,7 @@ impl EditModel {
                 query: g.query,
                 variables: example_to_text(g.variables.as_ref()),
                 operation: opt_to_string(g.operation_name),
+                extra: Vec::new(),
             }),
             websocket: c.websocket.map(|w| EditWebsocket {
                 messages: w
@@ -199,15 +223,18 @@ impl EditModel {
                             name: msg.name,
                             json: true,
                             content: example_to_text(Some(&v)),
+                            extra: Vec::new(),
                         },
                         WsContent::Text(t) => EditWsMessage {
                             name: msg.name,
                             json: false,
                             content: t,
+                            extra: Vec::new(),
                         },
                     })
                     .collect(),
                 timeout_ms: w.timeout_ms.map(|t| t.to_string()).unwrap_or_default(),
+                extra: Vec::new(),
             }),
             grpc: c.grpc.map(|g| EditGrpc {
                 proto: g.proto,
@@ -219,6 +246,7 @@ impl EditModel {
                     .map(|v| example_to_text(Some(v)))
                     .collect(),
                 timeout_ms: g.timeout_ms.map(|t| t.to_string()).unwrap_or_default(),
+                extra: Vec::new(),
             }),
             responses: c
                 .responses
@@ -233,14 +261,111 @@ impl EditModel {
                             name: h.name,
                             value: h.value,
                             required: h.required,
+                            extra: Vec::new(),
                         })
                         .collect(),
                     example: example_to_text(r.schema.as_ref()),
                     multipart: r.multipart.map(parts_in).unwrap_or_default(),
+                    extra: Vec::new(),
                 })
                 .collect(),
+            extra: Vec::new(),
         }
     }
+
+    /// Reads a contract file for editing, refusing one that does not validate.
+    ///
+    /// Bodies keep the file's own text, so numbers stay as written, and each
+    /// object keeps the members apic does not know in its `extra`.
+    ///
+    /// # Errors
+    ///
+    /// Returns the validation message, or the parse error as text.
+    pub fn from_json(text: &str) -> Result<Self, String> {
+        let mut model = Self::from_contract(crate::json::load_for_edit(text)?);
+        model.keep_raw(text);
+        Ok(model)
+    }
+
+    /// Fills the bodies and every `extra` from `text`, the document this model
+    /// was just parsed from, so arrays line up by position.
+    fn keep_raw(&mut self, text: &str) {
+        let mut root = RawObject::parse(text);
+        if let (Some(body), Some(raw)) = (&mut self.request, root.take("request")) {
+            body.example = pretty_json(&raw);
+        }
+        for (q, raw) in self.query.iter_mut().zip(root.take_items("query")) {
+            q.extra = RawObject::parse(&raw).unknown(&["name", "value", "description", "required"]);
+        }
+        keep_raw_headers(&mut self.headers, root.take_items("headers"));
+        keep_raw_parts(&mut self.multipart, root.take_items("multipart"));
+        if let (Some(g), Some(raw)) = (&mut self.graphql, root.take("graphql")) {
+            let mut raw = RawObject::parse(&raw);
+            g.variables = body_text(raw.take("variables"));
+            g.extra = raw.unknown(&["query", "operationName"]);
+        }
+        if let (Some(w), Some(raw)) = (&mut self.websocket, root.take("websocket")) {
+            let mut raw = RawObject::parse(&raw);
+            for (msg, raw) in w.messages.iter_mut().zip(raw.take_items("messages")) {
+                let mut raw = RawObject::parse(&raw);
+                if let (true, Some(content)) = (msg.json, raw.take("content")) {
+                    msg.content = pretty_json(&content);
+                }
+                msg.extra = raw.unknown(&["name", "type", "content"]);
+            }
+            w.extra = raw.unknown(&["timeout_ms"]);
+        }
+        if let (Some(g), Some(raw)) = (&mut self.grpc, root.take("grpc")) {
+            let mut raw = RawObject::parse(&raw);
+            for (msg, raw) in g.messages.iter_mut().zip(raw.take_items("messages")) {
+                *msg = pretty_json(&raw);
+            }
+            g.extra = raw.unknown(&["proto", "service", "rpc", "timeout_ms"]);
+        }
+        for (r, raw) in self.responses.iter_mut().zip(root.take_items("responses")) {
+            let mut raw = RawObject::parse(&raw);
+            r.example = body_text(raw.take("schema"));
+            keep_raw_headers(&mut r.headers, raw.take_items("headers"));
+            keep_raw_parts(&mut r.multipart, raw.take_items("multipart"));
+            r.extra = raw.unknown(&["code", "description"]);
+        }
+        self.extra = root.unknown(&[
+            "name",
+            "description",
+            "method",
+            "url",
+            "request",
+            "graphql",
+            "websocket",
+            "grpc",
+        ]);
+    }
+}
+
+/// The edit buffer for an optional body: empty when absent or `null`.
+fn body_text(raw: Option<String>) -> String {
+    raw.filter(|text| text != "null")
+        .map(|text| pretty_json(&text))
+        .unwrap_or_default()
+}
+
+fn keep_raw_headers(headers: &mut [EditHeader], raw: Vec<String>) {
+    for (h, raw) in headers.iter_mut().zip(raw) {
+        h.extra = RawObject::parse(&raw).unknown(&["name", "value", "required"]);
+    }
+}
+
+fn keep_raw_parts(parts: &mut [EditPart], raw: Vec<String>) {
+    for (p, raw) in parts.iter_mut().zip(raw) {
+        p.extra = RawObject::parse(&raw).unknown(&[
+            "name",
+            "value",
+            "filename",
+            "contentType",
+            "description",
+            "required",
+        ]);
+    }
 }
 
 use std::path::Path;
@@ -249,129 +374,126 @@ fn str_opt(s: &str) -> Option<&str> {
     if s.trim().is_empty() { None } else { Some(s) }
 }
 
-/// Parses a raw example buffer into a JSON value, or `None` when blank.
-/// Returns a contextual error (mentioning "example") on malformed input.
-fn parse_example(raw: &str, ctx: &str) -> Result<Option<Value>, String> {
+/// Checks that a raw example buffer is valid JSON and returns its text, or
+/// `None` when blank. Returns a contextual error (mentioning "example") on
+/// malformed input.
+fn checked_example(raw: &str, ctx: &str) -> Result<Option<String>, String> {
     if raw.trim().is_empty() {
         return Ok(None);
     }
     serde_json::from_str::<Value>(raw)
-        .map(Some)
+        .map(|_| Some(raw.to_string()))
         .map_err(|err| format!("{ctx} example is not valid JSON: {err}"))
 }
 
+/// The text of a timeout buffer's number, or `None` when blank.
+fn timeout_out(raw: &str, ctx: &str) -> Result<Option<String>, String> {
+    str_opt(raw)
+        .map(|t| {
+            t.trim()
+                .parse::<u64>()
+                .map(|t| t.to_string())
+                .map_err(|_| format!("{ctx} timeout '{t}' is not a whole number of milliseconds"))
+        })
+        .transpose()
+}
+
+/// Serializes editable headers back to a `headers` array.
+fn headers_out(headers: &[EditHeader]) -> String {
+    array(headers.iter().map(|h| {
+        object(
+            vec![
+                ("name", quoted(&h.name)),
+                ("value", quoted(&h.value)),
+                ("required", h.required.to_string()),
+            ],
+            &h.extra,
+        )
+    }))
+}
+
 /// Serializes editable parts back to a `multipart` array, omitting each
 /// optional string whose buffer is blank so a part never gains an empty key.
-/// Mirrors the hand-built map style `to_json` already uses for `query`.
-fn parts_out(parts: &[EditPart]) -> Value {
-    Value::Array(
-        parts
-            .iter()
-            .map(|p| {
-                let mut m = serde_json::Map::new();
-                m.insert("name".into(), Value::String(p.name.clone()));
-                if let Some(v) = str_opt(&p.value) {
-                    m.insert("value".into(), Value::String(v.to_string()));
-                }
-                m.insert("required".into(), Value::Bool(p.required));
-                if let Some(f) = str_opt(&p.filename) {
-                    m.insert("filename".into(), Value::String(f.to_string()));
-                }
-                if let Some(c) = str_opt(&p.content_type) {
-                    m.insert("contentType".into(), Value::String(c.to_string()));
-                }
-                if let Some(d) = str_opt(&p.description) {
-                    m.insert("description".into(), Value::String(d.to_string()));
-                }
-                Value::Object(m)
-            })
-            .collect(),
-    )
+fn parts_out(parts: &[EditPart]) -> String {
+    array(parts.iter().map(|p| {
+        let mut m = vec![("name", quoted(&p.name))];
+        if let Some(v) = str_opt(&p.value) {
+            m.push(("value", quoted(v)));
+        }
+        m.push(("required", p.required.to_string()));
+        if let Some(f) = str_opt(&p.filename) {
+            m.push(("filename", quoted(f)));
+        }
+        if let Some(c) = str_opt(&p.content_type) {
+            m.push(("contentType", quoted(c)));
+        }
+        if let Some(d) = str_opt(&p.description) {
+            m.push(("description", quoted(d)));
+        }
+        object(m, &p.extra)
+    }))
 }
 
 impl EditModel {
     /// Serializes the model to a pretty, valid contract string.
     ///
+    /// The document is put together as text, so a body keeps its numbers as
+    /// typed. Every object ends with its `extra` members.
+    ///
     /// Returns `Err` (never panics) when an example buffer is malformed JSON, a
     /// response code is non-numeric, or the assembled document fails contract
     /// validation. The error is suitable for display in a status line or a CLI error.
     pub fn to_json(&self) -> Result<String, String> {
-        let mut root = serde_json::Map::new();
-        root.insert("name".into(), Value::String(self.name.clone()));
+        let mut root = vec![("name", quoted(&self.name))];
         if let Some(d) = str_opt(&self.description) {
-            root.insert("description".into(), Value::String(d.to_string()));
+            root.push(("description", quoted(d)));
         }
-        root.insert(
-            "method".into(),
-            Value::String(crate::json::method_str(&self.method)),
-        );
-
-        root.insert("url".into(), Value::String(self.url.clone()));
+        root.push(("method", quoted(&crate::json::method_str(&self.method))));
+        root.push(("url", quoted(&self.url)));
 
         if !self.query.is_empty() {
-            root.insert(
-                "query".into(),
-                Value::Array(
-                    self.query
-                        .iter()
-                        .map(|q| {
-                            let mut m = serde_json::Map::new();
-                            m.insert("name".into(), Value::String(q.name.clone()));
-                            m.insert("value".into(), Value::String(q.value.clone()));
-                            m.insert("required".into(), Value::Bool(q.required));
-                            if let Some(d) = str_opt(&q.description) {
-                                m.insert("description".into(), Value::String(d.to_string()));
-                            }
-                            Value::Object(m)
-                        })
-                        .collect(),
-                ),
-            );
+            let query = self.query.iter().map(|q| {
+                let mut m = vec![
+                    ("name", quoted(&q.name)),
+                    ("value", quoted(&q.value)),
+                    ("required", q.required.to_string()),
+                ];
+                if let Some(d) = str_opt(&q.description) {
+                    m.push(("description", quoted(d)));
+                }
+                object(m, &q.extra)
+            });
+            root.push(("query", array(query)));
         }
 
         // headers (always present, possibly empty array)
-        root.insert(
-            "headers".into(),
-            Value::Array(
-                self.headers
-                    .iter()
-                    .map(|h| {
-                        let mut m = serde_json::Map::new();
-                        m.insert("name".into(), Value::String(h.name.clone()));
-                        m.insert("value".into(), Value::String(h.value.clone()));
-                        m.insert("required".into(), Value::Bool(h.required));
-                        Value::Object(m)
-                    })
-                    .collect(),
-            ),
-        );
+        root.push(("headers", headers_out(&self.headers)));
 
         // request (optional): the raw body value written directly under
         // `request`, only when there is one (an empty buffer is not persisted).
         if let Some(req) = &self.request
-            && let Some(body) = parse_example(&req.example, "request")?
+            && let Some(body) = checked_example(&req.example, "request")?
         {
-            root.insert("request".into(), body);
+            root.push(("request", body));
         }
 
         // multipart (optional): omitted when empty, the same way `query` is,
         // so a contract that has no parts never gains the key.
         if !self.multipart.is_empty() {
-            root.insert("multipart".into(), parts_out(&self.multipart));
+            root.push(("multipart", parts_out(&self.multipart)));
         }
 
         // graphql (optional): written whenever the request is a GraphQL body,
         // so an empty query is caught by `validate` instead of dropped.
         if let Some(g) = &self.graphql {
-            let mut m = serde_json::Map::new();
-            m.insert("query".into(), Value::String(g.query.clone()));
-            if let Some(vars) = parse_example(&g.variables, "graphql variables")? {
-                m.insert("variables".into(), vars);
+            let mut m = vec![("query", quoted(&g.query))];
+            if let Some(vars) = checked_example(&g.variables, "graphql variables")? {
+                m.push(("variables", vars));
             }
             if let Some(op) = str_opt(&g.operation) {
-                m.insert("operationName".into(), Value::String(op.trim().to_string()));
+                m.push(("operationName", quoted(op.trim())));
             }
-            root.insert("graphql".into(), Value::Object(m));
+            root.push(("graphql", object(m, &g.extra)));
         }
 
         // websocket (optional): written whenever the request is a WebSocket
@@ -379,65 +501,50 @@ impl EditModel {
         if let Some(w) = &self.websocket {
             let mut messages = Vec::new();
             for (i, msg) in w.messages.iter().enumerate() {
-                let mut m = serde_json::Map::new();
-                m.insert("name".into(), Value::String(msg.name.clone()));
-                if msg.json {
-                    let v = serde_json::from_str::<Value>(&msg.content).map_err(|err| {
+                let (kind, content) = if msg.json {
+                    serde_json::from_str::<Value>(&msg.content).map_err(|err| {
                         format!(
                             "websocket message #{} `{}` is not valid JSON: {err}",
                             i + 1,
                             msg.name
                         )
                     })?;
-                    m.insert("type".into(), Value::String("json".into()));
-                    m.insert("content".into(), v);
+                    ("json", msg.content.clone())
                 } else {
-                    m.insert("type".into(), Value::String("text".into()));
-                    m.insert("content".into(), Value::String(msg.content.clone()));
-                }
-                messages.push(Value::Object(m));
+                    ("text", quoted(&msg.content))
+                };
+                let m = vec![
+                    ("name", quoted(&msg.name)),
+                    ("type", quoted(kind)),
+                    ("content", content),
+                ];
+                messages.push(object(m, &msg.extra));
             }
-            let mut m = serde_json::Map::new();
-            m.insert("messages".into(), Value::Array(messages));
-            if let Some(t) = str_opt(&w.timeout_ms) {
-                let t: u64 = t.trim().parse().map_err(|_| {
-                    format!(
-                        "websocket timeout '{}' is not a whole number of milliseconds",
-                        w.timeout_ms
-                    )
-                })?;
-                m.insert("timeout_ms".into(), Value::Number(t.into()));
+            let mut m = vec![("messages", array(messages))];
+            if let Some(t) = timeout_out(&w.timeout_ms, "websocket")? {
+                m.push(("timeout_ms", t));
             }
-            root.insert("websocket".into(), Value::Object(m));
+            root.push(("websocket", object(m, &w.extra)));
         }
 
         // grpc (optional): written whenever the request is a gRPC body, so
         // validation sees it. Each message must be a JSON object.
         if let Some(g) = &self.grpc {
-            let mut messages = Vec::new();
             for (i, text) in g.messages.iter().enumerate() {
-                match serde_json::from_str::<Value>(text) {
-                    Ok(v) if v.is_object() => messages.push(v),
-                    _ => {
-                        return Err(format!("grpc message #{} is not a JSON object", i + 1));
-                    }
+                if !serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_object()) {
+                    return Err(format!("grpc message #{} is not a JSON object", i + 1));
                 }
             }
-            let mut m = serde_json::Map::new();
-            m.insert("proto".into(), Value::String(g.proto.clone()));
-            m.insert("service".into(), Value::String(g.service.clone()));
-            m.insert("rpc".into(), Value::String(g.rpc.clone()));
-            m.insert("messages".into(), Value::Array(messages));
-            if let Some(t) = str_opt(&g.timeout_ms) {
-                let t: u64 = t.trim().parse().map_err(|_| {
-                    format!(
-                        "grpc timeout '{}' is not a whole number of milliseconds",
-                        g.timeout_ms
-                    )
-                })?;
-                m.insert("timeout_ms".into(), Value::Number(t.into()));
+            let mut m = vec![
+                ("proto", quoted(&g.proto)),
+                ("service", quoted(&g.service)),
+                ("rpc", quoted(&g.rpc)),
+                ("messages", array(g.messages.iter().cloned())),
+            ];
+            if let Some(t) = timeout_out(&g.timeout_ms, "grpc")? {
+                m.push(("timeout_ms", t));
             }
-            root.insert("grpc".into(), Value::Object(m));
+            root.push(("grpc", object(m, &g.extra)));
         }
 
         // responses (always present, possibly empty)
@@ -450,37 +557,24 @@ impl EditModel {
                     r.code
                 )
             })?;
-            let mut m = serde_json::Map::new();
-            m.insert("code".into(), Value::Number(code.into()));
-            m.insert("description".into(), Value::String(r.description.clone()));
+            let mut m = vec![
+                ("code", code.to_string()),
+                ("description", quoted(&r.description)),
+            ];
             if !r.headers.is_empty() {
-                m.insert(
-                    "headers".into(),
-                    Value::Array(
-                        r.headers
-                            .iter()
-                            .map(|h| {
-                                let mut mm = serde_json::Map::new();
-                                mm.insert("name".into(), Value::String(h.name.clone()));
-                                mm.insert("value".into(), Value::String(h.value.clone()));
-                                mm.insert("required".into(), Value::Bool(h.required));
-                                Value::Object(mm)
-                            })
-                            .collect(),
-                    ),
-                );
+                m.push(("headers", headers_out(&r.headers)));
             }
-            if let Some(body) = parse_example(&r.example, &format!("response {code}"))? {
-                m.insert("schema".into(), body);
+            if let Some(body) = checked_example(&r.example, &format!("response {code}"))? {
+                m.push(("schema", body));
             }
             if !r.multipart.is_empty() {
-                m.insert("multipart".into(), parts_out(&r.multipart));
+                m.push(("multipart", parts_out(&r.multipart)));
             }
-            responses.push(Value::Object(m));
+            responses.push(object(m, &r.extra));
         }
-        root.insert("responses".into(), Value::Array(responses));
+        root.push(("responses", array(responses)));
 
-        let contract = crate::template::render_pretty(&Value::Object(root))?;
+        let contract = pretty_json(&object(root, &self.extra));
         crate::json::validate(&contract).map_err(|err| format!("invalid contract: {err}"))?;
         Ok(contract)
     }
@@ -574,6 +668,115 @@ mod tests {
         assert!(m.to_json().unwrap_err().contains("#2"));
     }
 
+    /// Every object apic models, each with an unknown key, and numbers a
+    /// `Value` cannot hold as written.
+    const UNKNOWN: &str = r#"{
+        "owner": { "team": "core", "id": 12345678901234567890123 },
+        "name": "n", "method": "POST", "url": "https://h",
+        "query": [{ "name": "q", "value": "1", "x-query": 1.50 }],
+        "headers": [{ "name": "A", "value": "1", "x-a": "a" }, { "name": "B", "value": "2", "x-b": ["b"] }],
+        "responses": [{
+            "code": 200, "description": "ok", "x-response": null,
+            "headers": [{ "name": "R", "value": "1", "x-r": true }],
+            "multipart": [{ "name": "p", "value": "1", "x-part": {} }]
+        }]
+    }"#;
+
+    /// `UNKNOWN` with the request body `body`, as `"key": value` text.
+    fn unknown_with(method: &str, body: &str) -> String {
+        UNKNOWN.replacen(
+            r#""method": "POST","#,
+            &format!(r#""method": "{method}", {body},"#),
+            1,
+        )
+    }
+
+    /// Edits `text` without a change and returns the saved text with all
+    /// whitespace removed.
+    fn resaved(text: &str) -> String {
+        let out = EditModel::from_json(text).unwrap().to_json().unwrap();
+        out.split_whitespace().collect()
+    }
+
+    #[test]
+    fn unknown_keys_stay_in_their_object() {
+        let out = resaved(UNKNOWN);
+        for kept in [
+            r#"{"name":"q","value":"1","required":false,"x-query":1.50}"#,
+            r#"{"name":"A","value":"1","required":false,"x-a":"a"}"#,
+            r#"{"name":"B","value":"2","required":false,"x-b":["b"]}"#,
+            r#"{"name":"R","value":"1","required":false,"x-r":true}"#,
+            r#"{"name":"p","value":"1","required":false,"x-part":{}}"#,
+            r#"],"x-response":null}"#,
+            r#"],"owner":{"team":"core","id":12345678901234567890123}}"#,
+        ] {
+            assert!(out.contains(kept), "{kept} not in {out}");
+        }
+    }
+
+    #[test]
+    fn unknown_keys_and_numbers_stay_in_every_body() {
+        const N: &str = r#"{"a":12345678901234567890123,"b":[1.50,1e3]}"#;
+        for (method, body) in [
+            ("POST", format!(r#""request":{N}"#)),
+            (
+                "POST",
+                format!(r#""multipart":[{{"name":"m","value":"1","required":true,"x-m":{N}}}]"#),
+            ),
+            (
+                "POST",
+                format!(r#""graphql":{{"query":"{{a}}","variables":{N},"x-g":{N}}}"#),
+            ),
+            (
+                "GET",
+                format!(
+                    r#""websocket":{{"messages":[{{"name":"m","type":"json","content":{N},"x-m":{N}}},{{"name":"t","type":"text","content":"1.50","x-t":1}}],"timeout_ms":5,"x-w":{N}}}"#
+                ),
+            ),
+            (
+                "POST",
+                format!(
+                    r#""grpc":{{"proto":"p","service":"s","rpc":"r","messages":[{N}],"timeout_ms":5,"x-g":{N}}}"#
+                ),
+            ),
+        ] {
+            let out = resaved(&unknown_with(method, &body));
+            assert!(out.contains(&body), "{body} not in {out}");
+        }
+        let schema = format!(r#""schema":{N}"#);
+        let text = FULL.replace(r#""schema": { "token": "x" }"#, &schema);
+        assert!(resaved(&text).contains(&schema));
+    }
+
+    #[test]
+    fn an_unknown_key_goes_with_its_header() {
+        let mut m = EditModel::from_json(UNKNOWN).unwrap();
+        m.headers.remove(0);
+        let out = m.to_json().unwrap();
+        assert!(!out.contains("x-a") && out.contains("x-b"), "{out}");
+    }
+
+    #[test]
+    fn from_json_refuses_what_validate_refuses() {
+        let two = UNKNOWN.replacen('{', r#"{ "request": {}, "graphql": { "query": "{a}" },"#, 1);
+        assert_eq!(
+            EditModel::from_json(&two).unwrap_err(),
+            crate::json::validate(&two).unwrap_err()
+        );
+    }
+
+    /// A `null` body is no body, and serde reads a header from an array too.
+    #[test]
+    fn from_json_takes_null_bodies_and_array_objects() {
+        let text = r#"{ "name": "n", "method": "GET", "url": "u", "request": null,
+            "headers": [["A", "1", true]],
+            "responses": [{ "code": 200, "description": "", "schema": null }] }"#;
+        let m = EditModel::from_json(text).unwrap();
+        assert!(m.request.is_none() && m.responses[0].example.is_empty());
+        assert_eq!(m.headers[0].name, "A");
+        assert!(m.to_json().is_ok());
+    }
+
     #[test]
     fn from_contract_lifts_all_fields() {
         // A dedicated contract, not `FULL`: it adds a `multipart` array on the
diff --git a/apic-core/src/edit/raw.rs b/apic-core/src/edit/raw.rs
new file mode 100644
index 0000000..7e085f2
--- /dev/null
+++ b/apic-core/src/edit/raw.rs
@@ -0,0 +1,91 @@
+//! JSON read and written as raw text, for what a contract holds that a typed
+//! parse would change: keys apic does not know, and numbers as written.
+
+use serde::Deserialize;
+use serde::de::{Deserializer, MapAccess, Visitor};
+use serde_json::value::RawValue;
+
+/// Members of a JSON object in file order, each as its name and the raw JSON
+/// text of its value.
+pub type RawMembers = Vec<(String, String)>;
+
+/// A JSON object split into its members, each value a copy of the source text.
+#[derive(Default)]
+pub(super) struct RawObject(RawMembers);
+
+impl<'de> Deserialize<'de> for RawObject {
+    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
+        struct Members;
+
+        impl<'de> Visitor<'de> for Members {
+            type Value = RawObject;
+
+            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
+                f.write_str("a JSON object")
+            }
+
+            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<RawObject, A::Error> {
+                let mut members = Vec::new();
+                while let Some((name, value)) = map.next_entry::<String, Box<RawValue>>()? {
+                    members.push((name, value.get().to_string()));
+                }
+                Ok(RawObject(members))
+            }
+        }
+
+        deserializer.deserialize_map(Members)
+    }
+}
+
+impl RawObject {
+    /// Splits `text`. Text that is not an object has no members: serde also
+    /// reads a struct from an array, which has no keys to keep.
+    pub(super) fn parse(text: &str) -> Self {
+        serde_json::from_str(text).unwrap_or_default()
+    }
+
+    /// Removes the member `name` and returns its text.
+    pub(super) fn take(&mut self, name: &str) -> Option<String> {
+        let i = self.0.iter().position(|(n, _)| n == name)?;
+        Some(self.0.remove(i).1)
+    }
+
+    /// Removes the array `name` and returns the text of each element.
+    pub(super) fn take_items(&mut self, name: &str) -> Vec<String> {
+        self.take(name)
+            .and_then(|text| serde_json::from_str::<Vec<Box<RawValue>>>(&text).ok())
+            .unwrap_or_default()
+            .iter()
+            .map(|item| item.get().to_string())
+            .collect()
+    }
+
+    /// The members left once those in `known` are removed.
+    pub(super) fn unknown(mut self, known: &[&str]) -> RawMembers {
+        self.0.retain(|(name, _)| !known.contains(&name.as_str()));
+        self.0
+    }
+}
+
+/// `text` as a JSON string literal.
+pub(super) fn quoted(text: &str) -> String {
+    serde_json::Value::from(text).to_string()
+}
+
+/// The text of a JSON object with `known` first, then `extra`. Every value
+/// must be valid JSON text.
+pub(super) fn object(known: Vec<(&str, String)>, extra: &RawMembers) -> String {
+    let members: Vec<String> = known
+        .iter()
+        .map(|(name, value)| (*name, value))
+        .chain(extra.iter().map(|(name, value)| (name.as_str(), value)))
+        .map(|(name, value)| format!("{}:{value}", quoted(name)))
+        .collect();
+    format!("{{{}}}", members.join(","))
+}
+
+/// The text of a JSON array. Every item must be valid JSON text.
+pub(super) fn array(items: impl IntoIterator<Item = String>) -> String {
+    let items: Vec<String> = items.into_iter().collect();
+    format!("[{}]", items.join(","))
+}
diff --git a/apic-gui/src/features/contracts/data/files.rs b/apic-gui/src/features/contracts/data/files.rs
index 6127cfe..95fdeac 100644
--- a/apic-gui/src/features/contracts/data/files.rs
+++ b/apic-gui/src/features/contracts/data/files.rs
@@ -73,8 +73,7 @@ pub(crate) fn read_text(path: &Path) -> Result<String, String> {
 pub(crate) fn load_contract(path: &Path) -> Result<EditModel, String> {
     apic_core::file::read_file(path)
         .map_err(|e| e.to_string())
-        .and_then(|t| apic_core::json::load_for_edit(&t))
-        .map(EditModel::from_contract)
+        .and_then(|t| EditModel::from_json(&t))
 }
 
 /// Resolves the template at `path` against the built-in default into a full
@@ -84,9 +83,7 @@ pub(crate) fn load_contract(path: &Path) -> Result<EditModel, String> {
 ///
 /// Returns the resolve or parse error as a string.
 pub(crate) fn load_template(path: &Path) -> Result<EditModel, String> {
-    apic_core::template::resolve_contract_from(path)
-        .and_then(|(c, _w)| apic_core::json::json_get(&c, None).map_err(|e| e.to_string()))
-        .map(EditModel::from_contract)
+    apic_core::template::resolve_contract_from(path).and_then(|(c, _w)| EditModel::from_json(&c))
 }
 
 /// Creates the folder or contract `target` names under `root`. A contract is
@@ -225,6 +222,22 @@ mod tests {
         assert!(bad.error.is_some());
     }
 
+    #[test]
+    fn loading_and_saving_keeps_unknown_keys_and_numbers() {
+        let root = tempdir();
+        let path = root.join("a.json");
+        let text = r#"{ "name": "a", "method": "POST", "url": "https://h", "owner": "core",
+            "headers": [], "request": { "id": 12345678901234567890123 }, "responses": [] }"#;
+        std::fs::write(&path, text).unwrap();
+        let saved = load_contract(&path).unwrap().to_json().unwrap();
+        assert!(saved.contains(r#""owner": "core""#), "{saved}");
+        assert!(saved.contains("12345678901234567890123"), "{saved}");
+
+        std::fs::write(&path, r#"{ "owner": "core" }"#).unwrap();
+        let saved = load_template(&path).unwrap().to_json().unwrap();
+        assert!(saved.contains(r#""owner": "core""#), "{saved}");
+    }
+
     #[test]
     fn create_request_writes_and_refuses_overwrite() {
         let root = tempdir();
diff --git a/apic-gui/src/features/contracts/ui/state.rs b/apic-gui/src/features/contracts/ui/state.rs
index 0f8e193..fd7248e 100644
--- a/apic-gui/src/features/contracts/ui/state.rs
+++ b/apic-gui/src/features/contracts/ui/state.rs
@@ -1510,6 +1510,7 @@ mod tests {
             name: "hi".into(),
             json: true,
             content: r#"{"a":1}"#.into(),
+            extra: Vec::new(),
         });
         let out = model.to_json().expect("saves");
         let compact: String = out.split_whitespace().collect();
diff --git a/apic-gui/src/features/contracts/ui/view/editor.rs b/apic-gui/src/features/contracts/ui/view/editor.rs
index dc957af..edb504a 100644
--- a/apic-gui/src/features/contracts/ui/view/editor.rs
+++ b/apic-gui/src/features/contracts/ui/view/editor.rs
@@ -1067,6 +1067,7 @@ pub(super) fn request_body(
                 name: String::new(),
                 json: true,
                 content: String::new(),
+                extra: Vec::new(),
             });
         }
         ui.add_space(SPACE_MEDIUM);
@@ -1556,8 +1557,10 @@ mod tests {
                         name: "hi".into(),
                         json: true,
                         content: "{}".into(),
+                        extra: Vec::new(),
                     }],
                     timeout_ms: String::new(),
+                    extra: Vec::new(),
                 });
                 for editing in [false, true] {
                     assert!(request_body(ui, &mut m, editing, &|_: &str| true).is_none());
@@ -1579,6 +1582,7 @@ mod tests {
                     rpc: "R".into(),
                     messages: vec!["{}".into()],
                     timeout_ms: String::new(),
+                    extra: Vec::new(),
                 });
                 for editing in [false, true] {
                     assert!(request_body(ui, &mut m, editing, &|_: &str| true).is_none());
diff --git a/apic-gui/src/features/git/domain/diff.rs b/apic-gui/src/features/git/domain/diff.rs
index 76a7faa..40a2a20 100644
--- a/apic-gui/src/features/git/domain/diff.rs
+++ b/apic-gui/src/features/git/domain/diff.rs
@@ -179,6 +179,7 @@ fn diff_query_params(out: &mut Vec<FieldChange>, old: &[EditQuery], new: &[EditQ
         value: String::new(),
         description: String::new(),
         required: false,
+        extra: Vec::new(),
     };
     for name in union_keys(&old, &new) {
         let o = old.get(name).copied().unwrap_or(&empty);
@@ -219,6 +220,7 @@ fn diff_parts(out: &mut Vec<FieldChange>, what: &str, old: &[EditPart], new: &[E
         content_type: String::new(),
         description: String::new(),
         required: false,
+        extra: Vec::new(),
     };
     for name in union_keys(&old, &new) {
         let o = old.get(name).copied().unwrap_or(&empty);
@@ -262,6 +264,7 @@ fn diff_headers(out: &mut Vec<FieldChange>, what: &str, old: &[EditHeader], new:
         name: String::new(),
         value: String::new(),
         required: false,
+        extra: Vec::new(),
     };
     for name in union_keys(&old, &new) {
         let o = old.get(name).copied().unwrap_or(&empty);
@@ -321,6 +324,7 @@ fn diff_responses(out: &mut Vec<FieldChange>, old: &[EditResponse], new: &[EditR
         headers: Vec::new(),
         example: String::new(),
         multipart: Vec::new(),
+        extra: Vec::new(),
     };
     let keys: std::collections::BTreeSet<&(String, usize)> = old.keys().chain(new.keys()).collect();
     for key in keys {
diff --git a/src/cli.rs b/src/cli.rs
index 67c471a..4cb74a9 100644
--- a/src/cli.rs
+++ b/src/cli.rs
@@ -8,7 +8,7 @@ use apic_core::config::{Config, InitOutcome, find_apic_dir, read_config_file};
 use apic_core::edit::EditModel;
 use apic_core::file::{confine_to_dir, home_relative, read_file, to_slash};
 use apic_core::fuzzy::{fuzzy_find, fuzzy_match_path};
-use apic_core::json::{json_get, load_for_edit, scan_json_file};
+use apic_core::json::{json_get, scan_json_file};
 use apic_core::template::list_templates;
 use clap::{Args, Parser, Subcommand};
 use serde_json::{Value, json};
@@ -1340,13 +1340,12 @@ fn edit_cmd(filename: &str, flags: &AuthorFlags) -> Result<(), CliError> {
     let path = resolve_one(filename)?;
     let text =
         read_file(&path).map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
-    let contract = load_for_edit(&text).map_err(|err| {
+    let mut model = EditModel::from_json(&text).map_err(|err| {
         CliError::new(
             ErrorKind::Invalid,
             format!("{} is not a valid contract: {err}", path.display()),
         )
     })?;
-    let mut model = EditModel::from_contract(contract);
     let contract = finish(&mut model, flags)?;
     fs::write(&path, contract)
         .map_err(|err| format!("Failed to write {}: {}", path.display(), err))?;
diff --git a/src/flags.rs b/src/flags.rs
index abdc152..7537ebb 100644
--- a/src/flags.rs
+++ b/src/flags.rs
@@ -378,6 +378,7 @@ fn set_websocket(model: &mut EditModel, flags: &AuthorFlags) -> Result<(), Strin
             name: name.to_string(),
             json,
             content: content.to_string(),
+            extra: Vec::new(),
         });
     }
     if let Some(ms) = &flags.ws_timeout {
@@ -443,11 +444,7 @@ fn set_grpc(model: &mut EditModel, flags: &AuthorFlags) -> Result<(), String> {
         g.messages = flags
             .grpc_messages
             .iter()
-            .map(|m| {
-                serde_json::from_str::<serde_json::Value>(m)
-                    .and_then(|v| serde_json::to_string_pretty(&v))
-                    .unwrap_or_else(|_| m.clone())
-            })
+            .map(|m| apic_core::json::pretty_json(m))
             .collect();
     }
     if let Some(ms) = &flags.grpc_timeout {
@@ -783,6 +780,7 @@ mod tests {
             name: "Content-Type".into(),
             value: "application/graphql-response+json".into(),
             required: false,
+            extra: Vec::new(),
         });
         run(&mut m, &gql_flags("{ me }")).unwrap();
         assert_eq!(content_types(&m), 1);
diff --git a/tests/cli.rs b/tests/cli.rs
index bb3e147..df27181 100644
--- a/tests/cli.rs
+++ b/tests/cli.rs
@@ -1128,6 +1128,52 @@ fn edit_changes_only_the_passed_fields() {
     assert!(removed.contains("\"user\": \"a\""));
 }
 
+#[test]
+fn edit_keeps_unknown_keys_and_numbers_as_written() {
+    let dir = init_project("edit_keeps");
+    let path = dir.join("contracts/user.json");
+    fs::write(
+        &path,
+        r#"{"name":"user","method":"POST","url":"https://h","owner":"core",
+            "headers":[{"name":"A","value":"1","note":"kept"}],
+            "request":{"id":12345678901234567890123,"price":1.50},"responses":[]}"#,
+    )
+    .unwrap();
+    apic(&dir)
+        .args(["edit", "-f", "user", "--name", "renamed"])
+        .assert()
+        .success();
+    let text = fs::read_to_string(&path).unwrap();
+    for kept in [
+        r#""name": "renamed""#,
+        r#""owner": "core""#,
+        r#""note": "kept""#,
+        r#""id": 12345678901234567890123"#,
+        r#""price": 1.50"#,
+    ] {
+        assert!(text.contains(kept), "{kept} not in {text}");
+    }
+}
+
+#[test]
+fn edit_keeps_numbers_in_a_grpc_message_flag() {
+    let dir = init_project("edit_grpc_number");
+    let path = dir.join("contracts/rpc.json");
+    fs::write(
+        &path,
+        r#"{"name":"rpc","method":"POST","url":"http://h","headers":[],
+            "grpc":{"proto":"p.proto","service":"s","rpc":"r"},"responses":[]}"#,
+    )
+    .unwrap();
+    apic(&dir)
+        .args(["edit", "-f", "rpc", "--grpc-message"])
+        .arg(r#"{"id":12345678901234567890123}"#)
+        .assert()
+        .success();
+    let text = fs::read_to_string(&path).unwrap();
+    assert!(text.contains(r#""id": 12345678901234567890123"#), "{text}");
+}
+
 /// Runs a failing `edit` and asserts the contract file is byte-for-byte
 /// unchanged.
 fn assert_edit_fails_unchanged(dir: &Path, rel: &str, args: &[&str], message: &str) {
~~~~

- [x] Step 3: Run the commands of the verify clause.
- [x] Step 4: Commit the files above as `fix: keep unknown keys and numbers when editing a contract`.

### Task 2: an optional template header may be left out → verify: `cargo test --workspace optional` exits 0 with at least 2 tests passing, `cargo test --workspace` exits 0, and `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` exit 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-core/src/template.rs`
- Modify: `tests/cli.rs`
- Modify: `COMMAND.md`
- Modify: `skills/apic/SKILL.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: Add the two tests of the patch below and run `cargo test --workspace optional`. Both fail.
- [x] Step 2: Apply the rest of the patch:

~~~~diff
diff --git a/CHANGELOG.md b/CHANGELOG.md
index 3428786..7b0ab0e 100644
--- a/CHANGELOG.md
+++ b/CHANGELOG.md
@@ -17,6 +17,7 @@ and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0
 ### Fixed
 
 - `apic edit` and the GUI keep the keys of a contract they do not know, at every level, and write numbers in bodies as they were written. Before, unknown keys were dropped and an integer past 64 bits was rounded.
+- `apic validate` no longer reports a template header marked `"required": false` as missing.
 
 ## [1.2.1] - 2026-11-30
 
diff --git a/COMMAND.md b/COMMAND.md
index 21709cb..cdf1bf3 100644
--- a/COMMAND.md
+++ b/COMMAND.md
@@ -258,6 +258,8 @@ Prints `ok`/`FAIL` per file with the parse error (line and column) for failures,
 and **exits 3 if any contract is invalid**, so it drops straight into a
 CI step or pre-commit hook.
 
+Each contract must also carry the headers, query parameters and response codes the project template declares. A template header marked `"required": false` may be left out.
+
 ```bash
 apic validate               # check every contract
 apic validate -f login      # check one
diff --git a/apic-core/src/template.rs b/apic-core/src/template.rs
index 5f6a795..8444698 100644
--- a/apic-core/src/template.rs
+++ b/apic-core/src/template.rs
@@ -243,13 +243,21 @@ impl TemplateRules {
     }
 }
 
-/// Every header name the template declares must appear in the contract.
-/// Header names are compared case-insensitively, matching HTTP semantics.
+/// Every header name the template declares must appear in the contract, except
+/// one the template marks `"required": false`. A header with no `required` key
+/// is enforced. Header names are compared case-insensitively, matching HTTP
+/// semantics.
 fn check_headers(template: &Value, contract: &Value, issues: &mut Vec<String>) {
-    let required = object_names(template.get("headers"));
+    let Some(Value::Array(declared)) = template.get("headers") else {
+        return;
+    };
     let present = object_names(contract.get("headers"));
-    for name in required {
-        if !present.iter().any(|have| have.eq_ignore_ascii_case(&name)) {
+    for header in declared {
+        let Some(name) = header.get("name").and_then(Value::as_str) else {
+            continue;
+        };
+        let optional = header.get("required") == Some(&Value::Bool(false));
+        if !optional && !present.iter().any(|have| have.eq_ignore_ascii_case(name)) {
             issues.push(format!("missing header `{name}`"));
         }
     }
@@ -670,6 +678,17 @@ mod tests {
         );
     }
 
+    #[test]
+    fn optional_template_header_may_be_absent() {
+        let contract = r#"{ "headers": [] }"#;
+        let optional = r#"{ "headers": [ { "name": "X-Id", "value": "", "required": false } ] }"#;
+        let required = r#"{ "headers": [ { "name": "X-Id", "value": "", "required": true } ] }"#;
+        let unmarked = r#"{ "headers": [ { "name": "X-Id", "value": "" } ] }"#;
+        assert!(issues(optional, contract).is_empty());
+        assert_eq!(issues(required, contract), ["missing header `X-Id`"]);
+        assert_eq!(issues(unmarked, contract), ["missing header `X-Id`"]);
+    }
+
     #[test]
     fn query_names_must_be_present() {
         let template = r#"{ "query": [ { "name": "page" } ] }"#;
diff --git a/skills/apic/SKILL.md b/skills/apic/SKILL.md
index 3d88ecb..991db09 100644
--- a/skills/apic/SKILL.md
+++ b/skills/apic/SKILL.md
@@ -50,7 +50,7 @@ Set up the project template before writing the first contract. Every `apic creat
 4. Run `apic validate --template --json`.
 5. Tell the user what the template now holds, since the whole team scaffolds from it.
 
-`apic validate` checks every contract against `convention.json`: each header name, query parameter and response code the template declares must appear in the contract. So the template holds only what every endpoint shares:
+`apic validate` checks every contract against `convention.json`: each header name, query parameter and response code the template declares must appear in the contract. A template header with `"required": false` may be left out. So the template holds only what every endpoint shares:
 
 - The URL as `$base` plus the version prefix, such as `$base/v1/resource`, never a hard-coded host. The URL is not enforced, but every contract starts from it.
 - The headers every request carries, such as `Accept`, with `required` set the way the server enforces them. Put `Authorization: Bearer $token` here only when every endpoint needs auth. Otherwise add it per contract with `-H`.
diff --git a/tests/cli.rs b/tests/cli.rs
index df27181..bee4434 100644
--- a/tests/cli.rs
+++ b/tests/cli.rs
@@ -1174,6 +1174,25 @@ fn edit_keeps_numbers_in_a_grpc_message_flag() {
     assert!(text.contains(r#""id": 12345678901234567890123"#), "{text}");
 }
 
+#[test]
+fn validate_allows_a_missing_optional_template_header() {
+    let dir = init_project("validate_optional_header");
+    let contract = |header: &str| {
+        format!(
+            r#"{{"name":"a","method":"GET","url":"https://h","headers":[{{"name":"{header}","value":"v"}}],"responses":[]}}"#
+        )
+    };
+    let path = dir.join("contracts/a.json");
+    fs::write(&path, contract("Content-Type")).unwrap();
+    apic(&dir).arg("validate").assert().success();
+    fs::write(&path, contract("Authorization")).unwrap();
+    apic(&dir)
+        .arg("validate")
+        .assert()
+        .code(3)
+        .stdout(predicate::str::contains("missing header `Content-Type`"));
+}
+
 /// Runs a failing `edit` and asserts the contract file is byte-for-byte
 /// unchanged.
 fn assert_edit_fails_unchanged(dir: &Path, rel: &str, args: &[&str], message: &str) {
~~~~

- [x] Step 3: Run the commands of the verify clause.
- [x] Step 4: Commit the files above as `fix: let a contract leave out an optional template header`.
