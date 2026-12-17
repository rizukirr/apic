//! `apic convert`: import a Postman collection or an OpenAPI spec as apic
//! contract files.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::converter;
use crate::converter::{PostmanCollection, v1_0_0, v2_0_0, v2_1_0};
use crate::file::confine_to_dir;
use crate::http::{FORM, is_form_media, is_json_media};
use crate::json::{GraphQL, Header, JsonContent, Part, Query, Response, method_from_str};
use crate::openapi::scalar_text;
use crate::url::{decode_query, query_pairs};

/// Convert a human request/folder name into a filesystem-safe slug using
/// underscores: lowercase, runs of non-alphanumeric characters collapse to a
/// single `_`, leading/trailing `_` trimmed. Empty input yields `"unnamed"`.
pub(crate) fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = true; // true so a leading separator run is dropped
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.extend(ch.to_lowercase());
            prev_sep = false;
        } else if !prev_sep {
            out.push('_');
            prev_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "unnamed".to_string()
    } else {
        out
    }
}

/// Reserve a unique slug within one directory. If `base` is taken, append
/// `_2`, `_3`, … until free. Records the chosen slug in `taken`.
pub(crate) fn unique_slug(taken: &mut HashSet<String>, base: &str) -> String {
    if taken.insert(base.to_string()) {
        return base.to_string();
    }
    let mut n = 2;
    loop {
        let candidate = format!("{base}_{n}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

/// Parse a raw Postman URL into the free-form url string plus documented query
/// params. Drops `#frag`. `?key=value` pairs become [`Query`] entries. Postman
/// `:name` path placeholders are rewritten to inline `{name}`.
///
/// `read` is how a query name or value is read: [`decode_query`] for one that
/// is percent-encoded.
pub(crate) fn split_raw_url(raw: &str, read: fn(&str) -> String) -> (String, Vec<Query>) {
    let raw = raw.split('#').next().unwrap_or(raw);
    let (base, query_str) = match raw.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (raw, None),
    };
    let url = base
        .split('/')
        .map(|seg| match seg.strip_prefix(':') {
            Some(name) if !name.is_empty() => format!("{{{name}}}"),
            _ => seg.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/");
    let query = match query_str {
        Some(q) => query_pairs(q)
            .map(|(k, v)| Query {
                name: read(k),
                value: read(v),
                description: None,
                required: false,
            })
            .collect(),
        _ => Vec::new(),
    };
    (url, query)
}

/// Version-agnostic shape extracted from one Postman request, ready to build
/// into a [`JsonContent`]. Every version's walker produces this.
struct RawRequest {
    name: String,
    description: Option<String>,
    method: String,
    raw_url: String,
    headers: Vec<(String, String)>,

    /// The Postman `body` object in its v2 shape, if any.
    body: Option<serde_json::Value>,

    /// Descriptions of query params by key, from the structured URL.
    query_docs: Vec<(String, String)>,

    responses: Vec<RawResponse>,
}

/// One saved response, version-agnostic.
struct RawResponse {
    code: u16,
    status: String,
    /// Raw body text, if any.
    body: Option<String>,
    headers: Vec<(String, String)>,
}

/// `key`/`value` pairs from a Postman list such as a response's `header`.
/// Anything that is not a list of objects, such as the plain string some
/// exports use, gives nothing, and disabled entries are skipped.
fn key_values(list: Option<&serde_json::Value>) -> Vec<(String, String)> {
    list.and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter(|h| h.get("disabled").and_then(|d| d.as_bool()) != Some(true))
                .filter_map(|h| {
                    let key = h.get("key")?.as_str()?;
                    let value = h.get("value").and_then(|v| v.as_str()).unwrap_or_default();
                    Some((key.to_string(), value.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A Postman description: a string, or an object with `content`.
fn doc_text(doc: &serde_json::Value) -> Option<&str> {
    doc.as_str().or_else(|| doc["content"].as_str())
}

/// Query param descriptions by key from a structured Postman URL's `query`.
/// A description may be a string or an object with `content`.
fn query_docs(list: Option<&serde_json::Value>) -> Vec<(String, String)> {
    list.and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|q| {
                    let key = q.get("key")?.as_str()?;
                    let doc = doc_text(q.get("description")?)?;
                    Some((decode_query(key), doc.to_string()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Parse `raw` body/response text as JSON; fall back to a JSON string value when
/// it is not valid JSON (e.g. plain text). `None` when `raw` is `None`/empty.
pub(crate) fn body_example(raw: Option<&str>) -> Option<serde_json::Value> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(value) => Some(value),
        Err(_) => Some(serde_json::Value::String(text.to_string())),
    }
}

/// Replaces the header named `name` (case-insensitive) in place, or appends.
pub(crate) fn put_header(headers: &mut Vec<Header>, name: &str, value: &str) {
    match headers
        .iter_mut()
        .find(|h| h.name.eq_ignore_ascii_case(name))
    {
        Some(h) => {
            h.name = name.to_string();
            h.value = value.to_string();
        }
        None => headers.push(Header {
            name: name.to_string(),
            value: value.to_string(),
            required: false,
        }),
    }
}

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
        operation_name: operation_name.filter(|n| !n.is_empty()).map(str::to_string),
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

/// Build an apic contract from extracted primitives.
fn build_contract(raw: RawRequest, warnings: &mut Vec<String>) -> JsonContent {
    let mut headers: Vec<Header> = raw
        .headers
        .into_iter()
        .map(|(name, value)| Header {
            name,
            value,
            required: false,
        })
        .collect();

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

    let responses = raw
        .responses
        .into_iter()
        .map(|r| Response {
            code: r.code,
            description: r.status,
            headers: r
                .headers
                .into_iter()
                .map(|(name, value)| Header {
                    name,
                    value,
                    required: false,
                })
                .collect(),
            schema: body_example(r.body.as_deref()),
            // Postman saves a response body as text.
            multipart: None,
        })
        .collect();

    let (url, mut query) = split_raw_url(&raw.raw_url, decode_query);
    for q in &mut query {
        if let Some((_, doc)) = raw.query_docs.iter().find(|(k, _)| *k == q.name) {
            q.description = Some(doc.clone());
        }
    }
    JsonContent {
        name: raw.name,
        description: raw.description,
        method: method_from_str(&raw.method),
        url,
        query,
        headers,
        request,
        multipart,
        graphql,
        websocket: None,
        grpc: None,
        responses,
    }
}

/// One contract destined for a file at `rel_path` (relative to `--destination`).
pub(crate) struct MappedContract {
    pub(crate) rel_path: PathBuf,
    pub(crate) contract: JsonContent,

    /// A lossy-mapping note surfaced to the user (e.g. an unsupported HTTP
    /// method downgraded to GET). `None` when the mapping was clean.
    pub(crate) warning: Option<String>,
}

/// Flags a request whose HTTP method apic does not model. Such methods are
/// downgraded to GET by [`method_from_str`], silently losing the original verb;
/// this surfaces that so the user can fix the imported contract.
pub(crate) fn method_warning(method: &str, name: &str) -> Option<String> {
    let upper = method.to_uppercase();
    if matches!(
        upper.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    ) {
        None
    } else {
        Some(format!(
            "request {name:?} uses method {upper}, unsupported by apic, imported as GET"
        ))
    }
}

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

// ---- v2.1 ----

/// Walk a v2.1 collection into mapped contracts.
fn map_v2_1(spec: &v2_1_0::Spec) -> Vec<MappedContract> {
    let mut out = Vec::new();
    walk_v2_1(&spec.item, Path::new(""), &mut out);
    out
}

fn walk_v2_1(items: &[v2_1_0::Items], dir: &Path, out: &mut Vec<MappedContract>) {
    let mut taken = HashSet::new();
    for item in items {
        match item {
            v2_1_0::Items::ItemGroup(group) => {
                let name = group.name.as_deref().unwrap_or("folder");
                let slug = unique_slug(&mut taken, &slugify(name));
                let child_dir = dir.join(&slug);
                walk_v2_1(&group.item, &child_dir, out);
            }
            v2_1_0::Items::Item(it) => {
                out.push(mapped(raw_request_v2_1(it), dir, &mut taken));
            }
        }
    }
}

fn raw_request_v2_1(item: &v2_1_0::Item) -> RawRequest {
    let req = &item.request;

    let name = item.name.clone().unwrap_or_else(|| "request".to_string());
    let description = item
        .description
        .as_ref()
        .or(req.description.as_ref())
        .and_then(description_text_v2_1);
    let method = req.method.clone().unwrap_or_else(|| "GET".to_string());
    let raw_url = req.url.as_ref().map(url_raw_v2_1).unwrap_or_default();
    let query_docs = match &req.url {
        Some(v2_1_0::Url::UrlClass(u)) => query_docs(u.query.as_ref()),
        _ => Vec::new(),
    };

    let headers = match &req.header {
        Some(list) => list
            .iter()
            .filter(|h| !h.disabled.unwrap_or(false))
            .map(|h| (h.key.clone(), h.value.clone()))
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };

    let responses = item
        .response
        .as_ref()
        .map(|rs| {
            rs.iter()
                .map(|r| {
                    let code = r.code.unwrap_or(0) as u16;
                    let status = r.status.clone().unwrap_or_else(|| code.to_string());
                    RawResponse {
                        code,
                        status,
                        body: r.body.clone(),
                        headers: key_values(r.header.as_ref()),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    RawRequest {
        name,
        description,
        method,
        raw_url,
        headers,
        body: req.body.clone(),
        query_docs,
        responses,
    }
}

fn description_text_v2_1(d: &v2_1_0::DescriptionUnion) -> Option<String> {
    match d {
        v2_1_0::DescriptionUnion::String(s) => Some(s.clone()),
        v2_1_0::DescriptionUnion::Description(desc) => desc.content.clone(),
    }
}

fn url_raw_v2_1(url: &v2_1_0::Url) -> String {
    match url {
        v2_1_0::Url::String(s) => s.clone(),
        v2_1_0::Url::UrlClass(u) => u.raw.clone().unwrap_or_default(),
    }
}

// ---- v2.0 (same shape) ----

fn map_v2_0(spec: &v2_0_0::Spec) -> Vec<MappedContract> {
    let mut out = Vec::new();
    walk_v2_0(&spec.item, Path::new(""), &mut out);
    out
}

fn walk_v2_0(items: &[v2_0_0::Items], dir: &Path, out: &mut Vec<MappedContract>) {
    let mut taken = HashSet::new();
    for item in items {
        match item {
            v2_0_0::Items::ItemGroup(group) => {
                let name = group.name.as_deref().unwrap_or("folder");
                let slug = unique_slug(&mut taken, &slugify(name));
                let child_dir = dir.join(&slug);
                walk_v2_0(&group.item, &child_dir, out);
            }
            v2_0_0::Items::Item(it) => {
                out.push(mapped(raw_request_v2_0(it), dir, &mut taken));
            }
        }
    }
}

fn raw_request_v2_0(item: &v2_0_0::Item) -> RawRequest {
    let req = &item.request;

    let name = item.name.clone().unwrap_or_else(|| "request".to_string());
    let description = item
        .description
        .as_ref()
        .or(req.description.as_ref())
        .and_then(description_text_v2_0);
    let method = req.method.clone().unwrap_or_else(|| "GET".to_string());
    let raw_url = req.url.as_ref().map(url_raw_v2_0).unwrap_or_default();
    let query_docs = match &req.url {
        Some(v2_0_0::Url::UrlClass(u)) => query_docs(u.query.as_ref()),
        _ => Vec::new(),
    };

    let headers = match &req.header {
        Some(list) => list
            .iter()
            .filter(|h| !h.disabled.unwrap_or(false))
            .map(|h| (h.key.clone(), h.value.clone()))
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };

    let responses = item
        .response
        .as_ref()
        .map(|rs| {
            rs.iter()
                .map(|r| {
                    let code = r.code.unwrap_or(0) as u16;
                    let status = r.status.clone().unwrap_or_else(|| code.to_string());
                    RawResponse {
                        code,
                        status,
                        body: r.body.clone(),
                        headers: key_values(r.header.as_ref()),
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    RawRequest {
        name,
        description,
        method,
        raw_url,
        headers,
        body: req.body.clone(),
        query_docs,
        responses,
    }
}

fn description_text_v2_0(d: &v2_0_0::DescriptionUnion) -> Option<String> {
    match d {
        v2_0_0::DescriptionUnion::String(s) => Some(s.clone()),
        v2_0_0::DescriptionUnion::Description(desc) => desc.content.clone(),
    }
}

fn url_raw_v2_0(url: &v2_0_0::Url) -> String {
    match url {
        v2_0_0::Url::String(s) => s.clone(),
        v2_0_0::Url::UrlClass(u) => u.raw.clone().unwrap_or_default(),
    }
}

// ---- v1.0.0 (flat requests + folder-by-id reconstruction, no auth) ----

fn map_v1(spec: &v1_0_0::Spec) -> Vec<MappedContract> {
    use std::collections::HashMap;

    let by_id: HashMap<&str, &v1_0_0::Request> =
        spec.requests.iter().map(|r| (r.id.as_str(), r)).collect();

    let mut out = Vec::new();
    let mut placed: HashSet<&str> = HashSet::new();

    // Folders → directories; their `order` lists request ids.
    if let Some(folders) = &spec.folders {
        for folder in folders {
            let dir = PathBuf::from(slugify(&folder.name));
            let mut taken = HashSet::new();
            for id in &folder.order {
                if let Some(req) = by_id.get(id.as_str()) {
                    placed.insert(id.as_str());
                    push_v1_request(req, &dir, &mut taken, &mut out);
                }
            }
        }
    }

    // Unfoldered requests at the root.
    let mut root_taken = HashSet::new();
    for req in &spec.requests {
        if !placed.contains(req.id.as_str()) {
            push_v1_request(req, Path::new(""), &mut root_taken, &mut out);
        }
    }

    out
}

fn push_v1_request(
    req: &v1_0_0::Request,
    dir: &Path,
    taken: &mut HashSet<String>,
    out: &mut Vec<MappedContract>,
) {
    out.push(mapped(raw_request_v1(req), dir, taken));
}

fn raw_request_v1(req: &v1_0_0::Request) -> RawRequest {
    // v1 stores the complete URL as a plain string.
    let raw_url = req.url.clone();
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
    RawRequest {
        name: req.name.clone(),
        description: req.description.clone(),
        method: req.method.clone(),
        raw_url,
        headers: parse_v1_headers(&req.headers),
        body: Some(body),
        query_docs: Vec::new(),
        responses: Vec::new(),
    }
}

/// v1 stores headers as a single newline-separated `"Key: Value"` string.
fn parse_v1_headers(headers: &str) -> Vec<(String, String)> {
    headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect()
}

/// Map any supported collection version to contracts.
fn map(collection: &PostmanCollection) -> Vec<MappedContract> {
    match collection {
        PostmanCollection::V1_0_0(spec) => map_v1(spec),
        PostmanCollection::V2_0_0(spec) => map_v2_0(spec),
        PostmanCollection::V2_1_0(spec) => map_v2_1(spec),
    }
}

/// Write mapped contracts under `dest_base`. Each contract's `rel_path` is
/// confined under `dest_base` (rejecting `..` escapes), its parent directories
/// are created, and the pretty-printed JSON is written. An existing file is left
/// untouched (erroring) unless `overwrite` is set. Returns the number of files
/// written.
pub(crate) fn write_contracts(
    dest_base: &Path,
    mapped: &[MappedContract],
    overwrite: bool,
) -> Result<usize, String> {
    let mut written = 0usize;
    for item in mapped {
        let path = confine_to_dir(dest_base, &item.rel_path)?;
        if !overwrite && path.exists() {
            return Err(format!(
                "{} already exists, pass --force to overwrite",
                path.display()
            ));
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create {}: {err}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(&item.contract)
            .map_err(|err| format!("failed to serialize contract: {err}"))?;
        fs::write(&path, json)
            .map_err(|err| format!("failed to write {}: {err}", path.display()))?;
        written += 1;
    }
    Ok(written)
}

/// The result of a successful `convert::run`, for the caller to report.
pub struct ConvertOutcome {
    pub written: usize,
    pub destination: std::path::PathBuf,
    pub warnings: Vec<String>,
    /// Environment files written, `0` for importers that write none.
    pub environments: usize,
}

/// Parses the collection at `collection_path`, maps it, writes contracts under
/// `dest_base`, and returns what happened. Does not print — the caller reports.
pub fn run(
    collection_path: &Path,
    dest_base: &Path,
    overwrite: bool,
) -> Result<ConvertOutcome, String> {
    let collection = converter::from_path(collection_path)?;
    let mapped = map(&collection);
    if mapped.is_empty() {
        return Err("collection contained no convertible requests".to_string());
    }
    let written = write_contracts(dest_base, &mapped, overwrite)?;
    let warnings: Vec<String> = mapped.iter().filter_map(|m| m.warning.clone()).collect();
    Ok(ConvertOutcome {
        written,
        destination: dest_base.to_path_buf(),
        warnings,
        environments: 0,
    })
}

/// Parses the OpenAPI 3.x or Swagger 2.0 spec (JSON or YAML) at `spec_path`,
/// maps each operation to a contract, writes them under `dest_base`, and
/// returns what happened. Does not print, the caller reports.
pub fn run_openapi(
    spec_path: &Path,
    dest_base: &Path,
    overwrite: bool,
) -> Result<ConvertOutcome, String> {
    let spec = crate::openapi::from_path(spec_path)?;
    let (mapped, mut warnings) = crate::openapi::map(&spec)?;
    if mapped.is_empty() {
        return Err("spec contained no operations to convert".to_string());
    }
    let written = write_contracts(dest_base, &mapped, overwrite)?;
    warnings.extend(mapped.iter().filter_map(|m| m.warning.clone()));
    Ok(ConvertOutcome {
        written,
        destination: dest_base.to_path_buf(),
        warnings,
        environments: 0,
    })
}

/// Imports the Bruno collection folder at `dir`: contracts under `dest_base`
/// and environments under `apic_dir/env`. Checks every target first and
/// writes nothing when one exists and `overwrite` is off.
pub fn run_bruno(
    dir: &Path,
    dest_base: &Path,
    apic_dir: &Path,
    overwrite: bool,
) -> Result<ConvertOutcome, String> {
    let converted = crate::bruno::convert(dir)?;
    if converted.contracts.is_empty() {
        return Err("collection contained no convertible requests".to_string());
    }
    let env_base = crate::env::env_dir(apic_dir);
    let mut taken = HashSet::new();
    // (shared path, shared values, local path when the env has secrets)
    let mut envs = Vec::new();
    for (name, env) in &converted.envs {
        let slug = unique_slug(&mut taken, &slugify(name));
        let shared = confine_to_dir(&env_base, Path::new(&format!("{slug}.toml")))?;
        let local = if env.secrets.is_empty() {
            None
        } else {
            Some(confine_to_dir(
                &env_base,
                Path::new(&format!("{slug}.local.toml")),
            )?)
        };
        envs.push((shared, local, env));
    }
    if !overwrite {
        let contract_paths = converted
            .contracts
            .iter()
            .map(|m| confine_to_dir(dest_base, &m.rel_path))
            .collect::<Result<Vec<_>, _>>()?;
        let env_paths = envs
            .iter()
            .flat_map(|(shared, local, _)| std::iter::once(shared).chain(local.as_ref()));
        if let Some(p) = contract_paths.iter().chain(env_paths).find(|p| p.exists()) {
            return Err(format!(
                "{} already exists, pass --force to overwrite",
                p.display()
            ));
        }
    }
    let written = write_contracts(dest_base, &converted.contracts, overwrite)?;
    if !envs.is_empty() {
        fs::create_dir_all(&env_base)
            .map_err(|err| format!("failed to create {}: {err}", env_base.display()))?;
    }
    let table = |pairs: Vec<(&str, &str)>| -> Result<String, String> {
        let t: toml::Table = pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), toml::Value::String(v.to_string())))
            .collect();
        toml::to_string(&t).map_err(|err| format!("failed to serialize environment: {err}"))
    };
    let put = |path: &Path, text: String| {
        fs::write(path, text).map_err(|err| format!("failed to write {}: {err}", path.display()))
    };
    for (shared, local, env) in &envs {
        let vars = env
            .vars
            .iter()
            .filter(|v| v.enabled)
            .map(|v| (v.name.as_str(), v.value.as_str()))
            .collect();
        put(shared, table(vars)?)?;
        if let Some(local) = local {
            put(
                local,
                table(env.secrets.iter().map(|s| (s.as_str(), "")).collect())?,
            )?;
        }
    }
    if !envs.is_empty() {
        crate::env::ensure_gitignore(apic_dir)?;
    }
    Ok(ConvertOutcome {
        written,
        destination: dest_base.to_path_buf(),
        warnings: converted.warnings,
        environments: envs.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_basic() {
        assert_eq!(slugify("Get User By ID"), "get_user_by_id");
        assert_eq!(slugify("create/login!!"), "create_login");
        assert_eq!(slugify("  spaced  "), "spaced");
        assert_eq!(slugify(""), "unnamed");
        assert_eq!(slugify("***"), "unnamed");
    }

    #[test]
    fn slug_unique_appends_suffix() {
        let mut taken = HashSet::new();
        assert_eq!(unique_slug(&mut taken, "user"), "user");
        assert_eq!(unique_slug(&mut taken, "user"), "user_2");
        assert_eq!(unique_slug(&mut taken, "user"), "user_3");
        assert_eq!(unique_slug(&mut taken, "auth"), "auth");
    }

    #[test]
    fn split_raw_url_makes_string_and_query() {
        let (url, query) = split_raw_url(
            "https://api.example.com/v1/users/:id?page=2&q=x#frag",
            decode_query,
        );
        assert_eq!(url, "https://api.example.com/v1/users/{id}");
        assert_eq!(query.len(), 2);
        assert_eq!(query[0].name, "page");
        assert_eq!(query[0].value, "2");
    }

    #[test]
    fn url_full() {
        let (url, query) = split_raw_url(
            "https://api.example.com/v1/users/:id?limit=10&page=2",
            decode_query,
        );
        assert_eq!(url, "https://api.example.com/v1/users/{id}");
        assert_eq!(query.len(), 2);
        assert_eq!(query[0].name, "limit");
        assert_eq!(query[0].value, "10");
    }

    #[test]
    fn url_template_host_no_scheme() {
        let (url, query) = split_raw_url("{{baseUrl}}/auth/login", decode_query);
        assert_eq!(url, "{{baseUrl}}/auth/login");
        assert!(query.is_empty());
    }

    #[test]
    fn url_host_only() {
        let (url, query) = split_raw_url("https://example.com", decode_query);
        assert_eq!(url, "https://example.com");
        assert!(query.is_empty());
    }

    #[test]
    fn build_maps_core_fields() {
        let raw = RawRequest {
            name: "Get User".into(),
            description: Some("fetch a user".into()),
            method: "get".into(),
            raw_url: "https://api.example.com/users/:id".into(),
            headers: vec![("Accept".into(), "application/json".into())],
            body: None,
            query_docs: vec![],
            responses: vec![RawResponse {
                code: 200,
                status: "200 OK".into(),
                body: Some("{\"id\":1}".into()),
                headers: vec![],
            }],
        };
        let c = build_contract(raw, &mut Vec::new());
        assert_eq!(c.name, "Get User");
        assert!(matches!(c.method, crate::json::Method::GET));
        assert_eq!(c.headers.len(), 1);
        assert_eq!(c.headers[0].name, "Accept");
        assert_eq!(c.responses.len(), 1);
        assert_eq!(c.responses[0].code, 200);
        assert!(c.responses[0].schema.is_some());
        assert!(c.request.is_none());
    }

    #[test]
    fn build_body_parses_json_else_string() {
        assert_eq!(
            body_example(Some("{\"a\":1}")),
            Some(serde_json::json!({"a": 1}))
        );
        assert_eq!(
            body_example(Some("plain text")),
            Some(serde_json::Value::String("plain text".into()))
        );
        assert_eq!(body_example(Some("   ")), None);
        assert_eq!(body_example(None), None);
    }

    fn v2_1_collection(json: &str) -> v2_1_0::Spec {
        match crate::converter::from_slice(json.as_bytes()).unwrap() {
            PostmanCollection::V2_1_0(s) => s,
            _ => panic!("expected a v2.1 collection"),
        }
    }

    #[test]
    fn v2_1_mirrors_folders_and_maps_request() {
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "item": [
            { "name": "users", "item": [
              { "name": "Get User",
                "request": { "method": "GET", "header": [],
                  "url": { "raw": "https://api.example.com/users/:id" } },
                "response": [] }
            ] }
          ]
        }"#;
        let mapped = map_v2_1(&v2_1_collection(json));
        assert_eq!(mapped.len(), 1);
        assert_eq!(
            mapped[0].rel_path,
            std::path::Path::new("users").join("get_user.json")
        );
        assert!(matches!(
            mapped[0].contract.method,
            crate::json::Method::GET
        ));
    }

    #[test]
    fn v2_1_unsupported_method_warns_supported_ones_do_not() {
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "item": [
            { "name": "Trace",
              "request": { "method": "TRACE", "url": { "raw": "https://api.example.com/x" } },
              "response": [] },
            { "name": "Preflight",
              "request": { "method": "OPTIONS", "url": { "raw": "https://api.example.com/x" } },
              "response": [] }
          ]
        }"#;
        let mapped = map_v2_1(&v2_1_collection(json));
        assert_eq!(mapped.len(), 2);
        // TRACE is not modeled by apic — imported as GET, with a warning.
        assert!(matches!(
            mapped[0].contract.method,
            crate::json::Method::GET
        ));
        let warning = mapped[0].warning.as_deref().expect("warning for TRACE");
        assert!(warning.contains("TRACE"), "{warning}");
        assert!(warning.contains("Trace"), "{warning}");
        // OPTIONS is natively supported now — mapped as OPTIONS, no warning.
        assert!(matches!(
            mapped[1].contract.method,
            crate::json::Method::OPTIONS
        ));
        assert!(mapped[1].warning.is_none());
    }

    #[test]
    fn v2_1_auth_block_is_ignored() {
        // apic has no auth concept; Postman `auth` blocks (any shape, including
        // the empty `"auth": {}` "inherit from parent") are ignored, never
        // mapped to a header, and never cause a parse failure.
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "item": [
            { "name": "Empty",
              "request": { "method": "POST", "auth": {},
                "url": { "raw": "https://api.example.com/login" } },
              "response": [] },
            { "name": "Bearer",
              "request": { "method": "GET",
                "auth": { "type": "bearer", "bearer": [ { "key": "token", "value": "abc123" } ] },
                "url": { "raw": "https://api.example.com/me" } },
              "response": [] }
          ]
        }"#;
        let mapped = map_v2_1(&v2_1_collection(json));
        assert_eq!(mapped.len(), 2);
        // Neither the empty nor the populated auth block produces a header.
        for contract in mapped.iter().map(|m| &m.contract) {
            assert!(contract.headers.iter().all(|h| h.name != "Authorization"));
        }
    }

    #[test]
    fn v2_1_keeps_query_docs_and_response_headers() {
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "item": [
            { "name": "List",
              "request": { "method": "GET",
                "url": { "raw": "https://h/x?page=2",
                  "query": [ { "key": "page", "value": "2", "description": "Page number" } ] } },
              "response": [
                { "code": 200, "status": "OK", "header": [ { "key": "Link", "value": "<next>" } ] },
                { "code": 500, "status": "Err", "header": "Content-Type: text/plain" }
              ] }
          ]
        }"#;
        let mapped = map_v2_1(&v2_1_collection(json));
        let c = &mapped[0].contract;
        assert_eq!(c.query[0].description.as_deref(), Some("Page number"));
        assert_eq!(c.responses[0].headers[0].name, "Link");
        // A string header list is not an error, just no headers.
        assert!(c.responses[1].headers.is_empty());
    }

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
        assert_eq!(
            (q[0].name.as_str(), q[0].value.as_str()),
            ("sort by", "a&b")
        );
        assert_eq!(q[0].description.as_deref(), Some("Order"));
        assert_eq!(q[1].value, "{{tok}}");
    }

    #[test]
    fn v2_1_reads_the_description_from_the_request_too() {
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "item": [
            { "name": "Get",
              "request": { "method": "GET", "description": "Fetch it",
                "url": { "raw": "https://api.example.com/x" } } }
          ]
        }"#;
        let mapped = map_v2_1(&v2_1_collection(json));
        assert_eq!(mapped[0].contract.description.as_deref(), Some("Fetch it"));
    }

    #[test]
    fn v1_folders_group_requests_by_id() {
        let json = r#"{
          "id": "col1", "name": "Legacy", "order": [],
          "folders": [ { "id": "f1", "name": "Users", "description": "", "order": ["r1"] } ],
          "requests": [
            { "id": "r1", "name": "List Users", "method": "GET", "headers": "",
              "url": "https://api.example.com/users", "collectionId": "col1" }
          ]
        }"#;
        let spec = match crate::converter::from_slice(json.as_bytes()).unwrap() {
            PostmanCollection::V1_0_0(s) => s,
            _ => panic!("expected a v1 collection"),
        };
        let mapped = map_v1(&spec);
        assert_eq!(mapped.len(), 1);
        assert_eq!(
            mapped[0].rel_path,
            std::path::Path::new("users").join("list_users.json")
        );
    }

    fn v2_0_collection(json: &str) -> v2_0_0::Spec {
        match crate::converter::from_slice(json.as_bytes()).unwrap() {
            PostmanCollection::V2_0_0(s) => s,
            _ => panic!("expected a v2.0 collection"),
        }
    }

    #[test]
    fn v2_0_mirrors_folders_and_maps_request() {
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.0.0/collection.json" },
          "item": [
            { "name": "users", "item": [
              { "name": "Get User",
                "request": { "method": "GET", "header": [],
                  "url": { "raw": "https://api.example.com/users/:id" } },
                "response": [] }
            ] }
          ]
        }"#;
        let mapped = map_v2_0(&v2_0_collection(json));
        assert_eq!(mapped.len(), 1);
        assert_eq!(
            mapped[0].rel_path,
            std::path::Path::new("users").join("get_user.json")
        );
        assert!(matches!(
            mapped[0].contract.method,
            crate::json::Method::GET
        ));
    }

    #[test]
    fn url_with_port_and_tricky_query() {
        let (url, query) = split_raw_url(
            "https://api.example.com:8080/v1/items?filter=a=b&q=x%20y",
            decode_query,
        );
        // The port travels with the host as part of the free-form url string.
        assert_eq!(url, "https://api.example.com:8080/v1/items");
        assert_eq!(query.len(), 2);
        // Only the first '=' splits key from value; the rest stays in the value.
        assert_eq!(query[0].name, "filter");
        assert_eq!(query[0].value, "a=b");
        // The value is stored decoded.
        assert_eq!(query[1].name, "q");
        assert_eq!(query[1].value, "x y");
    }

    #[test]
    fn v1_non_string_body_is_dropped() {
        let json = r#"{
          "id": "col1", "name": "Legacy", "order": ["r1"],
          "requests": [
            { "id": "r1", "name": "Make", "method": "POST", "headers": "",
              "url": "https://api.example.com/things",
              "rawModeData": ["chunk-a", "chunk-b"], "collectionId": "col1" }
          ]
        }"#;
        let spec = match crate::converter::from_slice(json.as_bytes()).unwrap() {
            PostmanCollection::V1_0_0(s) => s,
            _ => panic!("expected a v1 collection"),
        };
        let mapped = map_v1(&spec);
        assert_eq!(mapped.len(), 1);
        // A non-string v1 body (array rawModeData) is dropped gracefully, not panicked on.
        assert!(mapped[0].contract.request.is_none());
    }

    #[test]
    fn folder_and_request_same_name_do_not_collide() {
        let json = r#"{
          "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
          "item": [
            { "name": "users", "item": [
              { "name": "Get",
                "request": { "method": "GET", "url": { "raw": "https://api.example.com/users" } },
                "response": [] }
            ] },
            { "name": "users",
              "request": { "method": "GET", "url": { "raw": "https://api.example.com/users" } },
              "response": [] }
          ]
        }"#;
        let mapped = map_v2_1(&v2_1_collection(json));
        assert_eq!(mapped.len(), 2);
        let paths: Vec<String> = mapped
            .iter()
            .map(|m| m.rel_path.to_string_lossy().replace('\\', "/"))
            .collect();
        // The folder "users" claims `users/`; the sibling request "users" is
        // renamed to `users_2.json` so a directory and a file never clash.
        assert!(paths.contains(&"users/get.json".to_string()), "{paths:?}");
        assert!(paths.contains(&"users_2.json".to_string()), "{paths:?}");
    }

    #[test]
    fn write_creates_nested_files_and_refuses_overwrite() {
        let base = std::env::temp_dir().join("apic_convert_write_test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let mapped = vec![MappedContract {
            rel_path: std::path::Path::new("users").join("get_user.json"),
            contract: build_contract(
                RawRequest {
                    name: "Get User".into(),
                    description: None,
                    method: "GET".into(),
                    raw_url: "https://api.example.com/users/1".into(),
                    headers: vec![],
                    body: None,
                    query_docs: vec![],
                    responses: vec![],
                },
                &mut Vec::new(),
            ),
            warning: None,
        }];

        let n = write_contracts(&base, &mapped, false).unwrap();
        assert_eq!(n, 1);
        assert!(base.join("users").join("get_user.json").is_file());

        // Second write to the same path is refused, and points to --force.
        let err = write_contracts(&base, &mapped, false).unwrap_err();
        assert!(err.contains("already exists"));
        assert!(err.contains("--force"));

        // With overwrite, the same path is rewritten instead of erroring.
        let n = write_contracts(&base, &mapped, true).unwrap();
        assert_eq!(n, 1);

        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Maps one request with the given Postman `body` and `header` list in a
    /// v2.1 collection named `R`, checking the contract validates.
    fn map_body(body: serde_json::Value, header: serde_json::Value) -> MappedContract {
        let doc = serde_json::json!({
            "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json" },
            "item": [{ "name": "R", "request": {
                "method": "POST", "header": header, "body": body,
                "url": { "raw": "https://h/x" } }, "response": [] }]
        });
        let mut m = map_v2_1(&v2_1_collection(&doc.to_string()));
        let m = m.remove(0);
        crate::json::validate(&serde_json::to_string(&m.contract).unwrap()).unwrap();
        m
    }

    fn header_values(m: &MappedContract, name: &str) -> Vec<String> {
        m.contract
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.clone())
            .collect()
    }

    #[test]
    fn postman_body_formdata_becomes_parts() {
        let m = map_body(
            serde_json::json!({ "mode": "formdata", "formdata": [
                { "key": "t", "value": "hi", "type": "text", "contentType": "text/x", "description": "plain" },
                { "key": "f1", "type": "file", "src": "/tmp/a.png", "description": { "content": "obj" } },
                { "key": "f2", "type": "file", "src": ["C:\\x\\b.txt", "/tmp/c.txt"] },
                { "key": "f3", "type": "file", "src": null },
                { "key": "off", "value": "no", "disabled": true }
            ] }),
            serde_json::json!([]),
        );
        assert!(m.warning.is_none(), "{:?}", m.warning);
        let parts = m.contract.multipart.unwrap();
        let got: Vec<(&str, &str, Option<&str>)> = parts
            .iter()
            .map(|p| (p.name.as_str(), p.value.as_str(), p.filename.as_deref()))
            .collect();
        assert_eq!(
            got,
            [
                ("t", "hi", None),
                ("f1", "/tmp/a.png", Some("a.png")),
                ("f2", "C:\\x\\b.txt", Some("b.txt")),
                ("f2", "/tmp/c.txt", Some("c.txt")),
                ("f3", "", Some("")),
            ]
        );
        assert_eq!(parts[0].content_type.as_deref(), Some("text/x"));
        assert_eq!(parts[0].description.as_deref(), Some("plain"));
        assert_eq!(parts[1].description.as_deref(), Some("obj"));
        assert!(parts.iter().all(|p| p.name != "off"));
        assert!(m.contract.request.is_none());
    }

    #[test]
    fn postman_body_urlencoded_becomes_form_fields() {
        let body = serde_json::json!({ "mode": "urlencoded", "urlencoded": [
            { "key": "a", "value": "1" },
            { "key": "b", "value": "x" },
            { "key": "b", "value": "y" },
            { "key": "c", "value": "z", "disabled": true }
        ] });
        let m = map_body(body.clone(), serde_json::json!([]));
        assert_eq!(
            m.contract.request,
            Some(serde_json::json!({ "a": "1", "b": ["x", "y"] }))
        );
        assert_eq!(
            header_values(&m, "Content-Type"),
            ["application/x-www-form-urlencoded"]
        );
        let kept = "application/x-www-form-urlencoded; charset=utf-8";
        let m = map_body(
            body,
            serde_json::json!([{ "key": "content-type", "value": kept }]),
        );
        assert_eq!(header_values(&m, "content-type"), [kept]);
        assert_eq!(m.contract.headers.len(), 1);
    }

    #[test]
    fn postman_body_graphql() {
        let m = map_body(
            serde_json::json!({ "mode": "graphql", "graphql": {
                "query": "{ a }", "variables": "{\"id\": 1}", "operationName": "Op" } }),
            serde_json::json!([]),
        );
        let g = m.contract.graphql.unwrap();
        assert_eq!(g.query, "{ a }");
        assert_eq!(g.variables, Some(serde_json::json!({ "id": 1 })));
        assert_eq!(g.operation_name.as_deref(), Some("Op"));
        assert!(m.warning.is_none());

        let m = map_body(
            serde_json::json!({ "mode": "graphql", "graphql": { "query": "{ a }", "variables": "[1]" } }),
            serde_json::json!([]),
        );
        assert!(m.contract.graphql.unwrap().variables.is_none());
        assert!(m.warning.unwrap().contains("not a JSON object"));

        let m = map_body(
            serde_json::json!({ "mode": "graphql", "graphql": { "query": "", "variables": "" } }),
            serde_json::json!([]),
        );
        assert!(m.contract.graphql.is_none() && m.contract.request.is_none());
    }

    #[test]
    fn postman_body_raw_keeps_text() {
        let raw = |language: Option<&str>, text: &str, header: serde_json::Value| {
            let mut body = serde_json::json!({ "mode": "raw", "raw": text });
            if let Some(l) = language {
                body["options"] = serde_json::json!({ "raw": { "language": l } });
            }
            map_body(body, header)
        };
        let none = serde_json::json!([]);
        let m = raw(Some("xml"), "<a/>\n", none.clone());
        assert_eq!(m.contract.request, Some("<a/>\n".into()));
        assert_eq!(header_values(&m, "Content-Type"), ["application/xml"]);

        let m = raw(Some("text"), "{\"a\":1}", none.clone());
        assert_eq!(m.contract.request, Some("{\"a\":1}".into()));
        assert_eq!(header_values(&m, "Content-Type"), ["text/plain"]);

        let m = raw(None, "{\"a\":1}", none.clone());
        assert_eq!(m.contract.request, Some(serde_json::json!({ "a": 1 })));
        assert!(m.contract.headers.is_empty());

        let m = raw(None, "hi", none.clone());
        assert_eq!(m.contract.request, Some("hi".into()));
        assert_eq!(header_values(&m, "Content-Type"), ["text/plain"]);

        let m = raw(Some("json"), "{\"id\": {{id}}}", none.clone());
        assert_eq!(m.contract.request, Some("{\"id\": {{id}}}".into()));
        assert!(m.warning.unwrap().contains("not valid JSON"));

        let xml = serde_json::json!([{ "key": "Content-Type", "value": "text/xml" }]);
        let m = raw(Some("json"), "<a/>", xml);
        assert_eq!(m.contract.request, Some("<a/>".into()));
        assert_eq!(header_values(&m, "Content-Type"), ["text/xml"]);

        let json = serde_json::json!([{ "key": "Content-Type", "value": "application/json" }]);
        let m = raw(Some("text"), "{\"a\":1}", json);
        assert_eq!(m.contract.request, Some(serde_json::json!({ "a": 1 })));
    }

    #[test]
    fn postman_body_unsupported_or_disabled_is_left_out() {
        let m = map_body(
            serde_json::json!({ "mode": "file", "file": { "src": "a.bin" } }),
            serde_json::json!([]),
        );
        assert!(m.contract.request.is_none());
        let w = m.warning.unwrap();
        assert!(
            w.contains("R") && w.contains("file body is not supported"),
            "{w}"
        );

        let m = map_body(
            serde_json::json!({ "mode": "raw", "raw": "{\"a\":1}", "disabled": true }),
            serde_json::json!([]),
        );
        assert!(m.contract.request.is_none() && m.warning.is_none());
    }

    #[test]
    fn postman_body_v1_and_v2_0() {
        let v1 = serde_json::json!({
            "id": "c", "name": "C", "order": [], "folders": [],
            "requests": [
                { "id": "1", "name": "form", "method": "POST", "url": "https://h/1", "headers": "",
                  "dataMode": "params", "data": [
                    { "key": "t", "value": "hi", "type": "text", "enabled": true },
                    { "key": "f", "value": "/tmp/a.png", "type": "file", "enabled": true },
                    { "key": "off", "value": "no", "type": "text", "enabled": false } ] },
                { "id": "2", "name": "url", "method": "POST", "url": "https://h/2", "headers": "",
                  "dataMode": "urlencoded", "data": [ { "key": "a", "value": "1", "enabled": true } ] },
                { "id": "3", "name": "gql", "method": "POST", "url": "https://h/3", "headers": "",
                  "dataMode": "graphql", "graphqlModeData": { "query": "{ a }", "variables": "{}" } },
                { "id": "4", "name": "raw", "method": "POST", "url": "https://h/4", "headers": "",
                  "dataMode": "raw", "rawModeData": "{\"a\":1}" },
                { "id": "5", "name": "old", "method": "POST", "url": "https://h/5", "headers": "",
                  "dataMode": "raw", "data": "{\"b\":2}" }
            ]
        });
        let PostmanCollection::V1_0_0(spec) =
            crate::converter::from_slice(v1.to_string().as_bytes()).unwrap()
        else {
            panic!("expected v1");
        };
        let mapped = map_v1(&spec);
        let by = |n: &str| {
            let m = mapped
                .iter()
                .find(|m| m.rel_path == Path::new(&format!("{n}.json")))
                .unwrap_or_else(|| panic!("{n} missing"));
            crate::json::validate(&serde_json::to_string(&m.contract).unwrap()).unwrap();
            &m.contract
        };
        let parts = by("form").multipart.clone().unwrap();
        let got: Vec<(&str, &str, Option<&str>)> = parts
            .iter()
            .map(|p| (p.name.as_str(), p.value.as_str(), p.filename.as_deref()))
            .collect();
        assert_eq!(got, [("t", "hi", None), ("f", "/tmp/a.png", Some("a.png"))]);
        assert_eq!(by("url").request, Some(serde_json::json!({ "a": "1" })));
        assert_eq!(by("gql").graphql.as_ref().unwrap().query, "{ a }");
        assert_eq!(by("raw").request, Some(serde_json::json!({ "a": 1 })));
        assert_eq!(by("old").request, Some(serde_json::json!({ "b": 2 })));

        let v2 = serde_json::json!({
            "info": { "name": "X", "schema": "https://schema.getpostman.com/json/collection/v2.0.0/collection.json" },
            "item": [{ "name": "R", "request": { "method": "POST", "header": [],
                "url": "https://h/x",
                "body": { "mode": "formdata", "formdata": [ { "key": "t", "value": "hi" } ] } },
                "response": [] }]
        });
        let mapped = map_v2_0(&v2_0_collection(&v2.to_string()));
        let parts = mapped[0].contract.multipart.clone().unwrap();
        assert_eq!(
            (parts[0].name.as_str(), parts[0].value.as_str()),
            ("t", "hi")
        );
    }
}
