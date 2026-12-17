//! Sending a contract's request over the network.
//!
//! [`prepare`] is pure: it fills variables, appends the query, sets the body
//! and refuses a request that cannot be sent. [`execute`] performs it with
//! `ureq`. A non-2xx reply is a normal [`Reply`], not an error.

use crate::file::confine_to_dir;
use crate::json::{DEFAULT_GRPC_TIMEOUT_MS, JsonContent, Part, WsContent, method_str};
use crate::url::encode_component;
use crate::vars::{Vars, fill_url as fill_url_text, fill_url_with, substitute};
use serde_json::Value;
use std::path::Path;
use std::time::{Duration, Instant};
use ureq::http::{Method, Request, Uri, header};

/// The largest response body, or total of streamed replies, read into memory.
pub(crate) const BODY_LIMIT: u64 = 50 * 1024 * 1024;

/// What a streamed message counts toward [`BODY_LIMIT`] besides its content,
/// so that a flood of empty messages reaches it too.
const MESSAGE_COST: u64 = 256;

/// The error for streamed replies past [`BODY_LIMIT`].
pub(crate) fn over_limit() -> String {
    format!(
        "The replies are larger than {} MiB in total",
        BODY_LIMIT / (1024 * 1024)
    )
}

/// Adds a streamed message of `bytes` to `total`, refusing one that takes it
/// past [`BODY_LIMIT`].
pub(crate) fn count_message(total: &mut u64, bytes: usize) -> Result<(), String> {
    *total += bytes as u64 + MESSAGE_COST;
    if *total > BODY_LIMIT {
        return Err(over_limit());
    }
    Ok(())
}

/// The most redirects followed for one send.
const MAX_REDIRECTS: u32 = 5;

/// A request ready to send.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// The HTTP method, e.g. `POST`.
    pub method: String,
    /// The full URL with variables filled and the query appended.
    pub url: String,
    /// Request headers in contract order.
    pub headers: Vec<(String, String)>,
    /// The body bytes, `None` when the request has no body.
    pub body: Option<Vec<u8>>,
}

/// A response received from the server.
#[derive(Debug, Clone)]
pub struct Reply {
    /// The status code, e.g. 200.
    pub status: u16,
    /// The canonical reason phrase for the status, empty when unknown.
    pub reason: String,
    /// Response headers in received order.
    pub headers: Vec<(String, String)>,
    /// The raw body.
    pub body: Vec<u8>,
    /// Time from sending to the end of the body.
    pub elapsed: Duration,
}

/// Fills variables in every string inside `value`. Object keys stay as
/// written.
pub(crate) fn substitute_json(value: &Value, vars: &Vars) -> Value {
    match value {
        Value::String(s) => Value::String(substitute(s, vars).0),
        Value::Array(items) => {
            Value::Array(items.iter().map(|v| substitute_json(v, vars)).collect())
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), substitute_json(v, vars)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A multipart boundary unlikely to occur in any part.
fn boundary() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("apic-boundary-{nanos:x}")
}

/// Strips CR, LF and `"` so a value cannot break out of a part header.
fn header_safe(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '"'))
        .collect()
}

/// Builds a `multipart/form-data` body. A file part reads the file at its
/// filled `value`, resolved against `project_root` and confined to it.
fn multipart_body(
    parts: &[Part],
    vars: &Vars,
    project_root: &Path,
    boundary: &str,
) -> Result<Vec<u8>, String> {
    let mut body: Vec<u8> = Vec::new();
    for part in parts {
        let value = substitute(&part.value, vars).0;
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        let name = header_safe(&part.name);
        match &part.filename {
            Some(filename) => {
                if value.trim().is_empty() {
                    return Err(format!(
                        "File part `{}` has no file path in its value",
                        part.name
                    ));
                }
                let path = confine_to_dir(project_root, &project_root.join(value.trim()))?;
                let bytes = std::fs::read(&path).map_err(|err| {
                    format!(
                        "File part `{}`: cannot read {}: {}",
                        part.name,
                        path.display(),
                        err
                    )
                })?;
                let content_type = part
                    .content_type
                    .as_deref()
                    .unwrap_or("application/octet-stream");
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{}\"\r\nContent-Type: {}\r\n\r\n",
                        header_safe(filename),
                        header_safe(content_type)
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(&bytes);
            }
            None => {
                body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n").as_bytes(),
                );
                if let Some(ct) = &part.content_type {
                    body.extend_from_slice(
                        format!("Content-Type: {}\r\n", header_safe(ct)).as_bytes(),
                    );
                }
                body.extend_from_slice(b"\r\n");
                body.extend_from_slice(value.as_bytes());
            }
        }
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    Ok(body)
}

/// The contract's URL with each name in `masked` shown as its `$name` text,
/// not encoded.
fn shown_url(contract: &JsonContent, masked: &Vars) -> String {
    fill_url_with(&contract.url, masked, &str::to_string).0
}

/// The contract's URL filled from `vars`. Refuses a URL with an unfilled
/// `{name}` path param.
pub(crate) fn ready_url(contract: &JsonContent, vars: &Vars) -> Result<String, String> {
    let (url, missing) = fill_url_text(&contract.url, vars);
    match missing.first() {
        None => Ok(url),
        Some(name) => Err(format!(
            "The URL needs a value for {{{name}}}: set `{name}` in the environment or pass --var {name}=VALUE"
        )),
    }
}

/// Appends every query entry to `url` as `name=value`, filled from `vars` and
/// percent-encoded.
pub(crate) fn append_query(url: &mut String, contract: &JsonContent, vars: &Vars) {
    for q in &contract.query {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str(&encode_component(&substitute(&q.name, vars).0));
        url.push('=');
        url.push_str(&encode_component(&substitute(&q.value, vars).0));
    }
}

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

/// The contract's headers with values filled from `vars`, plus the
/// `Content-Type` the body needs: `application/json` for a JSON body unless
/// the contract sets one, or `multipart_type` for a multipart body, replacing
/// any the contract sets.
pub(crate) fn build_headers(
    contract: &JsonContent,
    vars: &Vars,
    multipart_type: &str,
) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = contract
        .headers
        .iter()
        .map(|h| (h.name.clone(), substitute(&h.value, vars).0))
        .collect();
    let is_content_type = |h: &(String, String)| h.0.eq_ignore_ascii_case("content-type");
    if contract.request.is_some() || contract.graphql.is_some() {
        if !headers.iter().any(is_content_type) {
            headers.push(("Content-Type".into(), "application/json".into()));
        }
    } else if contract.multipart.is_some() {
        headers.retain(|h| !is_content_type(h));
        headers.push(("Content-Type".into(), multipart_type.to_string()));
    }
    headers
}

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

/// Builds the request for `contract` with `vars`, reading file parts under
/// `project_root`. Refuses a URL with an unfilled `{name}` path param, a URL
/// that is not `http://` or `https://` or cannot be requested, a header that
/// cannot be sent, and an unreadable file part.
pub fn prepare(
    contract: &JsonContent,
    vars: &Vars,
    project_root: &Path,
) -> Result<Prepared, String> {
    let mut url = ready_url(contract, vars)?;
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(format!(
            "The URL must start with http:// or https:// after filling variables: {}",
            contract.url
        ));
    }
    append_query(&mut url, contract, vars);

    let boundary = boundary();
    let headers = build_headers(
        contract,
        vars,
        &format!("multipart/form-data; boundary={boundary}"),
    );
    let body = if let Some(json) = &contract.request {
        let filled = substitute_json(json, vars);
        Some(match wire_body(content_type(&headers), &filled) {
            WireBody::Text(text) => text.as_bytes().to_vec(),
            WireBody::Form(fields) => form_text(&fields).into_bytes(),
            WireBody::Json => serde_json::to_vec(&filled)
                .map_err(|err| format!("Failed to encode the request body: {err}"))?,
        })
    } else if let Some(graphql) = &contract.graphql {
        let body = graphql.envelope(|v| substitute_json(v, vars));
        Some(
            serde_json::to_vec(&body)
                .map_err(|err| format!("Failed to encode the GraphQL body: {err}"))?,
        )
    } else if let Some(parts) = &contract.multipart {
        Some(multipart_body(parts, vars, project_root, &boundary)?)
    } else {
        None
    };

    let prepared = Prepared {
        method: method_str(&contract.method),
        url,
        headers,
        body,
    };
    parse_url(&prepared.url).map_err(|why| format!("{why}: {}", contract.url))?;
    request_head(&prepared)?;
    Ok(prepared)
}

/// What [`prepare`] would build, with every defined variable's value shown as
/// `$name`. Made by [`preview`].
#[derive(Debug)]
pub struct Preview {
    /// The HTTP method, e.g. `POST`.
    pub method: String,
    /// The real scheme, host and port, without any `user:pass@`.
    pub target: String,
    /// The URL with the query appended, values redacted.
    pub url: String,
    /// Headers in the order [`prepare`] builds them, values redacted except a
    /// `Content-Type` that [`prepare`] adds itself.
    pub headers: Vec<(String, String)>,
    /// The body, redacted.
    pub body: PreviewBody,
    /// Variable names used but not defined, each once, in first-seen order.
    pub undefined: Vec<String>,
}

/// The body of a [`Preview`].
#[derive(Debug)]
pub enum PreviewBody {
    /// No body.
    None,
    /// A JSON body, redacted.
    Json(Value),
    /// A text or form body, redacted.
    Text(String),
    /// A multipart body, one entry per part.
    Parts(Vec<PartPreview>),
    /// A WebSocket contract's messages: name and content, redacted. A text
    /// message is a JSON string.
    Websocket(Vec<(String, Value)>),
    /// A gRPC contract's call: `/service/rpc` as written in the contract and
    /// its messages, redacted.
    Grpc { path: String, messages: Vec<Value> },
}

/// One multipart part of a [`Preview`]. A text part sets `value`. A file part
/// sets `file`, `filename` and `size`, never the file's bytes.
#[derive(Debug)]
pub struct PartPreview {
    pub name: String,
    /// A text part's value, redacted.
    pub value: Option<String>,
    /// A file part's path, redacted.
    pub file: Option<String>,
    pub filename: Option<String>,
    pub content_type: Option<String>,
    /// A file part's size in bytes.
    pub size: Option<u64>,
}

/// `scheme://host[:port]` of `url`, without any `user:pass@`.
fn origin(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return String::new();
    };
    let rest = &url[scheme_end + 3..];
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    format!("{}{host}", &url[..scheme_end + 3])
}

/// Pushes each name in `names` onto `out` unless it is already there.
fn note(out: &mut Vec<String>, names: Vec<String>) {
    for name in names {
        if !out.contains(&name) {
            out.push(name);
        }
    }
}

/// Notes the undefined names in every string inside `value`, in order.
fn json_undefined(value: &Value, vars: &Vars, out: &mut Vec<String>) {
    match value {
        Value::String(s) => note(out, substitute(s, vars).1),
        Value::Array(items) => items.iter().for_each(|v| json_undefined(v, vars, out)),
        Value::Object(map) => map.values().for_each(|v| json_undefined(v, vars, out)),
        _ => {}
    }
}

/// A contract's `timeout_ms`, or `default` milliseconds without one. Refuses
/// more than `u32::MAX` seconds, the most `--timeout` takes, which a deadline
/// can always hold.
pub(crate) fn contract_timeout(timeout_ms: Option<u64>, default: u64) -> Result<Duration, String> {
    let timeout = Duration::from_millis(timeout_ms.unwrap_or(default));
    if timeout.as_secs() > u64::from(u32::MAX) {
        return Err(format!(
            "`timeout_ms` is too large: {}",
            timeout.as_millis()
        ));
    }
    Ok(timeout)
}

/// Describes the request [`prepare`] builds for `contract`, refusing exactly
/// where it does, with every variable defined in `vars` shown as `$name`
/// instead of its value. `target` is the real scheme, host and port. File
/// parts report their size, never their bytes.
pub fn preview(
    contract: &JsonContent,
    vars: &Vars,
    project_root: &Path,
) -> Result<Preview, String> {
    let prepared = if contract.websocket.is_some() {
        crate::ws::prepare(contract, vars)?;
        None
    } else if let Some(grpc) = &contract.grpc {
        // The URL and timeout checks of `grpc::prepare`, without loading the proto.
        crate::grpc::endpoint(contract, vars)?;
        contract_timeout(grpc.timeout_ms, DEFAULT_GRPC_TIMEOUT_MS)?;
        None
    } else {
        Some(prepare(contract, vars, project_root)?)
    };
    let masked: Vars = vars.keys().map(|k| (k.clone(), format!("${k}"))).collect();

    let base = shown_url(contract, &masked);
    let mut url = base.clone();
    append_query(&mut url, contract, &masked);
    // Redacted names read `$name` in the query, not `%24name`.
    let url = format!("{base}{}", url[base.len()..].replace("%24", "$"));

    let multipart_type = prepared
        .iter()
        .flat_map(|p| p.headers.iter())
        .rev()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let headers = build_headers(contract, &masked, &multipart_type);

    let mut undefined = Vec::new();
    note(&mut undefined, substitute(&contract.url, vars).1);
    for q in &contract.query {
        note(&mut undefined, substitute(&q.name, vars).1);
        note(&mut undefined, substitute(&q.value, vars).1);
    }
    for h in &contract.headers {
        note(&mut undefined, substitute(&h.value, vars).1);
    }

    let body = if let Some(g) = &contract.grpc {
        for m in &g.messages {
            json_undefined(m, vars, &mut undefined);
        }
        PreviewBody::Grpc {
            path: format!("/{}/{}", g.service, g.rpc),
            messages: g
                .messages
                .iter()
                .map(|m| substitute_json(m, &masked))
                .collect(),
        }
    } else if let Some(ws) = &contract.websocket {
        let mut out = Vec::new();
        for m in &ws.messages {
            out.push((
                m.name.clone(),
                match &m.content {
                    WsContent::Json(v) => {
                        json_undefined(v, vars, &mut undefined);
                        substitute_json(v, &masked)
                    }
                    WsContent::Text(t) => {
                        note(&mut undefined, substitute(t, vars).1);
                        Value::String(substitute(t, &masked).0)
                    }
                },
            ));
        }
        PreviewBody::Websocket(out)
    } else if let Some(json) = &contract.request {
        json_undefined(json, vars, &mut undefined);
        let shown = substitute_json(json, &masked);
        let media = prepared.as_ref().map_or("", |p| content_type(&p.headers));
        match wire_body(media, &shown) {
            WireBody::Text(text) => PreviewBody::Text(text.to_string()),
            // Redacted names read `$name`, not `%24name`.
            WireBody::Form(fields) => PreviewBody::Text(form_text(&fields).replace("%24", "$")),
            WireBody::Json => PreviewBody::Json(shown),
        }
    } else if let Some(graphql) = &contract.graphql {
        if let Some(v) = &graphql.variables {
            json_undefined(v, vars, &mut undefined);
        }
        PreviewBody::Json(graphql.envelope(|v| substitute_json(v, &masked)))
    } else if let Some(parts) = &contract.multipart {
        let mut out = Vec::new();
        for part in parts {
            let (real, unknown) = substitute(&part.value, vars);
            note(&mut undefined, unknown);
            let shown = substitute(&part.value, &masked).0;
            out.push(match &part.filename {
                Some(filename) => {
                    let path = confine_to_dir(project_root, &project_root.join(real.trim()))?;
                    let size = std::fs::metadata(&path)
                        .map_err(|err| {
                            format!(
                                "File part `{}`: cannot read {}: {}",
                                part.name,
                                path.display(),
                                err
                            )
                        })?
                        .len();
                    PartPreview {
                        name: part.name.clone(),
                        value: None,
                        file: Some(shown),
                        filename: Some(filename.clone()),
                        content_type: part.content_type.clone(),
                        size: Some(size),
                    }
                }
                None => PartPreview {
                    name: part.name.clone(),
                    value: Some(shown),
                    file: None,
                    filename: None,
                    content_type: part.content_type.clone(),
                    size: None,
                },
            });
        }
        PreviewBody::Parts(out)
    } else {
        PreviewBody::None
    };

    let (method, real_url) = match &prepared {
        Some(p) => (p.method.clone(), p.url.clone()),
        None if contract.grpc.is_some() => ("POST".to_string(), ready_url(contract, vars)?),
        None => (method_str(&contract.method), ready_url(contract, vars)?),
    };
    Ok(Preview {
        method,
        target: origin(&real_url),
        url,
        headers,
        body,
        undefined,
    })
}

/// Whether `next` is served by the same server as `prev`: the same scheme,
/// host and port, or `https` on port 443 of a host asked on `http` port 80.
fn same_origin(prev: &Uri, next: &Uri) -> bool {
    let host = |uri: &Uri| uri.host().unwrap_or_default().to_ascii_lowercase();
    let server = |uri: &Uri| {
        let scheme = uri.scheme_str().unwrap_or_default().to_ascii_lowercase();
        let default = if scheme == "https" { 443 } else { 80 };
        (scheme, uri.port_u16().unwrap_or(default))
    };
    let (from, to) = (server(prev), server(next));
    let upgrade =
        (from.0.as_str(), from.1) == ("http", 80) && (to.0.as_str(), to.1) == ("https", 443);
    host(prev) == host(next) && (from == to || upgrade)
}

/// The URL a `Location` header names, resolved against `base`, the URL that
/// sent it. The error never quotes the header, which the server controls.
fn redirect_target(base: &Uri, location: &str) -> Result<Uri, String> {
    let location = location.split('#').next().unwrap_or_default();
    let absolute = location
        .parse::<Uri>()
        .is_ok_and(|uri| uri.scheme().is_some());
    let scheme = base.scheme_str().unwrap_or("http");
    let target = if absolute {
        location.to_string()
    } else if location.starts_with("//") {
        format!("{scheme}:{location}")
    } else {
        let (path, query) = match location.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (location, None),
        };
        let query = match query {
            None if path.is_empty() => base.query(),
            query => query,
        };
        let path = if path.is_empty() {
            base.path().to_string()
        } else if path.starts_with('/') {
            path.to_string()
        } else {
            let mut segments: Vec<&str> = base.path().split('/').collect();
            segments.pop();
            for segment in path.split('/') {
                match segment {
                    "." => {}
                    ".." => {
                        // The first segment is the empty text before the root.
                        if segments.len() > 1 {
                            segments.pop();
                        }
                    }
                    other => segments.push(other),
                }
            }
            // A path ending in `.` or `..` names a folder.
            if matches!(path.rsplit('/').next(), Some("." | "..")) {
                segments.push("");
            }
            segments.join("/")
        };
        let authority = base.authority().map_or("", |a| a.as_str());
        let query = query.map_or(String::new(), |q| format!("?{q}"));
        format!("{scheme}://{authority}{path}{query}")
    };
    parse_url(&target).map_err(|_| BAD_LOCATION.to_string())
}

const BAD_LOCATION: &str = "The redirect has a Location that is not valid";

/// Turns `head` into the request for the next hop of a redirect with `status`
/// to `location`. The contract's credentials never follow a redirect, and
/// none of its headers leave its origin.
fn redirect(head: &mut Request<()>, status: u16, location: &[u8]) -> Result<(), String> {
    let keeps_method = matches!(status, 307 | 308);
    if keeps_method && matches!(head.method().as_str(), "POST" | "PUT" | "PATCH" | "DELETE") {
        return Err(ureq::Error::RedirectFailed.to_string());
    }
    let location = std::str::from_utf8(location).map_err(|_| BAD_LOCATION.to_string())?;
    let next = redirect_target(head.uri(), location)?;
    if !same_origin(head.uri(), &next) {
        head.headers_mut().clear();
    }
    for name in [
        header::AUTHORIZATION,
        header::COOKIE,
        header::CONTENT_LENGTH,
    ] {
        head.headers_mut().remove(name);
    }
    if !keeps_method && !matches!(*head.method(), Method::GET | Method::HEAD) {
        *head.method_mut() = Method::GET;
    }
    *head.uri_mut() = next;
    Ok(())
}

/// Sends `prepared`, following up to 5 redirects and giving up after
/// `timeout`, which covers every hop. A redirect to another origin is sent
/// without any of the contract's headers. Any HTTP status is a [`Reply`], and
/// so is a 3xx without a `Location`. A connection failure or a timeout is an
/// error.
pub fn execute(prepared: &Prepared, timeout: Duration) -> Result<Reply, String> {
    // Redirects are followed here, since `ureq` cannot drop headers between
    // two hops.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();

    let mut head = request_head(prepared)?;
    let mut body = prepared.body.as_deref();
    let mut redirects = 0;
    let start = Instant::now();
    let mut response = loop {
        let left = Some(timeout.saturating_sub(start.elapsed()));
        let request = head.clone();
        let mut response = match body.take() {
            Some(bytes) => agent.run(
                agent
                    .configure_request(request.map(|()| bytes))
                    .timeout_global(left)
                    .build(),
            ),
            None => agent.run(
                agent
                    .configure_request(request)
                    .timeout_global(left)
                    .build(),
            ),
        }
        .map_err(|err| err.to_string())?;
        let status = response.status().as_u16();
        let location = match response.headers().get(header::LOCATION) {
            Some(location) if (300..400).contains(&status) && status != 304 => location,
            _ => break response,
        };
        if redirects == MAX_REDIRECTS {
            return Err(ureq::Error::TooManyRedirects.to_string());
        }
        redirects += 1;
        redirect(&mut head, status, location.as_bytes())?;
        // Read the body to its end, so the server is not cut off mid-write.
        // A failed read is ignored and the next hop finds the timeout used up.
        let _ = std::io::copy(&mut response.body_mut().as_reader(), &mut std::io::sink());
    };

    let status = response.status();
    let headers = response
        .headers()
        .iter()
        .map(|(n, v)| {
            (
                n.as_str().to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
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

    Ok(Reply {
        status: status.as_u16(),
        reason: status.canonical_reason().unwrap_or("").to_string(),
        headers,
        body,
        elapsed: start.elapsed(),
    })
}

/// [`prepare`] then [`execute`].
pub fn send(
    contract: &JsonContent,
    vars: &Vars,
    project_root: &Path,
    timeout: Duration,
) -> Result<Reply, String> {
    execute(&prepare(contract, vars, project_root)?, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};

    #[test]
    fn an_oversized_timeout_is_refused() {
        assert_eq!(contract_timeout(None, 5000), Ok(Duration::from_secs(5)));
        assert!(contract_timeout(Some(4294967295999), 5000).is_ok());
        for ms in [4294967296000, u64::MAX] {
            assert!(
                contract_timeout(Some(ms), 5000)
                    .unwrap_err()
                    .contains("timeout_ms")
            );
        }
    }

    #[test]
    fn empty_messages_reach_the_reply_limit() {
        let mut total = 0;
        assert!(count_message(&mut total, 0).is_ok());
        let mut calls = 1;
        while count_message(&mut total, 0).is_ok() {
            calls += 1;
            assert!(calls <= BODY_LIMIT / MESSAGE_COST + 1);
        }
    }

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    fn bind() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        (listener, url)
    }

    /// Reads one whole request from `stream`.
    fn read_request(stream: &mut std::net::TcpStream) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(end) = find(&buf, b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                if buf.len() >= end + 4 + len {
                    break;
                }
            }
        }
        buf
    }

    /// Serves one connection per reply on `listener` and hands back each raw
    /// request.
    fn serve_on(listener: TcpListener, replies: Vec<String>) -> Receiver<Vec<u8>> {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let buf = read_request(&mut stream);
                stream.write_all(reply.as_bytes()).unwrap();
                tx.send(buf).unwrap();
            }
        });
        rx
    }

    /// Serves one request on 127.0.0.1 with the raw response `reply` and hands
    /// back the raw request bytes.
    fn serve_once(reply: &'static str) -> (String, Receiver<Vec<u8>>) {
        let (listener, url) = bind();
        (url, serve_on(listener, vec![reply.to_string()]))
    }

    fn moved(status: &str, location: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
    }

    const DONE: &str = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";

    /// Sends `method` to `url` with a key, credentials and an `Accept` header.
    fn send_keyed(method: &str, url: &str, body: Option<&str>) -> Result<Reply, String> {
        let header = |n: &str, v: &str| (n.to_string(), v.to_string());
        let prepared = Prepared {
            method: method.into(),
            url: url.into(),
            headers: vec![
                header("X-Api-Key", "s3cret"),
                header("Authorization", "Bearer s3cret"),
                header("Cookie", "s=s3cret"),
                header("Accept", "text/x-mine"),
            ],
            body: body.map(|b| b.as_bytes().to_vec()),
        };
        execute(&prepared, Duration::from_secs(5))
    }

    #[test]
    fn a_reply_with_no_body_ignores_its_content_encoding() {
        for (method, status) in [
            ("HEAD", "200 OK"),
            ("GET", "204 No Content"),
            ("GET", "304 Not Modified"),
        ] {
            let (listener, url) = bind();
            let reply =
                format!("HTTP/1.1 {status}\r\nContent-Encoding: gzip\r\nConnection: close\r\n\r\n");
            let _rx = serve_on(listener, vec![reply]);
            let reply = send_keyed(method, &url, None).unwrap();
            assert!(status.starts_with(&reply.status.to_string()));
            assert!(reply.body.is_empty());
        }
    }

    fn text(raw: Vec<u8>) -> String {
        String::from_utf8(raw).unwrap()
    }

    #[test]
    fn a_redirect_to_another_origin_sends_no_contract_header() {
        let (a, a_url) = bind();
        let (b, b_url) = bind();
        let rx_a = serve_on(a, vec![moved("302 Found", &format!("{b_url}/x"))]);
        let rx_b = serve_on(b, vec![DONE.to_string()]);
        assert_eq!(
            send_keyed("GET", &format!("{a_url}/start"), None)
                .unwrap()
                .status,
            200
        );
        assert!(text(rx_a.recv().unwrap()).contains("s3cret"));
        let raw = text(rx_b.recv().unwrap());
        assert!(raw.starts_with("GET /x "), "{raw}");
        let lower = raw.to_ascii_lowercase();
        for banned in ["s3cret", "x-api-key", "x-mine"] {
            assert!(!lower.contains(banned), "{raw}");
        }
    }

    #[test]
    fn a_redirect_chain_back_to_the_first_origin_sends_no_contract_header() {
        let (a, a_url) = bind();
        let (b, b_url) = bind();
        let rx_a = serve_on(
            a,
            vec![moved("302 Found", &format!("{b_url}/b")), DONE.to_string()],
        );
        let _rx_b = serve_on(b, vec![moved("302 Found", &format!("{a_url}/back"))]);
        assert_eq!(
            send_keyed("GET", &format!("{a_url}/start"), None)
                .unwrap()
                .status,
            200
        );
        rx_a.recv().unwrap();
        let raw = text(rx_a.recv().unwrap());
        assert!(raw.starts_with("GET /back "), "{raw}");
        assert!(!raw.to_ascii_lowercase().contains("s3cret"), "{raw}");
    }

    #[test]
    fn a_redirect_within_the_origin_keeps_headers_but_no_credentials() {
        let (l, url) = bind();
        let rx = serve_on(l, vec![moved("302 Found", "/next"), DONE.to_string()]);
        assert_eq!(
            send_keyed("GET", &format!("{url}/start"), None)
                .unwrap()
                .status,
            200
        );
        rx.recv().unwrap();
        let raw = text(rx.recv().unwrap());
        assert!(raw.starts_with("GET /next "), "{raw}");
        let lower = raw.to_ascii_lowercase();
        assert!(lower.contains("x-api-key: s3cret"), "{raw}");
        assert!(lower.contains("x-mine"), "{raw}");
        assert!(
            !lower.contains("authorization") && !lower.contains("cookie"),
            "{raw}"
        );
    }

    #[test]
    fn a_redirected_post_becomes_a_get_without_a_body() {
        for status in ["301 Moved Permanently", "302 Found", "303 See Other"] {
            let (l, url) = bind();
            let rx = serve_on(l, vec![moved(status, "/next"), DONE.to_string()]);
            let reply = send_keyed("POST", &format!("{url}/start"), Some("payload")).unwrap();
            assert_eq!(reply.status, 200);
            assert!(text(rx.recv().unwrap()).contains("payload"));
            let raw = text(rx.recv().unwrap());
            assert!(raw.starts_with("GET "), "{status}: {raw}");
            assert!(!raw.contains("payload"), "{status}: {raw}");
        }
    }

    #[test]
    fn a_307_redirect_of_a_post_is_an_error() {
        for status in ["307 Temporary Redirect", "308 Permanent Redirect"] {
            let (l, url) = bind();
            let _rx = serve_on(l, vec![moved(status, "/next")]);
            let err = send_keyed("POST", &format!("{url}/start"), Some("payload")).unwrap_err();
            assert!(
                err.to_lowercase().contains("redirect failed"),
                "{status}: {err}"
            );
        }
        let (l, url) = bind();
        let rx = serve_on(
            l,
            vec![moved("307 Temporary Redirect", "/next"), DONE.to_string()],
        );
        assert_eq!(
            send_keyed("HEAD", &format!("{url}/start"), None)
                .unwrap()
                .status,
            200
        );
        rx.recv().unwrap();
        assert!(text(rx.recv().unwrap()).starts_with("HEAD /next "));
    }

    #[test]
    fn the_sixth_redirect_is_an_error() {
        let again = || moved("302 Found", "/again");
        let (l, url) = bind();
        let _rx = serve_on(l, (0..6).map(|_| again()).collect());
        let err = send_keyed("GET", &format!("{url}/start"), None).unwrap_err();
        assert!(err.to_lowercase().contains("too many redirects"), "{err}");

        let (l, url) = bind();
        let mut replies: Vec<String> = (0..5).map(|_| again()).collect();
        replies.push(DONE.to_string());
        let _rx = serve_on(l, replies);
        assert_eq!(
            send_keyed("GET", &format!("{url}/start"), None)
                .unwrap()
                .status,
            200
        );
    }

    #[test]
    fn the_timeout_covers_every_redirect() {
        let (listener, url) = bind();
        std::thread::spawn(move || {
            while let Ok((mut stream, _)) = listener.accept() {
                read_request(&mut stream);
                std::thread::sleep(Duration::from_millis(150));
                let _ = stream.write_all(moved("302 Found", "/again").as_bytes());
            }
        });
        let prepared = Prepared {
            method: "GET".into(),
            url,
            headers: vec![],
            body: None,
        };
        let start = Instant::now();
        let err = execute(&prepared, Duration::from_millis(400)).unwrap_err();
        assert!(err.to_lowercase().contains("timeout"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn a_redirect_status_without_a_location_is_a_reply() {
        for (status, line) in [(302, "302 Found"), (304, "304 Not Modified")] {
            let reply: &'static str = Box::leak(
                format!("HTTP/1.1 {line}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .into_boxed_str(),
            );
            let (url, _rx) = serve_once(reply);
            assert_eq!(send_keyed("GET", &url, None).unwrap().status, status);
        }
    }

    #[test]
    fn same_origin_redirects_compare_scheme_host_and_port() {
        let uri = |s: &str| s.parse::<Uri>().unwrap();
        for (a, b) in [("http://h/a", "http://H:80/b"), ("http://h/", "https://h/")] {
            assert!(same_origin(&uri(a), &uri(b)), "{a} {b}");
        }
        for (a, b) in [
            ("http://h/", "http://h:81/"),
            ("http://h:8080/", "https://h/"),
            ("https://h/", "http://h/"),
            ("http://h/", "http://x.h/"),
            ("http://h/", "ftp://h/"),
        ] {
            assert!(!same_origin(&uri(a), &uri(b)), "{a} {b}");
        }
    }

    #[test]
    fn redirect_targets_resolve_against_the_base() {
        let base: Uri = "http://h:8/a/b?q=1".parse().unwrap();
        for (location, want) in [
            ("http://o/x", "http://o/x"),
            ("//o/x", "http://o/x"),
            ("/x?y=1", "http://h:8/x?y=1"),
            ("c/d", "http://h:8/a/c/d"),
            ("../c", "http://h:8/c"),
            ("../../../c", "http://h:8/c"),
            (".", "http://h:8/a/"),
            ("?z=../2", "http://h:8/a/b?z=../2"),
            ("#top", "http://h:8/a/b?q=1"),
            ("c#top", "http://h:8/a/c"),
        ] {
            assert_eq!(
                redirect_target(&base, location).unwrap(),
                want,
                "{location}"
            );
        }
        for location in ["http://h:99999/", "/a b"] {
            assert!(redirect_target(&base, location).is_err(), "{location}");
        }
    }

    #[test]
    fn a_location_that_is_not_utf8_is_refused() {
        let mut head = request_head(&Prepared {
            method: "GET".into(),
            url: "http://h/".into(),
            headers: vec![],
            body: None,
        })
        .unwrap();
        assert!(redirect(&mut head, 302, b"/\xE9").is_err());
        assert!(redirect(&mut head, 302, b"/e").is_ok());
    }

    #[test]
    fn a_large_redirect_body_is_read_before_the_next_hop() {
        let (listener, url) = bind();
        let big = format!(
            "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 20000000\r\nConnection: close\r\n\r\n{}",
            "x".repeat(20_000_000)
        );
        let _rx = serve_on(listener, vec![big, DONE.to_string()]);
        let reply = send_keyed("GET", &url, None).unwrap();
        assert_eq!(reply.body, b"ok");
    }

    fn contract(json: &str) -> JsonContent {
        serde_json::from_str(json).unwrap()
    }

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

    fn vars(pairs: &[(&str, &str)]) -> Vars {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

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
        let request =
            r#"{"user name":"é","pw":"$pw","tag":["a","b"],"n":1,"none":null,"o":{"k":true}}"#;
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

    #[test]
    fn unsendable_urls_are_refused_by_prepare() {
        for url in [
            "http://h/a b",
            "http://h:99999/",
            "http://h:ab/",
            "http://:80/",
        ] {
            let c = contract(&format!(
                r#"{{"name":"n","method":"GET","url":"{url}","headers":[],"responses":[]}}"#
            ));
            let err = prepare(&c, &Vars::new(), Path::new(".")).unwrap_err();
            assert!(err.contains("not valid"), "{url}: {err}");
            assert!(err.ends_with(&format!(": {url}")), "{url}: {err}");
        }
        let c = contract(
            r#"{"name":"n","method":"GET","url":"http://{{h}}/x","headers":[],"responses":[]}"#,
        );
        let err = prepare(&c, &Vars::new(), Path::new(".")).unwrap_err();
        assert!(err.ends_with(": http://{{h}}/x"), "{err}");
        let c = contract(
            r#"{"name":"n","method":"GET","url":"http://$v/x","headers":[],"responses":[]}"#,
        );
        let err = prepare(&c, &vars(&[("v", "se cret")]), Path::new(".")).unwrap_err();
        assert!(err.contains("$v") && !err.contains("se cret"), "{err}");
        for url in ["http://h:/", "http://[::1]:80/", "http://u:p@h:8080/"] {
            let c = contract(&format!(
                r#"{{"name":"n","method":"GET","url":"{url}","headers":[],"responses":[]}}"#
            ));
            assert!(prepare(&c, &Vars::new(), Path::new(".")).is_ok(), "{url}");
        }
    }

    const OK_JSON: &str = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";

    #[test]
    fn sends_method_path_query_headers_and_json_body() {
        let (base, rx) = serve_once(OK_JSON);
        let c = contract(
            r#"{"name":"n","method":"POST","url":"$base/users/{id}",
                "query":[{"name":"q","value":"a b"}],
                "headers":[{"name":"Authorization","value":"Bearer $token"}],
                "request":{"user":"$user","n":1},"responses":[]}"#,
        );
        let v = vars(&[
            ("base", &base),
            ("id", "7"),
            ("token", "T"),
            ("user", "ann"),
        ]);
        let reply = send(&c, &v, Path::new("."), Duration::from_secs(5)).unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.body, b"{\"ok\":true}");

        let raw = String::from_utf8(rx.recv().unwrap()).unwrap();
        assert!(
            raw.starts_with("POST /users/7?q=a%20b HTTP/1.1\r\n"),
            "{raw}"
        );
        let lower = raw.to_ascii_lowercase();
        assert!(lower.contains("authorization: bearer t\r\n"), "{raw}");
        assert!(
            lower.contains("content-type: application/json\r\n"),
            "{raw}"
        );
        assert!(raw.ends_with("{\"user\":\"ann\",\"n\":1}"), "{raw}");
    }

    #[test]
    fn non_2xx_is_a_normal_reply() {
        let (base, _rx) = serve_once(
            "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\nnope",
        );
        let c = contract(&format!(
            r#"{{"name":"n","method":"GET","url":"{base}/x","headers":[],"responses":[]}}"#
        ));
        let reply = send(&c, &Vars::new(), Path::new("."), Duration::from_secs(5)).unwrap();
        assert_eq!(reply.status, 404);
        assert_eq!(reply.reason, "Not Found");
        assert_eq!(reply.body, b"nope");
    }

    #[test]
    fn multipart_sends_text_and_file_parts() {
        let root = std::env::temp_dir().join(format!("apic_http_mp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), "FILEDATA").unwrap();
        let (base, rx) = serve_once(OK_JSON);
        let c = contract(&format!(
            r#"{{"name":"n","method":"POST","url":"{base}/up","headers":[],
                "multipart":[{{"name":"title","value":"$t"}},
                             {{"name":"doc","value":"a.txt","filename":"a.txt","contentType":"text/plain"}}],
                "responses":[]}}"#
        ));
        send(&c, &vars(&[("t", "hello")]), &root, Duration::from_secs(5)).unwrap();
        let raw = String::from_utf8(rx.recv().unwrap()).unwrap();
        assert!(
            raw.to_ascii_lowercase()
                .contains("content-type: multipart/form-data; boundary="),
            "{raw}"
        );
        assert!(raw.contains("name=\"title\"\r\n\r\nhello\r\n"), "{raw}");
        assert!(
            raw.contains("filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\nFILEDATA\r\n"),
            "{raw}"
        );
    }

    #[test]
    fn refuses_unfilled_path_param_and_bad_scheme_and_escaping_file() {
        let c = contract(
            r#"{"name":"n","method":"GET","url":"http://h/u/{id}","headers":[],"responses":[]}"#,
        );
        let err = prepare(&c, &Vars::new(), Path::new(".")).unwrap_err();
        assert!(err.contains("--var id="), "{err}");

        let c =
            contract(r#"{"name":"n","method":"GET","url":"$base/u","headers":[],"responses":[]}"#);
        assert!(prepare(&c, &Vars::new(), Path::new(".")).is_err());

        let root = std::env::temp_dir().join(format!("apic_http_esc_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/","headers":[],
                "multipart":[{"name":"f","value":"../../etc/passwd","filename":"p"}],"responses":[]}"#,
        );
        assert!(prepare(&c, &Vars::new(), &root).is_err());
    }

    #[test]
    fn json_content_type_from_contract_is_kept() {
        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/","headers":[{"name":"content-type","value":"application/vnd+json"}],
                "request":{"a":1},"responses":[]}"#,
        );
        let p = prepare(&c, &Vars::new(), Path::new(".")).unwrap();
        let types: Vec<&str> = p
            .headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(types, vec!["application/vnd+json"]);
    }

    #[test]
    fn path_param_is_encoded_when_sent_and_shown_by_name() {
        let c = contract(
            r#"{"name":"n","method":"GET","url":"http://h/u/{user-id}","headers":[],"responses":[]}"#,
        );
        let v = vars(&[("user-id", "a/b")]);
        let sent = prepare(&c, &v, Path::new(".")).unwrap();
        assert_eq!(sent.url, "http://h/u/a%2Fb");
        let shown = preview(&c, &v, Path::new(".")).unwrap();
        assert_eq!(shown.url, "http://h/u/$user-id");
    }

    #[test]
    fn preview_redacts_every_defined_variable() {
        let c = contract(
            r#"{"name":"n","method":"POST","url":"$base/u/{id}",
                "query":[{"name":"k","value":"$key"}],
                "headers":[{"name":"Authorization","value":"Bearer $token"}],
                "request":{"secret":"$token","n":1},"responses":[]}"#,
        );
        let v = vars(&[
            ("base", "https://u:pw@api.example.com:8443/v1"),
            ("id", "42"),
            ("key", "s3cret"),
            ("token", "s3cret"),
        ]);
        let p = preview(&c, &v, Path::new(".")).unwrap();
        let shown = format!("{p:?}");
        assert!(!shown.contains("s3cret"), "{shown}");
        assert!(!shown.contains("u:pw@"), "{shown}");
        assert_eq!(p.method, "POST");
        assert_eq!(p.target, "https://api.example.com:8443");
        assert_eq!(p.url, "$base/u/$id?k=$key");
        assert_eq!(
            p.headers,
            vec![
                ("Authorization".to_string(), "Bearer $token".to_string()),
                ("Content-Type".to_string(), "application/json".to_string()),
            ]
        );
        match &p.body {
            PreviewBody::Json(body) => {
                assert_eq!(body, &serde_json::json!({"secret": "$token", "n": 1}))
            }
            other => panic!("{other:?}"),
        }
        assert!(p.undefined.is_empty());
    }

    #[test]
    fn preview_headers_match_prepare_names_and_order() {
        let names = |h: &[(String, String)]| h.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        let v = vars(&[("a", "1")]);

        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/",
                "headers":[{"name":"X-A","value":"$a"}],"request":{},"responses":[]}"#,
        );
        let real = prepare(&c, &v, Path::new(".")).unwrap();
        let p = preview(&c, &v, Path::new(".")).unwrap();
        assert_eq!(names(&p.headers), names(&real.headers));
        assert_eq!(p.headers[1].1, "application/json");

        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/",
                "headers":[{"name":"Content-Type","value":"text/plain"},{"name":"X-A","value":"$a"}],
                "multipart":[{"name":"t","value":"x"}],"responses":[]}"#,
        );
        let real = prepare(&c, &v, Path::new(".")).unwrap();
        let p = preview(&c, &v, Path::new(".")).unwrap();
        assert_eq!(names(&p.headers), names(&real.headers));
        assert!(
            p.headers
                .last()
                .unwrap()
                .1
                .starts_with("multipart/form-data; boundary="),
            "{:?}",
            p.headers
        );
    }

    #[test]
    fn preview_lists_parts_without_bytes() {
        let root = std::env::temp_dir().join(format!("apic_http_pv_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.txt"), "FILEDATA").unwrap();
        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/up","headers":[],
                "multipart":[{"name":"title","value":"$t"},
                             {"name":"doc","value":"a.txt","filename":"a.txt","contentType":"text/plain"}],
                "responses":[]}"#,
        );
        let p = preview(&c, &vars(&[("t", "hello-secret")]), &root).unwrap();
        let shown = format!("{p:?}");
        assert!(!shown.contains("FILEDATA"), "{shown}");
        assert!(!shown.contains("hello-secret"), "{shown}");
        let PreviewBody::Parts(parts) = &p.body else {
            panic!("{shown}")
        };
        assert_eq!(parts[0].value.as_deref(), Some("$t"));
        assert_eq!(parts[1].file.as_deref(), Some("a.txt"));
        assert_eq!(parts[1].filename.as_deref(), Some("a.txt"));
        assert_eq!(parts[1].content_type.as_deref(), Some("text/plain"));
        assert_eq!(parts[1].size, Some(8));
    }

    #[test]
    fn preview_refuses_like_prepare() {
        let root = std::env::temp_dir().join(format!("apic_http_pvr_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for json in [
            r#"{"name":"n","method":"GET","url":"http://h/u/{id}","headers":[],"responses":[]}"#,
            r#"{"name":"n","method":"GET","url":"$base/u","headers":[],"responses":[]}"#,
            r#"{"name":"n","method":"POST","url":"http://h/","headers":[],
                "multipart":[{"name":"f","value":"missing.bin","filename":"m"}],"responses":[]}"#,
        ] {
            let c = contract(json);
            assert_eq!(
                preview(&c, &Vars::new(), &root).unwrap_err(),
                prepare(&c, &Vars::new(), &root).unwrap_err()
            );
        }
    }

    #[test]
    fn preview_lists_undefined_names_once_in_order() {
        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/$a",
                "query":[{"name":"$b","value":"$c"}],
                "headers":[{"name":"X","value":"$d $a"}],
                "request":{"k":["$e"]},"responses":[]}"#,
        );
        let p = preview(&c, &Vars::new(), Path::new(".")).unwrap();
        assert_eq!(p.undefined, vec!["a", "b", "c", "d", "e"]);

        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/","headers":[],
                "multipart":[{"name":"p","value":"$f"}],"responses":[]}"#,
        );
        let p = preview(&c, &Vars::new(), Path::new(".")).unwrap();
        assert_eq!(p.undefined, vec!["f"]);
    }

    #[test]
    fn sends_the_graphql_envelope_with_variables_filled() {
        let (base, rx) = serve_once(OK_JSON);
        let c = contract(
            r#"{"name":"n","method":"POST","url":"$base/graphql","headers":[],
                "graphql":{"query":"query($id: ID!) { user(id: $id) { name } }","variables":{"id":"$userId"}},
                "responses":[]}"#,
        );
        let v = vars(&[
            ("base", &base),
            ("id", "SHOULD_NOT_APPEAR"),
            ("userId", "7"),
        ]);
        send(&c, &v, Path::new("."), Duration::from_secs(5)).unwrap();

        let raw = String::from_utf8(rx.recv().unwrap()).unwrap();
        assert!(!raw.contains("SHOULD_NOT_APPEAR"), "{raw}");
        let lower = raw.to_ascii_lowercase();
        assert!(
            lower.contains("content-type: application/json\r\n"),
            "{raw}"
        );
        let (_, body) = raw.split_once("\r\n\r\n").unwrap();
        let sent: Value = serde_json::from_str(body).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({
                "query": "query($id: ID!) { user(id: $id) { name } }",
                "variables": {"id": "7"}
            })
        );
    }

    #[test]
    fn preview_shows_graphql_variables_redacted() {
        let c = contract(
            r#"{"name":"n","method":"POST","url":"http://h/graphql","headers":[],
                "graphql":{"query":"query($id: ID!) { user(id: $id) { name } }","variables":{"id":"$userId"}},
                "responses":[]}"#,
        );
        let p = preview(&c, &vars(&[("userId", "7")]), Path::new(".")).unwrap();
        assert!(p.undefined.is_empty());
        let PreviewBody::Json(body) = p.body else {
            panic!("expected a JSON body");
        };
        assert_eq!(body["variables"]["id"], "$userId");
        assert_eq!(body["query"], "query($id: ID!) { user(id: $id) { name } }");

        let p = preview(&c, &Vars::new(), Path::new(".")).unwrap();
        assert_eq!(p.undefined, vec!["userId"]);
    }
}
