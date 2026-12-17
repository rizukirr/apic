//! The YAML (OpenCollection) format, see the module docs in `bruno/mod.rs`.

use serde_json::Value;

use super::{Auth, Body, BrunoEnv, BrunoRequest, FormPart, Kind, Level, Pair, WsIn};

fn load(text: &str, what: &str) -> Result<Value, String> {
    let yaml = serde_norway::from_str::<serde_norway::Value>(text)
        .map_err(|e| format!("invalid {what} YAML: {e}"))?;
    Ok(crate::openapi::yaml_to_json(yaml))
}

fn str_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn field(v: &Value, key: &str) -> String {
    v.get(key).map(str_of).unwrap_or_default()
}

fn enabled(v: &Value) -> bool {
    v.get("disabled").and_then(Value::as_bool) != Some(true)
}

fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn pairs(v: &Value, key: &str) -> Vec<Pair> {
    items(v, key)
        .iter()
        .map(|e| Pair {
            name: field(e, "name"),
            value: field(e, "value"),
            enabled: enabled(e),
        })
        .collect()
}

fn auth(v: Option<&Value>) -> Auth {
    match v {
        Some(Value::String(s)) if s == "inherit" => Auth::Inherit,
        Some(a @ Value::Object(_)) => match field(a, "type").as_str() {
            "" | "none" => Auth::None,
            "inherit" => Auth::Inherit,
            "bearer" => Auth::Bearer(field(a, "token")),
            other => Auth::Other(other.to_string()),
        },
        _ => Auth::None,
    }
}

/// The messages of a `websocket:` block: one `{type, data}` or a list of
/// `{title, message: {type, data}}`.
fn ws_messages(block: &Value) -> Body {
    let one = |title: String, m: &Value| WsIn {
        name: title,
        kind: field(m, "type"),
        content: field(m, "data"),
    };
    Body::Websocket(match block.get("message") {
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| one(field(v, "title"), v.get("message").unwrap_or(&Value::Null)))
            .collect(),
        Some(m @ Value::Object(_)) if !field(m, "data").trim().is_empty() => {
            vec![one(String::new(), m)]
        }
        _ => Vec::new(),
    })
}

/// A `grpc:` block's proto path and messages: one `message` text or a list
/// of `{title, message}`.
fn grpc_messages(block: &Value) -> Body {
    let messages = match block.get("message") {
        Some(Value::Array(list)) => list.iter().map(|v| field(v, "message")).collect(),
        Some(m) if !str_of(m).trim().is_empty() => vec![str_of(m)],
        _ => Vec::new(),
    };
    Body::Grpc {
        proto: field(block, "protoFilePath"),
        messages,
    }
}

fn body(block: &Value, graphql: bool) -> Body {
    let Some(b) = block.get("body").filter(|b| b.is_object()) else {
        return Body::None;
    };
    if graphql {
        let variables = match b.get("variables") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => serde_json::to_string_pretty(v).unwrap_or_default(),
        };
        return Body::Graphql {
            query: field(b, "query"),
            variables,
        };
    }
    let data = field(b, "data");
    match field(b, "type").as_str() {
        "json" => Body::Json(data),
        "text" => Body::Text(data, "text/plain"),
        "xml" => Body::Text(data, "application/xml"),
        "sparql" => Body::Text(data, "application/sparql-query"),
        "multipart-form" => Body::Multipart(
            items(b, "data")
                .iter()
                .map(|p| {
                    let is_file = field(p, "type") == "file";
                    let value = match p.get("value") {
                        Some(Value::Array(a)) => a.first().map(str_of),
                        Some(v) => Some(str_of(v)),
                        None => None,
                    };
                    FormPart {
                        name: field(p, "name"),
                        value: value.unwrap_or_default(),
                        is_file,
                        content_type: p.get("contentType").map(str_of).filter(|c| !c.is_empty()),
                        enabled: enabled(p),
                    }
                })
                .collect(),
        ),
        "" => Body::None,
        other => Body::Unsupported(other.to_string()),
    }
}

fn non_empty(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Null) | None => false,
        Some(_) => true,
    }
}

fn dropped(root: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let Some(rt) = root.get("runtime") else {
        return out;
    };
    let mut add = |s: &str| {
        if !out.iter().any(|d| d == s) {
            out.push(s.to_string());
        }
    };
    for s in items(rt, "scripts") {
        add(if field(s, "type") == "tests" {
            "tests"
        } else {
            "scripts"
        });
    }
    if non_empty(rt.get("assertions")) {
        add("assertions");
    }
    if non_empty(rt.get("variables")) || non_empty(rt.get("actions")) {
        add("variables");
    }
    out
}

pub(crate) fn parse_request(text: &str) -> Result<BrunoRequest, String> {
    let root = load(text, "request")?;
    let info = root.get("info").ok_or("request file has no `info`")?;
    let ty = field(info, "type");
    let (kind, default_method) = match ty.as_str() {
        "http" => (Kind::Http, "GET"),
        "graphql" => (Kind::Graphql, "POST"),
        "websocket" => (Kind::Websocket, "GET"),
        "grpc" => (Kind::Grpc, ""),
        other => (Kind::Skip(other.to_string()), "GET"),
    };
    let block = root.get(ty.as_str()).unwrap_or(&Value::Null);
    let method = match field(block, "method") {
        m if kind == Kind::Grpc => m,
        m if m.is_empty() => default_method.to_string(),
        m => m.to_uppercase(),
    };
    let query = items(block, "params")
        .iter()
        .filter(|p| field(p, "type") != "path")
        .map(|p| Pair {
            name: field(p, "name"),
            value: field(p, "value"),
            enabled: enabled(p),
        })
        .collect();
    let docs = match root.get("docs") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(d @ Value::Object(_)) => Some(field(d, "content")),
        _ => None,
    }
    .filter(|d| !d.is_empty());
    Ok(BrunoRequest {
        name: info.get("name").map(str_of),
        body: if kind == Kind::Grpc {
            grpc_messages(block)
        } else if kind == Kind::Websocket {
            ws_messages(block)
        } else {
            body(block, kind == Kind::Graphql)
        },
        kind,
        method,
        url: field(block, "url"),
        query,
        headers: pairs(block, "headers"),
        auth: auth(block.get("auth")),
        docs,
        dropped: dropped(&root),
        // With a `settings` mapping Bruno encodes the query unless `encodeUrl` is
        // false. Without one it sends the query as written.
        encodes_query: root.get("settings").is_some_and(|s| {
            s.is_object() && s.get("encodeUrl").and_then(Value::as_bool) != Some(false)
        }),
    })
}

pub(crate) fn parse_level(text: &str) -> Result<Level, String> {
    let root = load(text, "folder")?;
    let req = root.get("request").unwrap_or(&Value::Null);
    Ok(Level {
        headers: pairs(req, "headers"),
        auth: auth(req.get("auth")),
    })
}

pub(crate) fn parse_env(text: &str) -> Result<BrunoEnv, String> {
    let root = load(text, "environment")?;
    let mut env = BrunoEnv::default();
    for v in items(&root, "variables") {
        let name = field(v, "name");
        if v.get("secret").and_then(Value::as_bool) == Some(true) {
            env.secrets.push(name);
            continue;
        }
        let value = match v.get("value") {
            Some(o @ Value::Object(_)) => field(o, "data"),
            Some(other) => str_of(other),
            None => String::new(),
        };
        env.vars.push(Pair {
            name,
            value,
            enabled: enabled(v),
        });
    }
    Ok(env)
}

pub(crate) fn ignore_list(text: &str) -> Result<Vec<String>, String> {
    let root = load(text, "collection")?;
    Ok(root
        .pointer("/extensions/bruno/ignore")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(str_of).collect())
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_with_params_headers_docs() {
        let r = parse_request(
            "info:\n  name: List\n  type: http\n  seq: 1\nhttp:\n  method: GET\n  url: https://x.test/users/:id\n  params:\n    - name: page\n      value: \"2\"\n      type: query\n    - name: id\n      value: \"7\"\n      type: path\n  headers:\n    - name: X-A\n      value: a\n    - name: X-B\n      value: b\n      disabled: true\n  auth: inherit\ndocs: hello\n",
        )
        .unwrap();
        assert_eq!(r.name.as_deref(), Some("List"));
        assert_eq!(r.kind, Kind::Http);
        assert_eq!(r.method, "GET");
        assert_eq!(r.query.len(), 1);
        assert_eq!(r.query[0].name, "page");
        assert!(r.headers[0].enabled && !r.headers[1].enabled);
        assert_eq!(r.auth, Auth::Inherit);
        assert_eq!(r.body, Body::None);
        assert_eq!(r.docs.as_deref(), Some("hello"));
        let d = parse_request("info: {name: n, type: http}\nhttp: {url: u}\ndocs: {content: c}\n")
            .unwrap();
        assert_eq!(d.docs.as_deref(), Some("c"));
        assert_eq!(d.method, "GET");
    }

    #[test]
    fn decode_follows_the_encode_url_setting() {
        let encodes = |settings: &str| {
            parse_request(&format!(
                "info: {{name: n, type: http}}\nhttp: {{url: u}}\n{settings}"
            ))
            .unwrap()
            .encodes_query
        };
        assert!(!encodes("settings: {encodeUrl: false}\n"));
        assert!(encodes("settings: {timeout: 0}\n"));
        assert!(!encodes(""));
    }

    #[test]
    fn bodies_and_bearer() {
        let r = parse_request(
            "info: {name: n, type: http}\nhttp:\n  method: POST\n  url: u\n  auth:\n    type: bearer\n    token: tok\n  body:\n    type: json\n    data: '{\"a\":1}'\n",
        )
        .unwrap();
        assert_eq!(r.auth, Auth::Bearer("tok".into()));
        assert_eq!(r.body, Body::Json("{\"a\":1}".into()));
        let f = parse_request("info: {name: n, type: http}\nhttp:\n  url: u\n  body: {type: form-urlencoded, data: []}\n").unwrap();
        assert_eq!(f.body, Body::Unsupported("form-urlencoded".into()));
    }

    #[test]
    fn graphql_mapping_variables() {
        let r = parse_request(
            "info: {name: g, type: graphql}\ngraphql:\n  url: u\n  body:\n    query: '{ a }'\n    variables:\n      id: 1\n",
        )
        .unwrap();
        assert_eq!(r.kind, Kind::Graphql);
        assert_eq!(r.method, "POST");
        assert_eq!(
            r.body,
            Body::Graphql {
                query: "{ a }".into(),
                variables: "{\n  \"id\": 1\n}".into()
            }
        );
    }

    #[test]
    fn multipart_parts() {
        let r = parse_request(
            "info: {name: m, type: http}\nhttp:\n  method: POST\n  url: u\n  body:\n    type: multipart-form\n    data:\n      - name: t\n        type: text\n        value: v\n      - name: f\n        type: file\n        value: [a.png, b.png]\n        contentType: image/png\n        disabled: true\n",
        )
        .unwrap();
        let Body::Multipart(p) = r.body else { panic!() };
        assert_eq!(p[0].value, "v");
        assert!(!p[0].is_file && p[0].enabled);
        assert_eq!(p[1].value, "a.png");
        assert!(p[1].is_file && !p[1].enabled);
        assert_eq!(p[1].content_type.as_deref(), Some("image/png"));
    }

    #[test]
    fn websocket_single_and_list_messages() {
        let one = parse_request(
            "info: {name: n, type: websocket}\nwebsocket:\n  url: ws://h/x\n  message:\n    type: json\n    data: '{\"a\":1}'\n",
        )
        .unwrap();
        assert_eq!(one.kind, Kind::Websocket);
        assert_eq!((one.method.as_str(), one.url.as_str()), ("GET", "ws://h/x"));
        let msg = |n: &str, k: &str, c: &str| WsIn {
            name: n.into(),
            kind: k.into(),
            content: c.into(),
        };
        assert_eq!(
            one.body,
            Body::Websocket(vec![msg("", "json", "{\"a\":1}")])
        );
        let many = parse_request(
            "info: {name: n, type: websocket}\nwebsocket:\n  url: ws://h/x\n  message:\n    - title: a\n      message: {type: text, data: hi}\n    - message: {type: json, data: '1'}\n",
        )
        .unwrap();
        assert_eq!(
            many.body,
            Body::Websocket(vec![msg("a", "text", "hi"), msg("", "json", "1")])
        );
    }

    #[test]
    fn grpc_single_and_list_messages() {
        let one = parse_request(
            "info: {name: n, type: grpc}\ngrpc:\n  url: h:1\n  method: /a.B/C\n  protoFilePath: p.proto\n  message: '{\"a\":1}'\n",
        )
        .unwrap();
        assert_eq!(one.kind, Kind::Grpc);
        assert_eq!((one.method.as_str(), one.url.as_str()), ("/a.B/C", "h:1"));
        assert_eq!(
            one.body,
            Body::Grpc {
                proto: "p.proto".into(),
                messages: vec!["{\"a\":1}".into()]
            }
        );
        let many = parse_request(
            "info: {name: n, type: grpc}\ngrpc:\n  url: h\n  method: /a.B/C\n  message:\n    - title: a\n      message: '{\"a\":1}'\n    - message: '{}'\n",
        )
        .unwrap();
        assert_eq!(
            many.body,
            Body::Grpc {
                proto: String::new(),
                messages: vec!["{\"a\":1}".into(), "{}".into()]
            }
        );
        let other = parse_request("info: {name: n, type: soap}\n").unwrap();
        assert_eq!(other.kind, Kind::Skip("soap".into()));
    }

    #[test]
    fn dropped_features() {
        let r = parse_request(
            "info: {name: n, type: http}\nhttp: {url: u}\nruntime:\n  scripts:\n    - type: tests\n      code: x\n    - type: before-request\n      code: y\n  assertions:\n    - expression: a\n  variables:\n    - name: v\n",
        )
        .unwrap();
        assert_eq!(r.dropped, ["tests", "scripts", "assertions", "variables"]);
        let none = parse_request(
            "info: {name: n, type: http}\nhttp: {url: u}\nruntime:\n  assertions: []\n",
        )
        .unwrap();
        assert!(none.dropped.is_empty());
    }

    #[test]
    fn level_env_ignore() {
        let l = parse_level(
            "info: {name: f}\nrequest:\n  headers:\n    - name: H\n      value: v\n  auth:\n    type: bearer\n    token: t\n",
        )
        .unwrap();
        assert_eq!(l.headers.len(), 1);
        assert_eq!(l.auth, Auth::Bearer("t".into()));
        assert_eq!(parse_level("info: {name: f}\n").unwrap().auth, Auth::None);
        let e = parse_env(
            "name: dev\nvariables:\n  - name: host\n    value: x.test\n  - name: typed\n    value: {type: string, data: d}\n  - name: off\n    value: o\n    disabled: true\n  - name: key\n    value: ''\n    secret: true\n",
        )
        .unwrap();
        assert_eq!(e.vars.len(), 3);
        assert_eq!(e.vars[1].value, "d");
        assert!(!e.vars[2].enabled);
        assert_eq!(e.secrets, ["key"]);
        let i = ignore_list(
            "opencollection: 1.0.0\nextensions:\n  bruno:\n    ignore: [node_modules, .git]\n",
        )
        .unwrap();
        assert_eq!(i, ["node_modules", ".git"]);
        assert!(ignore_list("a: 1\n").unwrap().is_empty());
    }

    #[test]
    fn text_xml_sparql_file_bodies() {
        for (kind, media) in [
            ("text", "text/plain"),
            ("xml", "application/xml"),
            ("sparql", "application/sparql-query"),
        ] {
            let r = parse_request(&format!(
                "info: {{name: n, type: http}}\nhttp:\n  url: u\n  body: {{type: {kind}, data: '<a/>'}}\n"
            ))
            .unwrap();
            assert_eq!(r.body, Body::Text("<a/>".into(), media), "{kind}");
        }
        let f = parse_request(
            "info: {name: n, type: http}\nhttp:\n  url: u\n  body: {type: file, data: []}\n",
        )
        .unwrap();
        assert_eq!(f.body, Body::Unsupported("file".into()));
    }
}
