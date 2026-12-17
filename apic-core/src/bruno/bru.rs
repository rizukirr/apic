//! The `.bru` format: block-structured text, see the module docs in
//! `bruno/mod.rs`.

use super::{Auth, Body, BrunoEnv, BrunoRequest, FormPart, Kind, Level, Pair, WsIn};

/// A parsed block body.
#[derive(Debug, Clone, PartialEq)]
enum Content {
    Dict(Vec<Pair>),
    Text(String),
    List(Vec<(String, bool)>),
}

/// Removes up to `n` leading spaces.
fn unindent(line: &str, n: usize) -> &str {
    let spaces = line.bytes().take(n).take_while(|b| *b == b' ').count();
    &line[spaces..]
}

/// Whether a block holds raw text rather than `key: value` entries.
fn is_text_block(name: &str) -> bool {
    match name {
        "body" | "tests" | "docs" => true,
        "body:form-urlencoded" | "body:multipart-form" | "body:file" | "body:ws" | "body:grpc" => {
            false
        }
        _ => name.starts_with("body:") || name.starts_with("script:"),
    }
}

/// The blocks of a `.bru` file, in order.
fn blocks(text: &str) -> Result<Vec<(String, Content)>, String> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let head = line.trim_end();
        if head.starts_with(char::is_whitespace) {
            continue;
        }
        let (name, close) = match (head.strip_suffix('{'), head.strip_suffix('[')) {
            (Some(n), _) => (n.trim(), "}"),
            (_, Some(n)) => (n.trim(), "]"),
            _ => continue,
        };
        if name.is_empty() {
            continue;
        }
        let mut body = Vec::new();
        loop {
            match lines.next() {
                Some(l) if l.trim_end() == close => break,
                Some(l) => body.push(l),
                None => return Err(format!("unterminated block `{name}`")),
            }
        }
        let content = if close == "]" {
            Content::List(list(&body))
        } else if is_text_block(name) {
            Content::Text(
                body.iter()
                    .map(|l| unindent(l, 2))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        } else {
            Content::Dict(dict_entries(name, &body)?)
        };
        out.push((name.to_string(), content));
    }
    Ok(out)
}

/// The items of a list block.
fn list(body: &[&str]) -> Vec<(String, bool)> {
    body.iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && !l.starts_with('@'))
        .map(|l| {
            let l = l.strip_suffix(',').unwrap_or(l);
            match l.strip_prefix('~') {
                Some(rest) => (rest.trim().to_string(), false),
                None => (l.to_string(), true),
            }
        })
        .collect()
}

/// Splits `key: value` off a trimmed line, handling a quoted key.
fn split_key(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix('"') {
        let mut key = String::new();
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' if rest[i + 1..].starts_with('"') => {
                    key.push('"');
                    chars.next();
                }
                '"' => {
                    let after = rest[i + 1..].trim_start().strip_prefix(':')?;
                    return Some((key, after));
                }
                _ => key.push(c),
            }
        }
        return None;
    }
    let (k, v) = line.split_once(':')?;
    Some((k.trim().to_string(), v))
}

/// The entries of a dictionary block.
fn dict_entries(block: &str, body: &[&str]) -> Result<Vec<Pair>, String> {
    let mut pairs = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let line = body[i].trim();
        i += 1;
        if line.is_empty() {
            continue;
        }
        if line.starts_with('@') {
            let colon = line.find(':');
            if colon.is_none() || line.find('(') < colon {
                continue;
            }
        }
        if line.ends_with('[') {
            while i < body.len() && body[i].trim() != "]" {
                i += 1;
            }
            i += 1;
            continue;
        }
        let (enabled, line) = match line.strip_prefix('~') {
            Some(rest) => (false, rest.trim_start()),
            None => (true, line),
        };
        let Some((name, rest)) = split_key(line) else {
            continue;
        };
        let mut value = rest.trim().to_string();
        if value == "'''" {
            let mut parts = Vec::new();
            loop {
                let Some(l) = body.get(i) else {
                    return Err(format!("unterminated multiline value in block `{block}`"));
                };
                i += 1;
                if let Some(tail) = l.trim().strip_prefix("'''") {
                    value = parts.join("\n");
                    let tail = tail.trim();
                    if !tail.is_empty() {
                        value = format!("{value} {tail}");
                    }
                    break;
                }
                parts.push(unindent(l, 4));
            }
        }
        pairs.push(Pair {
            name,
            value,
            enabled,
        });
    }
    Ok(pairs)
}

fn dict<'a>(blocks: &'a [(String, Content)], name: &str) -> &'a [Pair] {
    match blocks.iter().find(|(n, _)| n == name) {
        Some((_, Content::Dict(p))) => p,
        _ => &[],
    }
}

fn text<'a>(blocks: &'a [(String, Content)], name: &str) -> Option<&'a str> {
    match blocks.iter().find(|(n, _)| n == name) {
        Some((_, Content::Text(t))) => Some(t),
        _ => None,
    }
}

fn value<'a>(pairs: &'a [Pair], key: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|p| p.name == key)
        .map(|p| p.value.as_str())
}

const METHODS: [&str; 9] = [
    "get", "post", "put", "delete", "patch", "options", "head", "connect", "trace",
];

/// Parses a request `.bru` file.
pub(crate) fn parse_request(text_in: &str) -> Result<BrunoRequest, String> {
    let blocks = blocks(text_in)?;
    let meta = dict(&blocks, "meta");
    let has = |name: &str| blocks.iter().any(|(n, _)| n == name);
    let kind = match value(meta, "type").unwrap_or("http") {
        _ if has("grpc") => Kind::Grpc,
        _ if has("ws") => Kind::Websocket,
        "graphql" => Kind::Graphql,
        "http" => Kind::Http,
        other => Kind::Skip(other.to_string()),
    };
    let (method, line) = METHODS
        .iter()
        .find(|m| has(m))
        .map(|m| (m.to_uppercase(), dict(&blocks, m)))
        .or_else(|| has("ws").then(|| ("GET".to_string(), dict(&blocks, "ws"))))
        .or_else(|| {
            has("grpc").then(|| {
                let g = dict(&blocks, "grpc");
                (value(g, "method").unwrap_or_default().to_string(), g)
            })
        })
        .unwrap_or_else(|| {
            let http = dict(&blocks, "http");
            (value(http, "method").unwrap_or("GET").to_uppercase(), http)
        });
    let t = |name: &str| text(&blocks, name).unwrap_or_default().to_string();
    let ws_messages = || {
        blocks
            .iter()
            .filter_map(|(n, c)| match (n.as_str(), c) {
                ("body:ws", Content::Dict(p)) => Some(WsIn {
                    name: value(p, "name").unwrap_or_default().to_string(),
                    kind: value(p, "type").unwrap_or("text").to_string(),
                    content: value(p, "content").unwrap_or_default().to_string(),
                }),
                _ => None,
            })
            .collect()
    };
    let body = match value(line, "body").unwrap_or("none") {
        _ if kind == Kind::Grpc => Body::Grpc {
            proto: value(line, "protoPath").unwrap_or_default().to_string(),
            messages: blocks
                .iter()
                .filter_map(|(n, c)| match (n.as_str(), c) {
                    ("body:grpc", Content::Dict(p)) => {
                        Some(value(p, "content").unwrap_or_default().to_string())
                    }
                    _ => None,
                })
                .collect(),
        },
        _ if kind == Kind::Websocket => Body::Websocket(ws_messages()),
        "json" => Body::Json(
            text(&blocks, "body:json")
                .or(text(&blocks, "body"))
                .unwrap_or_default()
                .to_string(),
        ),
        "text" => Body::Text(t("body:text"), "text/plain"),
        "xml" => Body::Text(t("body:xml"), "application/xml"),
        "sparql" => Body::Text(t("body:sparql"), "application/sparql-query"),
        "graphql" => Body::Graphql {
            query: t("body:graphql"),
            variables: t("body:graphql:vars"),
        },
        "multipartForm" => Body::Multipart(
            dict(&blocks, "body:multipart-form")
                .iter()
                .map(form_part)
                .collect(),
        ),
        "formUrlEncoded" => Body::Unsupported("form-urlencoded".into()),
        "file" => Body::Unsupported("file".into()),
        _ => Body::None,
    };
    let auth = auth(value(line, "auth").unwrap_or("none"), &blocks);
    let mut query = dict(&blocks, "params:query").to_vec();
    query.extend(dict(&blocks, "query").iter().cloned());
    let mut dropped = Vec::new();
    if blocks.iter().any(|(n, _)| n.starts_with("script:")) {
        dropped.push("scripts".to_string());
    }
    if has("tests") {
        dropped.push("tests".to_string());
    }
    if has("assert") {
        dropped.push("assertions".to_string());
    }
    if has("vars:pre-request") || has("vars:post-response") {
        dropped.push("variables".to_string());
    }
    Ok(BrunoRequest {
        name: value(meta, "name").map(str::to_string),
        kind,
        method,
        url: value(line, "url").unwrap_or_default().to_string(),
        query,
        headers: dict(&blocks, "headers").to_vec(),
        body,
        auth,
        docs: text(&blocks, "docs")
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_string),
        dropped,
        encodes_query: value(dict(&blocks, "settings"), "encodeUrl") == Some("true"),
    })
}

/// Auth from a mode name and the `auth:<mode>` block.
fn auth(mode: &str, blocks: &[(String, Content)]) -> Auth {
    match mode {
        "none" => Auth::None,
        "inherit" => Auth::Inherit,
        "bearer" => Auth::Bearer(
            value(dict(blocks, "auth:bearer"), "token")
                .unwrap_or_default()
                .to_string(),
        ),
        other => Auth::Other(other.to_string()),
    }
}

/// A multipart entry: `@file(a|b)` marks a file entry, and a trailing
/// `@contentType(x)` sets its media type, on file and text entries alike.
fn form_part(pair: &Pair) -> FormPart {
    let (rest, content_type) = match pair.value.rsplit_once("@contentType(") {
        Some((head, tail)) if tail.trim_end().ends_with(')') => (
            head.trim_end().to_string(),
            Some(tail.trim_end().trim_end_matches(')').to_string()),
        ),
        _ => (pair.value.clone(), None),
    };
    let file = rest
        .strip_prefix("@file(")
        .and_then(|r| r.strip_suffix(')'));
    FormPart {
        name: pair.name.clone(),
        value: file.map_or(rest.clone(), |paths| {
            paths.split('|').next().unwrap_or_default().to_string()
        }),
        is_file: file.is_some(),
        content_type,
        enabled: pair.enabled,
    }
}

/// Parses a `collection.bru` or `folder.bru`: its headers and its
/// `auth { mode }` with the matching `auth:<mode>` block.
pub(crate) fn parse_level(text_in: &str) -> Result<Level, String> {
    let blocks = blocks(text_in)?;
    Ok(Level {
        headers: dict(&blocks, "headers").to_vec(),
        auth: auth(
            value(dict(&blocks, "auth"), "mode").unwrap_or("none"),
            &blocks,
        ),
    })
}

/// Parses an environment `.bru`: `vars { }` and `vars:secret [ ]`.
pub(crate) fn parse_env(text_in: &str) -> Result<BrunoEnv, String> {
    let blocks = blocks(text_in)?;
    let secrets = blocks
        .iter()
        .find(|(n, _)| n == "vars:secret")
        .map(|(_, c)| match c {
            Content::List(items) => items
                .iter()
                .filter(|(_, on)| *on)
                .map(|(n, _)| n.clone())
                .collect(),
            _ => Vec::new(),
        })
        .unwrap_or_default();
    Ok(BrunoEnv {
        vars: dict(&blocks, "vars").to_vec(),
        secrets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, value: &str, enabled: bool) -> Pair {
        Pair {
            name: name.into(),
            value: value.into(),
            enabled,
        }
    }

    #[test]
    fn dictionary_quoted_key_and_disabled() {
        let b = blocks("headers {\n  a: 1\n  ~b: 2\n  \"x: y\": http://h:80\n}\n").unwrap();
        assert_eq!(
            dict(&b, "headers"),
            [
                p("a", "1", true),
                p("b", "2", false),
                p("x: y", "http://h:80", true)
            ]
        );
    }

    #[test]
    fn multiline_value() {
        let b = blocks("vars {\n  k: '''\n      one\n    two\n  '''\n}\n").unwrap();
        assert_eq!(dict(&b, "vars"), [p("k", "  one\ntwo", true)]);
    }

    #[test]
    fn text_block_keeps_inner_indent() {
        let b = blocks("body:json {\n  {\n    \"a\": 1\n  }\n}\n").unwrap();
        assert_eq!(text(&b, "body:json"), Some("{\n  \"a\": 1\n}"));
    }

    #[test]
    fn meta_tags_do_not_leak() {
        let b = blocks("meta {\n  name: n\n  tags [\n    a\n    b\n  ]\n  seq: 1\n}\n").unwrap();
        assert_eq!(
            dict(&b, "meta"),
            [p("name", "n", true), p("seq", "1", true)]
        );
    }

    #[test]
    fn get_request() {
        let r = parse_request(
            "meta {\n  name: List\n  type: http\n}\n\nget {\n  url: http://h/x\n  body: none\n  auth: none\n}\n\n\
             params:query {\n  a: 1\n}\n\nheaders {\n  ~h: v\n}\n\ndocs {\n  Hello\n}\n",
        )
        .unwrap();
        assert_eq!(r.name.as_deref(), Some("List"));
        assert_eq!(
            (r.kind, r.method.as_str(), r.url.as_str()),
            (Kind::Http, "GET", "http://h/x")
        );
        assert_eq!(r.query, [p("a", "1", true)]);
        assert_eq!(r.headers, [p("h", "v", false)]);
        assert_eq!(r.docs.as_deref(), Some("Hello"));
        assert_eq!(r.body, Body::None);
    }

    #[test]
    fn graphql_request() {
        let r = parse_request(
            "meta {\n  type: graphql\n}\npost {\n  url: http://h/g\n  body: graphql\n}\n\
             body:graphql {\n  { me }\n}\nbody:graphql:vars {\n  {\"a\": 1}\n}\n",
        )
        .unwrap();
        assert_eq!(r.kind, Kind::Graphql);
        assert_eq!(r.method, "POST");
        assert_eq!(
            r.body,
            Body::Graphql {
                query: "{ me }".into(),
                variables: "{\"a\": 1}".into()
            }
        );
    }

    #[test]
    fn multipart_request() {
        let r = parse_request(
            "post {\n  url: u\n  body: multipartForm\n}\nbody:multipart-form {\n  t: hi\n  f: @file(a.png|b.png) @contentType(image/png)\n  ~d: x\n}\n",
        )
        .unwrap();
        let Body::Multipart(parts) = r.body else {
            panic!()
        };
        assert_eq!(parts.len(), 3);
        assert_eq!((parts[0].value.as_str(), parts[0].is_file), ("hi", false));
        assert_eq!((parts[1].value.as_str(), parts[1].is_file), ("a.png", true));
        assert_eq!(parts[1].content_type.as_deref(), Some("image/png"));
        assert!(!parts[2].enabled);
    }

    #[test]
    fn grpc_request_with_messages_in_order() {
        let r = parse_request(
            "meta {\n  name: g\n  type: grpc\n}\ngrpc {\n  url: h:1\n  method: /a.B/C\n  body: grpc\n  auth: none\n  protoPath: p/a.proto\n}\nheaders {\n  X-A: a\n}\nbody:grpc {\n  name: one\n  content: '''\n    {\"a\": 1}\n  '''\n}\nbody:grpc {\n  name: two\n  content: '''\n    {\"b\": 2}\n  '''\n}\n",
        )
        .unwrap();
        assert_eq!(r.kind, Kind::Grpc);
        assert_eq!((r.method.as_str(), r.url.as_str()), ("/a.B/C", "h:1"));
        assert_eq!(r.headers.len(), 1);
        assert_eq!(
            r.body,
            Body::Grpc {
                proto: "p/a.proto".into(),
                messages: vec!["{\"a\": 1}".into(), "{\"b\": 2}".into()]
            }
        );
    }

    #[test]
    fn dropped_features() {
        let r = parse_request(
            "get {\n  url: u\n}\nscript:pre-request {\n  x\n}\ntests {\n  y\n}\nassert {\n  res.status: eq 200\n}\n",
        )
        .unwrap();
        assert_eq!(r.dropped, ["scripts", "tests", "assertions"]);
    }

    #[test]
    fn bearer_auth() {
        let r =
            parse_request("get {\n  url: u\n  auth: bearer\n}\nauth:bearer {\n  token: {{t}}\n}\n")
                .unwrap();
        assert_eq!(r.auth, Auth::Bearer("{{t}}".into()));
    }

    #[test]
    fn level_headers_and_auth() {
        let l = parse_level(
            "headers {\n  a: 1\n}\nauth {\n  mode: bearer\n}\nauth:bearer {\n  token: z\n}\n",
        )
        .unwrap();
        assert_eq!(l.headers, [p("a", "1", true)]);
        assert_eq!(l.auth, Auth::Bearer("z".into()));
    }

    #[test]
    fn env_vars_and_secrets() {
        let e = parse_env("vars {\n  a: 1\n  ~b: 2\n}\nvars:secret [\n  a,\n  ~b\n]\n").unwrap();
        assert_eq!(e.vars, [p("a", "1", true), p("b", "2", false)]);
        assert_eq!(e.secrets, ["a"]);
    }

    #[test]
    fn unterminated_block_errors() {
        let e = parse_request("get {\n  url: u\n").unwrap_err();
        assert!(e.contains("get"), "{e}");
    }

    #[test]
    fn text_xml_sparql_bodies_keep_block_text() {
        for (kind, block, media) in [
            ("text", "body:text", "text/plain"),
            ("xml", "body:xml", "application/xml"),
            ("sparql", "body:sparql", "application/sparql-query"),
        ] {
            let r = parse_request(&format!(
                "post {{\n  url: u\n  body: {kind}\n}}\n{block} {{\n  <a/>\n}}\n"
            ))
            .unwrap();
            assert_eq!(r.body, Body::Text("<a/>".into(), media), "{kind}");
        }
    }

    #[test]
    fn file_and_form_urlencoded_bodies_are_unsupported() {
        let f = parse_request("post {\n  url: u\n  body: file\n}\n").unwrap();
        assert_eq!(f.body, Body::Unsupported("file".into()));
        let u = parse_request("post {\n  url: u\n  body: formUrlEncoded\n}\n").unwrap();
        assert_eq!(u.body, Body::Unsupported("form-urlencoded".into()));
    }

    #[test]
    fn websocket_request_with_messages_in_order() {
        let r = parse_request(
            "meta {\n  name: C\n  type: ws\n}\nws {\n  url: ws://h/x\n  auth: none\n}\nheaders {\n  X-A: a\n}\nbody:ws {\n  name: one\n  type: json\n  content: '''\n    {\"a\": 1}\n  '''\n}\nbody:ws {\n  name: two\n  type: text\n  content: '''\n    hi\n  '''\n}\n",
        )
        .unwrap();
        assert_eq!(r.kind, Kind::Websocket);
        assert_eq!((r.method.as_str(), r.url.as_str()), ("GET", "ws://h/x"));
        assert_eq!(r.headers.len(), 1);
        let ws = |n: &str, k: &str, c: &str| WsIn {
            name: n.into(),
            kind: k.into(),
            content: c.into(),
        };
        assert_eq!(
            r.body,
            Body::Websocket(vec![
                ws("one", "json", "{\"a\": 1}"),
                ws("two", "text", "hi")
            ])
        );
    }
}
