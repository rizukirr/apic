//! `apic convert`: import a Postman collection or an OpenAPI spec as apic
//! contract files.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::converter;
use crate::converter::{PostmanCollection, v1_0_0, v2_0_0, v2_1_0};
use crate::file::confine_to_dir;
use crate::json::{Header, JsonContent, Query, Response, method_from_str};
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

    /// Raw request body text (e.g. Postman `body.raw`), if any.
    body: Option<String>,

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

/// Query param descriptions by key from a structured Postman URL's `query`.
/// A description may be a string or an object with `content`.
fn query_docs(list: Option<&serde_json::Value>) -> Vec<(String, String)> {
    list.and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|q| {
                    let key = q.get("key")?.as_str()?;
                    let doc = q.get("description")?;
                    let doc = doc
                        .as_str()
                        .or_else(|| doc.get("content").and_then(|c| c.as_str()))?;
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

/// Build an apic contract from extracted primitives.
fn build_contract(raw: RawRequest) -> JsonContent {
    let headers = raw
        .headers
        .into_iter()
        .map(|(name, value)| Header {
            name,
            value,
            required: false,
        })
        .collect();

    let request = raw
        .body
        .as_deref()
        .and_then(|text| body_example(Some(text)));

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
            // Postman `formdata` import is a later stage. Until then every
            // converted response carries a JSON body or none.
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
        multipart: None,
        graphql: None,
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
                let raw = raw_request_v2_1(it);
                let slug = unique_slug(&mut taken, &slugify(&raw.name));
                let warning = method_warning(&raw.method, &raw.name);
                out.push(MappedContract {
                    rel_path: dir.join(format!("{slug}.json")),
                    contract: build_contract(raw),
                    warning,
                });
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

    let body = req.body.as_ref().and_then(|b| b.raw.clone());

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
        body,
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
                let raw = raw_request_v2_0(it);
                let slug = unique_slug(&mut taken, &slugify(&raw.name));
                let warning = method_warning(&raw.method, &raw.name);
                out.push(MappedContract {
                    rel_path: dir.join(format!("{slug}.json")),
                    contract: build_contract(raw),
                    warning,
                });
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

    let body = req.body.as_ref().and_then(|b| b.raw.clone());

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
        body,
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
    let raw = raw_request_v1(req);
    let slug = unique_slug(taken, &slugify(&raw.name));
    let warning = method_warning(&raw.method, &raw.name);
    out.push(MappedContract {
        rel_path: dir.join(format!("{slug}.json")),
        contract: build_contract(raw),
        warning,
    });
}

fn raw_request_v1(req: &v1_0_0::Request) -> RawRequest {
    // v1 stores the complete URL as a plain string.
    let raw_url = req.url.clone();
    // v1 raw body may be any JSON shape; only a string carries a payload apic maps.
    let body = req
        .raw_mode_data
        .as_ref()
        .and_then(|v| v.as_str())
        .map(str::to_string);
    RawRequest {
        name: req.name.clone(),
        description: req.description.clone(),
        method: req.method.clone(),
        raw_url,
        headers: parse_v1_headers(&req.headers),
        body,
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
        let c = build_contract(raw);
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
            contract: build_contract(RawRequest {
                name: "Get User".into(),
                description: None,
                method: "GET".into(),
                raw_url: "https://api.example.com/users/1".into(),
                headers: vec![],
                body: None,
                query_docs: vec![],
                responses: vec![],
            }),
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
}
