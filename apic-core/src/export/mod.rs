//! `apic export`: write apic contracts out as a Postman collection or, in
//! [`openapi`], an OpenAPI document.
//!
//! The Postman mapping is the reverse of [`crate::convert`]: each folder
//! becomes a Postman folder, each contract a request, and each documented
//! response a saved example. Variables are rewritten to Postman's `{{name}}`
//! form and path params to `:name`.

pub mod openapi;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::http::{WireBody, wire_body};
use crate::json::{Header, JsonContent, Part, method_str};
use crate::url::encode_component;
use crate::vars::{Vars, tokens, variables};

/// What an export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A Postman Collection v2.1.
    Postman,
    /// An OpenAPI document of this version.
    OpenApi(openapi::Version),
}

/// Loads the contracts at `paths` for export.
///
/// # Arguments
///
/// * `paths` - absolute contract paths, in the order to export them
/// * `root` - the contracts folder, which each item's path is made relative to
///
/// # Returns
///
/// The parsed contracts, and a warning for each file that did not read or
/// parse, which is left out.
pub fn load_items(paths: &[PathBuf], root: &Path) -> (Vec<ExportItem>, Vec<String>) {
    let mut items = Vec::new();
    let mut warnings = Vec::new();
    for path in paths {
        let parsed = crate::file::read_file(path)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))
            .and_then(|text| {
                serde_json::from_str::<JsonContent>(&text)
                    .map_err(|err| format!("{} is not a valid contract: {err}", path.display()))
            });
        match parsed {
            Ok(contract) => items.push(ExportItem {
                rel_path: path.strip_prefix(root).unwrap_or(path).to_path_buf(),
                contract,
            }),
            Err(err) => warnings.push(format!("skipped {err}")),
        }
    }
    (items, warnings)
}

/// Builds the export document and writes it to `out`, overwriting it.
///
/// # Arguments
///
/// * `format` - Postman, or OpenAPI of a version. OpenAPI is written as YAML
///   when `out` ends in `.yaml` or `.yml`, as JSON otherwise.
/// * `items` - the contracts to export
/// * `values` - variable values from a shared env file
/// * `name` - the collection name or OpenAPI title
/// * `out` - the file to write
/// * `root` - the contracts folder
/// * `apic_dir` - the project's `.apic` folder
///
/// # Returns
///
/// Warnings for what was left out, and one when a `.json` file was written
/// inside the contracts folder, where apic reads it as a broken contract.
///
/// # Errors
///
/// Returns the serialize or write error text.
pub fn write(
    format: Format,
    items: &[ExportItem],
    values: &Vars,
    name: &str,
    out: &Path,
    root: &Path,
    apic_dir: &Path,
) -> Result<Vec<String>, String> {
    let mut warnings = Vec::new();
    let text = match format {
        Format::Postman => {
            let (doc, skipped) = postman_collection(name, items, values);
            warnings.extend(skipped);
            serde_json::to_string_pretty(&doc)
                .map_err(|err| format!("failed to serialize collection: {err}"))?
        }
        Format::OpenApi(version) => {
            let info = openapi::Info {
                title: name,
                version: "1.0.0",
            };
            let (doc, skipped) = openapi::document(info, items, values, version);
            warnings.extend(skipped);
            let yaml = out.extension().is_some_and(|e| e == "yaml" || e == "yml");
            openapi::to_text(&doc, yaml)?
        }
    };
    std::fs::write(out, text).map_err(|err| format!("failed to write {}: {err}", out.display()))?;

    // Only `.json` files are scanned as contracts.
    let inside = |dir: &Path| {
        out.canonicalize()
            .ok()
            .zip(dir.canonicalize().ok())
            .is_some_and(|(out, dir)| out.starts_with(dir))
    };
    let scanned = out.extension().is_some_and(|e| e == "json");
    if scanned && inside(root) && !inside(apic_dir) {
        warnings.push(format!(
            "{} is inside the contracts folder, so apic will read it as a contract. Write it outside that folder",
            out.display()
        ));
    }
    Ok(warnings)
}

/// The schema URL that marks a Postman Collection v2.1 document.
const POSTMAN_SCHEMA: &str = "https://schema.getpostman.com/json/collection/v2.1.0/collection.json";

/// One contract to export.
pub struct ExportItem {
    /// The contract's path relative to the working directory. Its folders
    /// become Postman folders.
    pub rel_path: PathBuf,
    pub contract: JsonContent,
}

/// Rewrites apic variables in `text` to Postman's form: `$name`, `${name}`
/// and `{{name}}` become `{{name}}`, and `$$` becomes `$`. With `path_params`,
/// a `{name}` path param becomes `:name`; otherwise it is left as written.
/// Every variable name seen is added to `used`.
fn to_postman(text: &str, path_params: bool, used: &mut BTreeSet<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for token in tokens(text) {
        out.push_str(&text[at..token.range.start].replace("$$", "$"));
        let raw = &text[token.range.clone()];
        if raw.starts_with('$') || raw.starts_with("{{") {
            used.insert(token.name.clone());
            out.push_str(&format!("{{{{{}}}}}", token.name));
        } else if path_params {
            out.push(':');
            out.push_str(&token.name);
        } else {
            out.push_str(raw);
        }
        at = token.range.end;
    }
    out.push_str(&text[at..].replace("$$", "$"));
    out
}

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

/// Splits a Postman raw URL into its `host` and `path` arrays. A URL with no
/// scheme, such as `{{base}}/users`, takes its first segment as the host.
fn url_parts(raw: &str) -> (Option<&str>, &str, Vec<&str>) {
    let (protocol, rest) = match raw.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, raw),
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = path.split('/').filter(|s| !s.is_empty()).collect();
    (protocol, host, path)
}

/// The Postman request object for a contract, with variables rewritten.
fn request(contract: &JsonContent, used: &mut BTreeSet<String>) -> Value {
    let raw_base = to_postman(&contract.url, true, used);
    let query: Vec<Value> = contract
        .query
        .iter()
        .map(|q| {
            let mut entry = json!({
                "key": query_to_postman(&q.name, used),
                "value": query_to_postman(&q.value, used),
            });
            if let Some(d) = &q.description {
                entry["description"] = json!(d);
            }
            entry
        })
        .collect();
    let raw = if query.is_empty() {
        raw_base.clone()
    } else {
        let pairs: Vec<String> = query
            .iter()
            .map(|q| format!("{}={}", str_of(&q["key"]), str_of(&q["value"])))
            .collect();
        let sep = if raw_base.contains('?') { "&" } else { "?" };
        format!("{raw_base}{sep}{}", pairs.join("&"))
    };

    let (protocol, host, path) = url_parts(&raw_base);
    let mut url = json!({ "raw": raw, "host": [host], "path": path });
    if let Some(p) = protocol {
        url["protocol"] = json!(p);
    }
    if !query.is_empty() {
        url["query"] = Value::Array(query);
    }
    let params = crate::vars::path_params(&contract.url);
    if !params.is_empty() {
        url["variable"] = Value::Array(
            params
                .iter()
                .map(|p| json!({ "key": p, "value": "" }))
                .collect(),
        );
    }

    let mut req = json!({
        "method": method_str(&contract.method),
        "header": headers(&contract.headers, used),
        "url": url,
    });
    if let Some(d) = &contract.description {
        req["description"] = json!(d);
    }
    if let Some(parts) = contract.multipart.as_ref().filter(|p| !p.is_empty()) {
        req["body"] = json!({ "mode": "formdata", "formdata": form_data(parts, used) });
    } else if let Some(graphql) = &contract.graphql {
        let variables = graphql
            .variables
            .as_ref()
            .map(|v| to_postman(&pretty(v), false, used))
            .unwrap_or_default();
        let mut body = json!({ "query": graphql.query, "variables": variables });
        if let Some(op) = &graphql.operation_name {
            body["operationName"] = json!(op);
        }
        req["body"] = json!({ "mode": "graphql", "graphql": body });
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
    req
}

fn headers(list: &[Header], used: &mut BTreeSet<String>) -> Vec<Value> {
    list.iter()
        .map(|h| {
            json!({
                "key": to_postman(&h.name, false, used),
                "value": to_postman(&h.value, false, used),
            })
        })
        .collect()
}

/// Multipart parts as Postman `formdata`. A file part's value is the file
/// path, which Postman keeps as `src`.
fn form_data(parts: &[Part], used: &mut BTreeSet<String>) -> Vec<Value> {
    parts
        .iter()
        .map(|p| {
            let mut entry = json!({ "key": p.name });
            if p.filename.is_some() {
                entry["type"] = json!("file");
                entry["src"] = json!(to_postman(&p.value, false, used));
            } else {
                entry["type"] = json!("text");
                entry["value"] = json!(to_postman(&p.value, false, used));
            }
            if let Some(ct) = &p.content_type {
                entry["contentType"] = json!(ct);
            }
            if let Some(d) = &p.description {
                entry["description"] = json!(d);
            }
            entry
        })
        .collect()
}

/// One Postman request item, with each documented response as a saved
/// example.
fn item(contract: &JsonContent, used: &mut BTreeSet<String>) -> Value {
    let req = request(contract, used);
    let responses: Vec<Value> = contract
        .responses
        .iter()
        .map(|r| {
            let name = if r.description.is_empty() {
                r.code.to_string()
            } else {
                r.description.clone()
            };
            let mut resp = json!({
                "name": name,
                "originalRequest": req,
                "code": r.code,
                "status": r.description,
                "header": headers(&r.headers, used),
            });
            if let Some(body) = &r.schema {
                resp["body"] = json!(to_postman(&pretty(body), false, used));
                resp["_postman_previewlanguage"] = json!("json");
            }
            resp
        })
        .collect();
    json!({
        "name": contract.name,
        "request": req,
        "response": responses,
    })
}

/// Pretty JSON text for a body.
fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

/// Inserts `entry` into the folder tree at `dirs`, creating Postman folders
/// along the way. Folders keep the order they are first seen in.
fn insert(items: &mut Vec<Value>, dirs: &[String], entry: Value) {
    let Some((first, rest)) = dirs.split_first() else {
        items.push(entry);
        return;
    };
    let pos = items
        .iter()
        .position(|i| i.get("item").is_some() && i["name"] == first.as_str());
    let pos = match pos {
        Some(pos) => pos,
        None => {
            items.push(json!({ "name": first, "item": [] }));
            items.len() - 1
        }
    };
    if let Some(Value::Array(children)) = items[pos].get_mut("item") {
        insert(children, rest, entry);
    }
}

/// Builds a Postman Collection v2.1 from `items`.
///
/// # Arguments
///
/// * `name` - the collection name
/// * `items` - the contracts, in the order they should appear
/// * `values` - values for the collection variables, taken from a shared
///   env file. A variable with no value here is listed with an empty value.
///
/// # Returns
///
/// The collection document, and a warning for each WebSocket contract left out.
pub fn postman_collection(name: &str, items: &[ExportItem], values: &Vars) -> (Value, Vec<String>) {
    let mut used = BTreeSet::new();
    let mut root: Vec<Value> = Vec::new();
    let mut warnings = Vec::new();
    for export in items {
        if let Some(w) = skip_warning(export) {
            warnings.push(w);
            continue;
        }
        let dirs: Vec<String> = export
            .rel_path
            .parent()
            .unwrap_or(Path::new(""))
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        insert(&mut root, &dirs, item(&export.contract, &mut used));
    }
    let variables: Vec<Value> = used
        .iter()
        .map(|key| {
            let mut v = Map::new();
            v.insert("key".into(), json!(key));
            v.insert(
                "value".into(),
                json!(values.get(key).cloned().unwrap_or_default()),
            );
            Value::Object(v)
        })
        .collect();
    let doc = json!({
        "info": { "name": name, "schema": POSTMAN_SCHEMA },
        "item": root,
        "variable": variables,
    });
    (doc, warnings)
}

/// The warning for a WebSocket or gRPC contract, which no export format
/// carries, or `None` for any other contract.
pub(crate) fn skip_warning(item: &ExportItem) -> Option<String> {
    let kind = if item.contract.websocket.is_some() {
        "websocket"
    } else if item.contract.grpc.is_some() {
        "grpc"
    } else {
        return None;
    };
    Some(format!(
        "skipped {}: {kind} contracts are not exported",
        item.rel_path.to_string_lossy().replace('\\', "/")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::converter::{PostmanCollection, from_slice};

    fn contract(json: Value) -> JsonContent {
        serde_json::from_value(json).expect("contract parses")
    }

    fn export(items: Vec<(&str, Value)>, values: &Vars) -> Value {
        let items: Vec<ExportItem> = items
            .into_iter()
            .map(|(p, c)| ExportItem {
                rel_path: PathBuf::from(p),
                contract: contract(c),
            })
            .collect();
        postman_collection("Demo", &items, values).0
    }

    #[test]
    fn websocket_contracts_are_skipped_with_a_warning() {
        let items = vec![ExportItem {
            rel_path: PathBuf::from("chat/live.json"),
            contract: contract(json!({
                "name": "Live", "method": "GET", "url": "wss://h/ws", "headers": [], "responses": [],
                "websocket": { "messages": [] }
            })),
        }];
        let (doc, warnings) = postman_collection("Demo", &items, &Vars::new());
        assert_eq!(doc["item"], json!([]));
        assert_eq!(
            warnings,
            vec!["skipped chat/live.json: websocket contracts are not exported"]
        );
    }

    #[test]
    fn grpc_contracts_are_skipped_with_a_warning() {
        let items = vec![ExportItem {
            rel_path: PathBuf::from("echo/repeat.json"),
            contract: contract(json!({
                "name": "Repeat", "method": "POST", "url": "grpc://h", "headers": [], "responses": [],
                "grpc": { "proto": "echo.proto", "service": "echo.v1.Echo", "rpc": "Repeat", "messages": [] }
            })),
        }];
        let (doc, warnings) = postman_collection("Demo", &items, &Vars::new());
        assert_eq!(doc["item"], json!([]));
        assert_eq!(
            warnings,
            vec!["skipped echo/repeat.json: grpc contracts are not exported"]
        );
    }

    #[test]
    fn text_and_form_bodies_are_exported_as_sent() {
        let req = |content_type: &str, body: Value| {
            let c = contract(json!({
                "name": "n", "method": "POST", "url": "http://h/",
                "headers": [{"name": "Content-Type", "value": content_type}],
                "request": body, "responses": [],
            }));
            request(&c, &mut BTreeSet::new())
        };
        let text = req("application/xml", json!("<a>$x</a>"));
        assert_eq!(text["body"]["raw"], "<a>{{x}}</a>");
        assert_eq!(text["body"]["options"]["raw"]["language"], "xml");
        let form = req(
            "application/x-www-form-urlencoded",
            json!({"a": "$x", "b": ["1", "2"]}),
        );
        assert_eq!(form["body"]["mode"], "urlencoded");
        let keys: Vec<&Value> = form["body"]["urlencoded"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| &f["key"])
            .collect();
        assert_eq!(keys, ["a", "b", "b"]);
        assert_eq!(form["body"]["urlencoded"][0]["value"], "{{x}}");
    }

    #[test]
    fn rewrites_variables_and_path_params() {
        let mut used = BTreeSet::new();
        assert_eq!(
            to_postman("$base/users/{id}?t=${tok}x&p=$$5", true, &mut used),
            "{{base}}/users/:id?t={{tok}}x&p=$5"
        );
        assert_eq!(
            to_postman("{{ key }} {id}", false, &mut used),
            "{{key}} {id}"
        );
        let names: Vec<&str> = used.iter().map(String::as_str).collect();
        assert_eq!(names, ["base", "key", "tok"]);
    }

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

    #[test]
    fn maps_a_contract_with_folders_query_body_and_responses() {
        let mut values = Vars::new();
        values.insert("base".into(), "https://api.example.com".into());
        let out = export(
            vec![(
                "users/update.json",
                json!({
                    "name": "Update user", "description": "Change a user", "method": "PUT",
                    "url": "$base/users/{id}",
                    "query": [{"name": "notify", "value": "true", "description": "Send mail"}],
                    "headers": [{"name": "Authorization", "value": "Bearer $token", "required": true}],
                    "request": {"name": "$name"},
                    "responses": [{"code": 200, "description": "OK", "schema": {"ok": true}}]
                }),
            )],
            &values,
        );
        let folder = &out["item"][0];
        assert_eq!(folder["name"], "users");
        let it = &folder["item"][0];
        assert_eq!(it["name"], "Update user");
        let req = &it["request"];
        assert_eq!(req["method"], "PUT");
        assert_eq!(req["url"]["raw"], "{{base}}/users/:id?notify=true");
        assert_eq!(req["url"]["host"], json!(["{{base}}"]));
        assert_eq!(req["url"]["path"], json!(["users", ":id"]));
        assert_eq!(req["url"]["variable"][0]["key"], "id");
        assert_eq!(req["header"][0]["value"], "Bearer {{token}}");
        assert_eq!(req["body"]["mode"], "raw");
        assert!(str_of(&req["body"]["raw"]).contains("\"{{name}}\""));
        assert_eq!(it["response"][0]["code"], 200);
        assert_eq!(it["response"][0]["status"], "OK");
        let vars: Vec<(&str, &str)> = out["variable"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| (str_of(&v["key"]), str_of(&v["value"])))
            .collect();
        assert_eq!(
            vars,
            [
                ("base", "https://api.example.com"),
                ("name", ""),
                ("token", "")
            ]
        );
    }

    #[test]
    fn multipart_becomes_formdata() {
        let out = export(
            vec![(
                "upload.json",
                json!({
                    "name": "Upload", "method": "POST", "url": "https://h/upload", "headers": [],
                    "multipart": [
                        {"name": "title", "value": "Hi"},
                        {"name": "file", "value": "files/a.png", "filename": "a.png", "contentType": "image/png"}
                    ],
                    "responses": []
                }),
            )],
            &Vars::new(),
        );
        let form = &out["item"][0]["request"]["body"]["formdata"];
        assert_eq!(
            form[0],
            json!({"key": "title", "type": "text", "value": "Hi"})
        );
        assert_eq!(form[1]["type"], "file");
        assert_eq!(form[1]["src"], "files/a.png");
        assert_eq!(out["item"][0]["request"]["url"]["protocol"], "https");
    }

    #[test]
    fn graphql_becomes_graphql_body() {
        let out = export(
            vec![(
                "gql.json",
                json!({
                    "name": "Gql", "method": "POST", "url": "https://h/graphql", "headers": [],
                    "graphql": { "query": "{ a }", "variables": { "id": 1 } },
                    "responses": []
                }),
            )],
            &Vars::new(),
        );
        let body = &out["item"][0]["request"]["body"];
        assert_eq!(body["mode"], "graphql");
        assert_eq!(body["graphql"]["query"], "{ a }");
    }

    #[test]
    fn export_reimports_through_the_postman_converter() {
        let out = export(
            vec![
                (
                    "a/b/list.json",
                    json!({"name": "List", "method": "GET", "url": "https://h/x", "headers": [], "responses": []}),
                ),
                (
                    "a/get.json",
                    json!({"name": "Get", "method": "GET", "url": "https://h/x/{id}", "headers": [], "responses": []}),
                ),
            ],
            &Vars::new(),
        );
        // Both contracts share folder `a`, and `b` nests inside it.
        assert_eq!(out["item"].as_array().unwrap().len(), 1);
        assert_eq!(out["item"][0]["item"][0]["name"], "b");
        let bytes = serde_json::to_vec(&out).unwrap();
        assert!(matches!(
            from_slice(&bytes).expect("export parses as Postman"),
            PostmanCollection::V2_1_0(_)
        ));
    }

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
            list.iter()
                .map(|q| (q.name.clone(), q.value.clone()))
                .collect()
        };
        assert_eq!(pairs(&back), pairs(&original.query));
    }

    #[test]
    fn bodies_import_back_unchanged() {
        let contracts = [
            json!({"name": "Xml", "method": "POST", "url": "https://h/xml",
                "headers": [{"name": "Content-Type", "value": "application/xml"}],
                "request": "<a>\n  <b/>\n</a>", "responses": []}),
            json!({"name": "Form", "method": "POST", "url": "https://h/form",
                "headers": [{"name": "Content-Type", "value": "application/x-www-form-urlencoded"}],
                "request": {"a": "1", "b": ["x", "y"]}, "responses": []}),
            json!({"name": "Multi", "method": "POST", "url": "https://h/multi", "headers": [],
                "multipart": [
                    {"name": "t", "value": "hi"},
                    {"name": "f", "value": "files/a.png", "filename": "a.png", "contentType": "image/png"}
                ], "responses": []}),
            json!({"name": "Gql", "method": "POST", "url": "https://h/gql", "headers": [],
                "graphql": {"query": "{ a }", "variables": {"id": 1}, "operationName": "Op"},
                "responses": []}),
            json!({"name": "Json", "method": "POST", "url": "https://h/json",
                "headers": [{"name": "Content-Type", "value": "application/json"}],
                "request": {"id": 1, "tags": ["a"]}, "responses": []}),
        ];
        let items: Vec<ExportItem> = contracts
            .iter()
            .map(|c| ExportItem {
                rel_path: PathBuf::from(format!("{}.json", str_of(&c["name"]).to_lowercase())),
                contract: contract(c.clone()),
            })
            .collect();
        let doc = postman_collection("Demo", &items, &Vars::new()).0;
        let dir = std::env::temp_dir().join(format!("apic_export_back_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("c.json");
        std::fs::write(&file, serde_json::to_vec(&doc).unwrap()).unwrap();
        let out = dir.join("out");
        crate::convert::run(&file, &out, false).unwrap();
        for item in &items {
            let back: JsonContent =
                serde_json::from_slice(&std::fs::read(out.join(&item.rel_path)).unwrap()).unwrap();
            let (a, b) = (&item.contract, &back);
            let (a, b) = (
                serde_json::to_value(a).unwrap(),
                serde_json::to_value(b).unwrap(),
            );
            for field in ["request", "multipart", "graphql", "headers"] {
                assert_eq!(a[field], b[field], "{} {field}", a["name"]);
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
