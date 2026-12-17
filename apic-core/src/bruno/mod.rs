//! Bruno collection import: both on-disk formats (`.bru` and YAML
//! OpenCollection) parse into the types below, which the walker maps to
//! contracts.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::convert::{self, MappedContract, put_header};
use crate::file::resolve_inside;
use crate::json::{
    Grpc, Header, JsonContent, Part, Websocket, WsContent, WsMessage, method_from_str,
};
use crate::url::decode_query;

pub(crate) mod bru;
pub(crate) mod yml;

/// One `name: value` entry of a Bruno list, with whether it is enabled.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pair {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) enabled: bool,
}

/// One multipart form entry. A file entry's `value` is its first path.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FormPart {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) is_file: bool,
    pub(crate) content_type: Option<String>,
    pub(crate) enabled: bool,
}

/// One WebSocket message as written: its name, its `type` and its content.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WsIn {
    pub(crate) name: String,
    pub(crate) kind: String,
    pub(crate) content: String,
}

/// A request body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Body {
    None,
    /// A JSON body, as written.
    Json(String),
    /// A text, XML or SPARQL body, as written, and the media type Bruno sends it with.
    Text(String, &'static str),
    Multipart(Vec<FormPart>),
    /// A GraphQL body. `variables` is JSON text, empty for none.
    Graphql {
        query: String,
        variables: String,
    },
    /// The messages of a WebSocket request, in order.
    Websocket(Vec<WsIn>),
    /// A gRPC request: the proto path and the raw message texts, in order.
    Grpc {
        proto: String,
        messages: Vec<String>,
    },
    /// A body kind apic has no model for, named, e.g. `form-urlencoded`.
    Unsupported(String),
}

/// Request, folder or collection auth.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Auth {
    None,
    Inherit,
    Bearer(String),
    /// Any other mode, named, e.g. `basic`.
    Other(String),
}

/// What kind of item a request file holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Kind {
    Http,
    Graphql,
    Websocket,
    /// A gRPC request. Its `method` holds the method path, `/pkg.Service/Rpc`.
    Grpc,
    /// Not a request apic can model, named, e.g. `soap`.
    Skip(String),
}

/// One request, in either format.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BrunoRequest {
    pub(crate) name: Option<String>,
    pub(crate) kind: Kind,
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) query: Vec<Pair>,
    pub(crate) headers: Vec<Pair>,
    pub(crate) body: Body,
    pub(crate) auth: Auth,
    pub(crate) docs: Option<String>,
    /// Features present on the request that apic drops, e.g. `scripts`.
    pub(crate) dropped: Vec<String>,
    /// Whether Bruno percent-encodes the query when it sends, so the query
    /// text in the file is plain.
    pub(crate) encodes_query: bool,
}

/// The headers and auth a collection or folder passes down.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Level {
    pub(crate) headers: Vec<Pair>,
    pub(crate) auth: Auth,
}

/// One environment: its plain variables and the names of its secret ones.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct BrunoEnv {
    pub(crate) vars: Vec<Pair>,
    pub(crate) secrets: Vec<String>,
}

/// A converted collection: the contracts, the environments by name, and
/// warnings for everything left out.
pub(crate) struct Converted {
    pub(crate) contracts: Vec<MappedContract>,
    pub(crate) envs: Vec<(String, BrunoEnv)>,
    pub(crate) warnings: Vec<String>,
}

/// The parsers and file extension of one on-disk format.
struct Format {
    ext: &'static str,
    request: fn(&str) -> Result<BrunoRequest, String>,
    level: fn(&str) -> Result<Level, String>,
    env: fn(&str) -> Result<BrunoEnv, String>,
}

const BRU: Format = Format {
    ext: "bru",
    request: bru::parse_request,
    level: bru::parse_level,
    env: bru::parse_env,
};

const YML: Format = Format {
    ext: "yml",
    request: yml::parse_request,
    level: yml::parse_level,
    env: yml::parse_env,
};

const RESERVED: [&str; 5] = [
    "bruno.json",
    "collection.bru",
    "folder.bru",
    "opencollection.yml",
    "folder.yml",
];

struct Walk<'a> {
    fmt: &'a Format,
    root: &'a Path,
    ignore: Vec<String>,
    collection: Level,
    contracts: Vec<MappedContract>,
    warnings: Vec<String>,
}

/// Reads the file at `path` of the collection at `root`, refusing one that
/// leads outside it.
fn read(root: &Path, path: &Path) -> Result<String, String> {
    fs::read_to_string(resolve_inside(root, path)?)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))
}

/// Reads the Bruno collection at `dir` in whichever format it uses.
pub(crate) fn convert(dir: &Path) -> Result<Converted, String> {
    let yml_root = dir.join("opencollection.yml");
    let json_root = dir.join("bruno.json");
    let (fmt, ignore, collection) = if yml_root.is_file() {
        let text = read(dir, &yml_root)?;
        (&YML, yml::ignore_list(&text)?, Some(yml_root))
    } else if json_root.is_file() {
        let value: serde_json::Value = serde_json::from_str(&read(dir, &json_root)?)
            .map_err(|err| format!("bruno.json is not valid JSON: {err}"))?;
        let ignore = value
            .get("ignore")
            .and_then(|i| i.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        (&BRU, ignore, Some(dir.join("collection.bru")))
    } else {
        return Err(format!(
            "{} has neither opencollection.yml nor bruno.json, not a Bruno collection",
            dir.display()
        ));
    };
    let level = match collection {
        Some(p) if p.is_file() => (fmt.level)(&read(dir, &p)?)?,
        _ => Level {
            headers: Vec::new(),
            auth: Auth::None,
        },
    };
    let mut walk = Walk {
        fmt,
        root: dir,
        ignore: ignore
            .into_iter()
            .map(|i| i.trim_matches('/').to_string())
            .collect(),
        collection: level,
        contracts: Vec::new(),
        warnings: Vec::new(),
    };
    walk.dir(dir, "", Path::new(""), &mut Vec::new())?;
    let envs = walk.envs();
    let mut out = Converted {
        contracts: walk.contracts,
        envs,
        warnings: walk.warnings,
    };
    out.variable_warnings();
    Ok(out)
}

/// Variable names in `{{name}}` form, in order of appearance.
fn variables(text: &str, into: &mut Vec<String>) {
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("}}") else { break };
        let name = rest[..end].trim();
        if !name.is_empty() && !name.contains(['{', '}', '"']) && !into.iter().any(|n| n == name) {
            into.push(name.to_string());
        }
        rest = &rest[end + 2..];
    }
}

impl Converted {
    fn variable_warnings(&mut self) {
        let mut names = Vec::new();
        let mut scan = |s: &str| variables(s, &mut names);
        for c in self.contracts.iter().map(|m| &m.contract) {
            scan(&c.url);
            c.query.iter().for_each(|q| scan(&q.value));
            c.headers.iter().for_each(|h| scan(&h.value));
            if let Some(r) = &c.request {
                scan(&r.to_string());
            }
            c.multipart.iter().flatten().for_each(|p| scan(&p.value));
            if let Some(g) = &c.graphql {
                scan(&g.query);
                scan(
                    &g.variables
                        .as_ref()
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                );
            }
        }
        self.envs
            .iter()
            .flat_map(|(_, e)| &e.vars)
            .for_each(|v| scan(&v.value));
        for n in names {
            if !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                self.warnings.push(format!(
                    "variable {{{{{n}}}}} uses characters apic does not substitute, rename it to letters, digits and _"
                ));
            }
        }
    }
}

impl Walk<'_> {
    fn ignored(&self, rel: &str) -> bool {
        self.ignore.iter().any(|i| {
            rel == i
                || rel
                    .strip_prefix(i.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        })
    }

    /// Walks `path` (collection-relative `rel`, output folder `out`).
    fn dir(
        &mut self,
        path: &Path,
        rel: &str,
        out: &Path,
        levels: &mut Vec<Level>,
    ) -> Result<(), String> {
        let folder = path.join(format!("folder.{}", self.fmt.ext));
        let pushed = folder.is_file();
        if pushed {
            match read(self.root, &folder).and_then(|t| (self.fmt.level)(&t)) {
                Ok(l) => levels.push(l),
                Err(e) => {
                    self.warnings.push(format!("{}: {e}", folder.display()));
                    levels.push(Level {
                        headers: Vec::new(),
                        auth: Auth::None,
                    });
                }
            }
        }
        let mut entries: Vec<_> = fs::read_dir(path)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(|e| e.file_name());
        let mut dirs = HashSet::new();
        let mut files = HashSet::new();
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let child = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let p = entry.path();
            let is_dir = p.is_dir();
            // A symlinked folder can point back up the collection and loop.
            if is_dir && entry.file_type().is_ok_and(|t| t.is_symlink()) {
                self.warnings.push(format!(
                    "skipped {child}: symlinked folders are not followed"
                ));
                continue;
            }
            if name == "node_modules"
                || name == ".git"
                || (rel.is_empty() && is_dir && (name == "mocks" || name == "environments"))
                || (!is_dir && (name == ".env" || name.starts_with(".env.")))
                || (!is_dir && RESERVED.contains(&name.as_str()))
                || self.ignored(&child)
            {
                continue;
            }
            if is_dir {
                let slug = convert::unique_slug(&mut dirs, &convert::slugify(&name));
                self.dir(&p, &child, &out.join(slug), levels)?;
            } else if p.extension().is_some_and(|e| e == self.fmt.ext) {
                let stem = p.file_stem().unwrap_or_default().to_string_lossy();
                let slug = convert::unique_slug(&mut files, &convert::slugify(&stem));
                self.request(&p, &child, &stem, out.join(format!("{slug}.json")), levels)?;
            }
        }
        if pushed {
            levels.pop();
        }
        Ok(())
    }

    fn request(
        &mut self,
        path: &Path,
        rel: &str,
        stem: &str,
        rel_path: PathBuf,
        levels: &[Level],
    ) -> Result<(), String> {
        let req = match read(self.root, path).and_then(|t| (self.fmt.request)(&t)) {
            Ok(r) => r,
            Err(e) => {
                self.warnings.push(format!("{rel}: {e}"));
                return Ok(());
            }
        };
        if let Kind::Skip(t) = &req.kind {
            self.warnings
                .push(format!("skipped {rel}: {t} requests are not supported"));
            return Ok(());
        }
        let name = req.name.clone().unwrap_or_else(|| stem.to_string());
        let mut headers: Vec<Header> = Vec::new();
        let layers = std::iter::once(&self.collection.headers)
            .chain(levels.iter().map(|l| &l.headers))
            .chain(std::iter::once(&req.headers));
        for pair in layers.flatten().filter(|p| p.enabled) {
            put_header(&mut headers, &pair.name, &pair.value);
        }
        let auth = match &req.auth {
            Auth::Inherit => levels
                .iter()
                .rev()
                .map(|l| &l.auth)
                .chain(std::iter::once(&self.collection.auth))
                .find(|a| !matches!(a, Auth::None | Auth::Inherit))
                .unwrap_or(&Auth::None),
            other => other,
        };
        match auth {
            Auth::Bearer(t)
                if !headers
                    .iter()
                    .any(|h| h.name.eq_ignore_ascii_case("authorization")) =>
            {
                put_header(&mut headers, "Authorization", &format!("Bearer {t}"));
            }
            Auth::Other(m) => self
                .warnings
                .push(format!("{name}: {m} auth is not supported, left out")),
            _ => {}
        }
        let mut url_in = req.url.clone();
        if req.kind == Kind::Grpc && !url_in.contains("://") && !url_in.starts_with("{{") {
            url_in = format!("grpc://{url_in}");
        }
        let read: fn(&str) -> String = if req.encodes_query {
            str::to_string
        } else {
            decode_query
        };
        let (url, mut query) = convert::split_raw_url(&url_in, read);
        for pair in req.query.iter().filter(|p| p.enabled) {
            let q = crate::json::Query {
                name: read(&pair.name),
                value: read(&pair.value),
                description: None,
                required: false,
            };
            match query.iter_mut().find(|e| e.name == q.name) {
                Some(e) => *e = q,
                None => query.push(q),
            }
        }
        let (mut request, mut multipart, mut graphql, mut websocket, mut grpc) =
            (None, None, None, None, None);
        match &req.body {
            Body::None => {}
            Body::Json(t) => {
                request = convert::raw_body(
                    t,
                    "application/json",
                    &name,
                    &mut headers,
                    &mut self.warnings,
                );
            }
            Body::Text(t, media) => {
                request = convert::raw_body(t, media, &name, &mut headers, &mut self.warnings);
            }
            Body::Multipart(parts) => {
                let parts: Vec<Part> = parts
                    .iter()
                    .filter(|p| p.enabled)
                    .map(|p| Part {
                        name: p.name.clone(),
                        value: p.value.clone(),
                        filename: p.is_file.then(|| {
                            Path::new(&p.value)
                                .file_name()
                                .map(|f| f.to_string_lossy().into_owned())
                                .unwrap_or_default()
                        }),
                        content_type: p.content_type.clone(),
                        description: None,
                        required: false,
                    })
                    .collect();
                multipart = (!parts.is_empty()).then_some(parts);
            }
            Body::Graphql { query, variables } => {
                graphql = convert::graphql_body(query, variables, None, &name, &mut self.warnings);
            }
            Body::Websocket(messages) => {
                let messages = messages
                    .iter()
                    .enumerate()
                    .map(|(i, m)| WsMessage {
                        name: match m.name.trim() {
                            "" => format!("message {}", i + 1),
                            n => n.to_string(),
                        },
                        content: match (m.kind.as_str(), serde_json::from_str(&m.content)) {
                            ("json", Ok(v)) => WsContent::Json(v),
                            _ => WsContent::Text(m.content.clone()),
                        },
                    })
                    .collect();
                websocket = Some(Websocket {
                    messages,
                    timeout_ms: None,
                });
            }
            Body::Grpc { proto, messages } => {
                if proto.trim().is_empty() {
                    self.warnings.push(format!(
                        "skipped {rel}: gRPC requests without a proto file use server reflection, which is not supported"
                    ));
                    return Ok(());
                }
                let Some((service, rpc)) = req
                    .method
                    .trim_start_matches('/')
                    .rsplit_once('/')
                    .filter(|(s, r)| !s.is_empty() && !r.is_empty())
                else {
                    self.warnings.push(format!(
                        "skipped {rel}: gRPC method `{}` is not `/service/rpc`",
                        req.method
                    ));
                    return Ok(());
                };
                let mut parsed = Vec::new();
                for m in messages {
                    match serde_json::from_str::<serde_json::Value>(m) {
                        Ok(v) if v.is_object() => parsed.push(v),
                        _ => {
                            self.warnings.push(format!(
                                "skipped {rel}: a gRPC message is not a JSON object"
                            ));
                            return Ok(());
                        }
                    }
                }
                self.warnings.push(format!(
                    "{name}: check the proto path {proto}, it was relative to the Bruno collection"
                ));
                grpc = Some(Grpc {
                    proto: proto.clone(),
                    service: service.to_string(),
                    rpc: rpc.to_string(),
                    messages: parsed,
                    timeout_ms: None,
                });
            }
            Body::Unsupported(k) => self
                .warnings
                .push(format!("{name}: {k} body is not supported, left out")),
        }
        if !req.dropped.is_empty() {
            self.warnings
                .push(format!("{name}: dropped {}", req.dropped.join(", ")));
        }
        if req.kind != Kind::Grpc {
            self.warnings
                .extend(convert::method_warning(&req.method, &name));
        }
        self.contracts.push(MappedContract {
            rel_path,
            contract: JsonContent {
                name,
                description: req.docs.clone(),
                method: if req.kind == Kind::Grpc {
                    crate::json::Method::POST
                } else {
                    method_from_str(&req.method)
                },
                url,
                query,
                headers,
                request,
                multipart,
                graphql,
                websocket,
                grpc,
                responses: Vec::new(),
            },
            warning: None,
        });
        Ok(())
    }

    /// Reads `environments/*.<ext>`, a parse error becoming a warning.
    fn envs(&mut self) -> Vec<(String, BrunoEnv)> {
        let Ok(rd) = fs::read_dir(self.root.join("environments")) else {
            return Vec::new();
        };
        let mut files: Vec<_> = rd
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == self.fmt.ext))
            .collect();
        files.sort();
        let mut out = Vec::new();
        for p in files {
            let name = p
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            match read(self.root, &p).and_then(|t| (self.fmt.env)(&t)) {
                Ok(env) => out.push((name, env)),
                Err(e) => self.warnings.push(format!("environments/{name}: {e}")),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(fmt: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../tests/fixtures/bruno")
            .join(fmt)
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("apic_bruno_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn by_path(c: &Converted) -> Vec<(String, serde_json::Value)> {
        let mut v: Vec<_> = c
            .contracts
            .iter()
            .map(|m| {
                (
                    m.rel_path.to_string_lossy().replace('\\', "/"),
                    serde_json::to_value(&m.contract).unwrap(),
                )
            })
            .collect();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        v
    }

    fn find<'a>(v: &'a [(String, serde_json::Value)], path: &str) -> &'a serde_json::Value {
        &v.iter()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("{path} missing"))
            .1
    }

    fn header(c: &serde_json::Value, name: &str) -> Option<String> {
        c["headers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["name"] == name)
            .map(|h| h["value"].as_str().unwrap().to_string())
    }

    #[test]
    fn both_formats_agree_and_map_fully() {
        let bru = convert(&fixture("bru")).unwrap();
        let yml = convert(&fixture("yml")).unwrap();
        let (b, y) = (by_path(&bru), by_path(&yml));
        assert_eq!(b, y);
        let paths: Vec<&str> = b.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(
            paths,
            [
                "chat.json",
                "me.json",
                "stream.json",
                "upload_avatar.json",
                "users/create_user.json",
                "users/get_user.json"
            ]
        );
        for (_, c) in &b {
            crate::json::validate(&c.to_string()).unwrap();
        }
        let get = find(&b, "users/get_user.json");
        assert_eq!(get["url"], "{{baseUrl}}/users/{id}");
        assert_eq!(get["description"], "Fetch one user.");
        let q: Vec<&str> = get["query"]
            .as_array()
            .unwrap()
            .iter()
            .map(|q| q["name"].as_str().unwrap())
            .collect();
        assert_eq!(q, ["verbose", "page"]);
        assert_eq!(header(get, "X-Client").as_deref(), Some("apic-test"));
        assert_eq!(header(get, "X-Scope").as_deref(), Some("override"));
        assert_eq!(header(get, "X-Off"), None);
        assert_eq!(
            header(get, "Authorization").as_deref(),
            Some("Bearer {{token}}")
        );
        assert_eq!(
            header(find(&b, "users/create_user.json"), "Authorization"),
            None
        );
        let chat = find(&b, "chat.json");
        assert_eq!(chat["method"], "GET");
        assert_eq!(chat["url"], "{{baseUrl}}/ws/chat");
        assert_eq!(header(chat, "X-Room").as_deref(), Some("lobby"));
        assert_eq!(
            chat["websocket"]["messages"],
            serde_json::json!([
                {"name": "join", "type": "json", "content": {"action": "join"}},
                {"name": "message 2", "type": "text", "content": "hi"}
            ])
        );
        let stream = find(&b, "stream.json");
        assert_eq!(stream["method"], "POST");
        assert_eq!(stream["url"], "{{baseUrl}}");
        assert_eq!(header(stream, "x-trace").as_deref(), Some("1"));
        assert_eq!(
            stream["grpc"],
            serde_json::json!({
                "proto": "protos/echo.proto", "service": "echo.v1.Echo", "rpc": "Repeat",
                "messages": [{"text": "hi", "n": 2}]
            })
        );
        let me = find(&b, "me.json");
        assert_eq!(me["graphql"]["variables"]["x"], 1);
        let up = find(&b, "upload_avatar.json");
        assert_eq!(up["multipart"][1]["filename"], "avatar.png");
        assert_eq!(up["multipart"][1]["contentType"], "image/png");
        for c in [&bru, &yml] {
            let w = c.warnings.join("\n");
            assert!(w.contains("basic auth is not supported"), "{w}");
            assert!(
                w.contains("Stream: check the proto path protos/echo.proto, it was relative to the Bruno collection"),
                "{w}"
            );
            assert!(
                w.contains("skipped Reflect.") && w.contains("server reflection"),
                "{w}"
            );
            assert!(w.contains("Create User: dropped tests"), "{w}");
            assert!(!w.contains("Hidden"), "{w}");
        }
    }

    #[test]
    fn run_bruno_writes_envs_and_refuses_overwrite() {
        for fmt in ["bru", "yml"] {
            let root = temp(fmt);
            let (dest, apic) = (root.join("out"), root.join(".apic"));
            let outcome = crate::convert::run_bruno(&fixture(fmt), &dest, &apic, false).unwrap();
            assert_eq!((outcome.written, outcome.environments), (6, 1));
            assert!(dest.join("stream.json").exists());
            assert!(!dest.join("skipped").exists());
            let shared = fs::read_to_string(apic.join("env/local.toml")).unwrap();
            assert!(
                shared.contains("baseUrl") && !shared.contains("old"),
                "{shared}"
            );
            let local = fs::read_to_string(apic.join("env/local.local.toml")).unwrap();
            assert!(local.contains("token = \"\""), "{local}");
            assert!(apic.join(".gitignore").exists());
            let snapshot = |d: &Path| {
                let mut v = Vec::new();
                let mut stack = vec![d.to_path_buf()];
                while let Some(p) = stack.pop() {
                    for e in fs::read_dir(p).unwrap().flatten() {
                        if e.path().is_dir() {
                            stack.push(e.path());
                        } else {
                            v.push((e.path(), fs::read(e.path()).unwrap()));
                        }
                    }
                }
                v.sort();
                v
            };
            let before = snapshot(&root);
            assert!(crate::convert::run_bruno(&fixture(fmt), &dest, &apic, false).is_err());
            assert_eq!(snapshot(&root), before);
        }
    }

    #[test]
    fn missing_root_files_error_names_both() {
        let d = temp("empty");
        let e = convert(&d).err().unwrap();
        assert!(
            e.contains("opencollection.yml") && e.contains("bruno.json"),
            "{e}"
        );
    }

    #[test]
    fn bru_query_is_decoded_unless_bruno_encodes_it() {
        let d = temp("encode");
        fs::write(d.join("bruno.json"), "{}").unwrap();
        let req = |settings: &str| {
            format!(
                "get {{\n  url: http://h/u?q=a%20b\n}}\n\nparams:query {{\n  q: a%20b\n}}\n{settings}"
            )
        };
        fs::write(
            d.join("enc.bru"),
            req("\nsettings {\n  encodeUrl: true\n}\n"),
        )
        .unwrap();
        fs::write(d.join("plain.bru"), req("")).unwrap();
        let v = by_path(&convert(&d).unwrap());
        for (file, value) in [("enc.json", "a%20b"), ("plain.json", "a b")] {
            let q = find(&v, file)["query"].as_array().unwrap();
            assert_eq!(q.len(), 1, "{file}: {q:?}");
            assert_eq!(q[0]["value"], value, "{file}");
        }
    }

    #[test]
    fn a_bare_grpc_host_gets_the_grpc_scheme() {
        let d = temp("grpchost");
        fs::write(d.join("bruno.json"), "{}").unwrap();
        let stream = fs::read_to_string(fixture("bru").join("Stream.bru"))
            .unwrap()
            .replace("{{baseUrl}}", "localhost:50051");
        fs::write(d.join("s.bru"), stream).unwrap();
        let c = convert(&d).unwrap();
        let b = by_path(&c);
        assert_eq!(find(&b, "s.json")["url"], "grpc://localhost:50051");
    }

    #[test]
    fn unsupported_variable_name_warns_once() {
        let d = temp("var");
        fs::write(d.join("bruno.json"), "{}").unwrap();
        fs::write(
            d.join("a.bru"),
            "get {\n  url: http://{{echo-host}}/{{echo-host}}\n}\n",
        )
        .unwrap();
        let c = convert(&d).unwrap();
        let n = c
            .warnings
            .iter()
            .filter(|w| w.contains("{{echo-host}}"))
            .count();
        assert_eq!(n, 1, "{:?}", c.warnings);
    }

    #[test]
    fn an_unreadable_request_is_skipped_with_a_warning() {
        let d = temp("utf8");
        fs::write(d.join("bruno.json"), "{}").unwrap();
        fs::write(d.join("ok.bru"), "get {\n  url: http://h/ok\n}\n").unwrap();
        fs::write(d.join("bad.bru"), b"\xff\xfe\x00bad").unwrap();
        let c = convert(&d).unwrap();
        let v = by_path(&c);
        assert_eq!(v.len(), 1, "{v:?}");
        find(&v, "ok.json");
        assert!(
            c.warnings.iter().any(|w| w.contains("bad.bru")),
            "{:?}",
            c.warnings
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_is_not_followed() {
        let d = temp("symlink");
        fs::write(d.join("bruno.json"), "{}").unwrap();
        fs::create_dir_all(d.join("users")).unwrap();
        fs::write(d.join("users/get.bru"), "get {\n  url: http://h/u\n}\n").unwrap();
        std::os::unix::fs::symlink("..", d.join("users/loop")).unwrap();
        let c = convert(&d).unwrap();
        let v = by_path(&c);
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(
            c.warnings
                .iter()
                .any(|w| w.contains("users/loop") && w.contains("not followed")),
            "{:?}",
            c.warnings
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_linked_from_outside_the_collection_is_not_read() {
        use std::os::unix::fs::symlink;
        let d = temp("outside");
        let root = d.join("collection");
        fs::create_dir_all(root.join("users")).unwrap();
        fs::create_dir_all(root.join("environments")).unwrap();
        fs::write(root.join("bruno.json"), "{}").unwrap();
        fs::write(root.join("ok.bru"), "get {\n  url: http://h/ok\n}\n").unwrap();
        fs::write(
            root.join("users/get.bru"),
            "get {\n  url: http://h/users\n}\n",
        )
        .unwrap();
        fs::write(
            d.join("private.bru"),
            "get {\n  url: http://h/private\n}\n\nheaders {\n  X-Key: private\n}\n\nvars {\n  key: private\n}\n",
        )
        .unwrap();
        symlink("ok.bru", root.join("alias.bru")).unwrap();
        symlink("../private.bru", root.join("steal.bru")).unwrap();
        symlink("../../private.bru", root.join("users/folder.bru")).unwrap();
        symlink("../../private.bru", root.join("environments/dev.bru")).unwrap();

        let c = convert(&root).unwrap();
        let v = by_path(&c);
        let paths: Vec<&str> = v.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["alias.json", "ok.json", "users/get.json"]);
        assert!(v.iter().all(|(_, c)| !c.to_string().contains("private")));
        assert!(c.envs.is_empty());
        for name in ["steal.bru", "users/folder.bru", "environments/dev"] {
            assert!(
                c.warnings
                    .iter()
                    .any(|w| w.contains(name) && w.contains("leads outside")),
                "{name}: {:?}",
                c.warnings
            );
        }

        for name in ["bruno.json", "opencollection.yml"] {
            let _ = fs::remove_file(root.join(name));
            fs::write(d.join(name), "{}").unwrap();
            symlink(d.join(name), root.join(name)).unwrap();
            let err = convert(&root).err().unwrap();
            assert!(err.contains(name) && err.contains("leads outside"), "{err}");
        }
    }

    #[test]
    fn text_body_becomes_string_request_and_unsupported_warns() {
        let d = temp("body");
        fs::write(d.join("bruno.json"), "{}").unwrap();
        fs::write(
            d.join("t.bru"),
            "post {\n  url: http://h/t\n  body: xml\n}\nbody:xml {\n  <a/>\n}\n",
        )
        .unwrap();
        fs::write(
            d.join("u.bru"),
            "post {\n  url: http://h/u\n  body: formUrlEncoded\n}\n",
        )
        .unwrap();
        let c = convert(&d).unwrap();
        let v = by_path(&c);
        let t = find(&v, "t.json");
        assert_eq!(t["request"], serde_json::Value::String("<a/>".into()));
        let u = find(&v, "u.json");
        assert!(u.get("request").is_none_or(|r| r.is_null()), "{u}");
        assert!(
            c.warnings
                .iter()
                .any(|w| w.contains("form-urlencoded body is not supported")),
            "{:?}",
            c.warnings
        );
    }

    #[test]
    fn text_and_xml_bodies_carry_their_content_type() {
        let ct = |c: &serde_json::Value| -> Vec<String> {
            c["headers"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|h| {
                    h["name"]
                        .as_str()
                        .unwrap()
                        .eq_ignore_ascii_case("content-type")
                })
                .map(|h| h["value"].as_str().unwrap().to_string())
                .collect()
        };
        let d = temp("ctype_bru");
        fs::write(d.join("bruno.json"), "{}").unwrap();
        fs::write(
            d.join("plain.bru"),
            "post {\n  url: http://h/a\n  body: xml\n}\nbody:xml {\n  <a/>\n}\n",
        )
        .unwrap();
        fs::write(
            d.join("set.bru"),
            "post {\n  url: http://h/b\n  body: xml\n}\nheaders {\n  content-type: text/xml\n}\nbody:xml {\n  <a/>\n}\n",
        )
        .unwrap();
        fs::write(
            d.join("bad.bru"),
            "post {\n  url: http://h/c\n  body: json\n}\nbody:json {\n  {\"id\": {{id}}}\n}\n",
        )
        .unwrap();
        let c = convert(&d).unwrap();
        let v = by_path(&c);
        assert_eq!(ct(find(&v, "plain.json")), ["application/xml"]);
        assert_eq!(ct(find(&v, "set.json")), ["text/xml"]);
        assert!(find(&v, "bad.json")["request"].is_string());
        assert!(
            c.warnings.iter().any(|w| w.contains("not valid JSON")),
            "{:?}",
            c.warnings
        );

        let d = temp("ctype_yml");
        fs::write(
            d.join("opencollection.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: C\n",
        )
        .unwrap();
        let req = |headers: &str, body: &str| {
            format!(
                "info: {{name: n, type: http}}\nhttp:\n  method: POST\n  url: http://h/x\n{headers}  body: {body}\n"
            )
        };
        fs::write(d.join("plain.yml"), req("", "{type: xml, data: '<a/>'}")).unwrap();
        fs::write(
            d.join("set.yml"),
            req(
                "  headers:\n    - {name: content-type, value: text/xml}\n",
                "{type: xml, data: '<a/>'}",
            ),
        )
        .unwrap();
        fs::write(
            d.join("bad.yml"),
            req("", "{type: json, data: '{\"id\": {{id}}}'}"),
        )
        .unwrap();
        let c = convert(&d).unwrap();
        let v = by_path(&c);
        assert_eq!(ct(find(&v, "plain.json")), ["application/xml"]);
        assert_eq!(ct(find(&v, "set.json")), ["text/xml"]);
        assert!(find(&v, "bad.json")["request"].is_string());
        assert!(
            c.warnings.iter().any(|w| w.contains("not valid JSON")),
            "{:?}",
            c.warnings
        );
    }
}
