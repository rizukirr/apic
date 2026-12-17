//! Running a contract's gRPC call.
//!
//! [`prepare`] is pure: it fills variables, compiles the `.proto` and encodes
//! the messages. [`run`] opens one HTTP/2 connection on a current-thread
//! runtime, so the rest of apic stays blocking.

use crate::file::{confine_to_dir, resolve_inside};
use crate::http::{
    BODY_LIMIT, build_headers, contract_timeout, count_message, over_limit, parse_url, ready_url,
    substitute_json,
};
use crate::json::{DEFAULT_GRPC_TIMEOUT_MS, JsonContent};
use crate::url::percent_decode;
use crate::vars::Vars;
use prost_reflect::prost::Message;
use prost_reflect::{DescriptorPool, DynamicMessage, MessageDescriptor, SerializeOptions};
use protox::file::{ChainFileResolver, File, FileResolver, GoogleFileResolver};
use serde_json::Value;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring};
use ureq::http::Request;

/// A gRPC call ready to run.
pub struct PreparedCall {
    host: String,
    port: u16,
    tls: bool,
    path: String,
    metadata: Vec<(String, String)>,
    messages: Vec<Vec<u8>>,
    output: MessageDescriptor,
    streaming: bool,
    server_streaming: bool,
    timeout: Duration,
}

impl PreparedCall {
    /// "/package.Service/Rpc".
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Whether the rpc streams requests or replies.
    pub fn is_streaming(&self) -> bool {
        self.streaming
    }
}

/// What came back: the gRPC status, the reply metadata (headers then
/// trailers, without the grpc-status and grpc-message trailers), and every
/// reply message as JSON.
#[derive(Debug, Clone)]
pub struct Call {
    pub status: u32,
    pub message: String,
    pub metadata: Vec<(String, String)>,
    pub messages: Vec<Value>,
    pub server_streaming: bool,
    pub elapsed: Duration,
}

const STATUS_NAMES: [&str; 17] = [
    "OK",
    "CANCELLED",
    "UNKNOWN",
    "INVALID_ARGUMENT",
    "DEADLINE_EXCEEDED",
    "NOT_FOUND",
    "ALREADY_EXISTS",
    "PERMISSION_DENIED",
    "RESOURCE_EXHAUSTED",
    "FAILED_PRECONDITION",
    "ABORTED",
    "OUT_OF_RANGE",
    "UNIMPLEMENTED",
    "INTERNAL",
    "UNAVAILABLE",
    "DATA_LOSS",
    "UNAUTHENTICATED",
];

impl Call {
    /// The canonical name of `status`, e.g. "OK", "INVALID_ARGUMENT".
    pub fn status_name(&self) -> &'static str {
        STATUS_NAMES
            .get(self.status as usize)
            .copied()
            .unwrap_or("UNKNOWN")
    }

    /// The call as an HTTP-shaped reply: status = gRPC code, reason = its
    /// name, headers = metadata plus `content-type: application/json`, body =
    /// the one reply object for a non-streaming rpc (empty when none came),
    /// or a JSON array of every reply for a server-streaming rpc.
    pub fn to_reply(&self) -> crate::http::Reply {
        let mut headers: Vec<(String, String)> = self
            .metadata
            .iter()
            .filter(|(k, _)| !k.eq_ignore_ascii_case("content-type"))
            .cloned()
            .collect();
        headers.push(("content-type".into(), "application/json".into()));
        let body = if self.server_streaming {
            serde_json::to_vec_pretty(&self.messages).unwrap_or_default()
        } else {
            self.messages
                .first()
                .and_then(|m| serde_json::to_vec_pretty(m).ok())
                .unwrap_or_default()
        };
        crate::http::Reply {
            status: self.status as u16,
            reason: self.status_name().to_string(),
            headers,
            body,
            elapsed: self.elapsed,
        }
    }
}

/// Where a contract's call goes: whether it uses TLS, the host without
/// brackets, and the port.
pub(crate) fn endpoint(contract: &JsonContent, vars: &Vars) -> Result<(bool, String, u16), String> {
    let url = ready_url(contract, vars)?;
    let lower = url.to_ascii_lowercase();
    let tls = if lower.starts_with("grpcs://") || lower.starts_with("https://") {
        true
    } else if lower.starts_with("grpc://") || lower.starts_with("http://") {
        false
    } else {
        return Err(format!(
            "The URL must start with grpc://, grpcs://, http:// or https:// after filling variables: {}",
            contract.url
        ));
    };
    let uri = parse_url(&url).map_err(|why| format!("{why}: {}", contract.url))?;
    let host = uri
        .host()
        .unwrap_or_default()
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    let port = uri.port_u16().unwrap_or(if tls { 443 } else { 80 });
    Ok((tls, host, port))
}

/// Opens a `.proto` and its imports from `dir`, refusing one that leads
/// outside `root`.
struct ProjectProtos {
    root: PathBuf,
    dir: PathBuf,
}

impl FileResolver for ProjectProtos {
    fn open_file(&self, name: &str) -> Result<File, protox::Error> {
        let path = resolve_inside(&self.root, &self.dir.join(name)).map_err(protox::Error::new)?;
        File::open(name, &path).map_err(|err| {
            // The parser refuses an import with `..` or an absolute path and
            // does not say which, so name the one that leads outside.
            let source = std::fs::read_to_string(&path).unwrap_or_default();
            source
                .lines()
                .filter(|line| line.trim_start().starts_with("import"))
                .filter_map(|line| line.split(['"', '\'']).nth(1))
                .find_map(|import| resolve_inside(&self.root, &self.dir.join(import)).err())
                .map_or(err, protox::Error::new)
        })
    }
}

/// Builds the call for `contract` with `vars`, reading the `.proto` under
/// `project_root`. Refuses a contract without `grpc`, an unfilled `{name}`
/// path param, a URL scheme other than grpc(s):// or http(s)://, an unknown
/// service or rpc, messages the rpc cannot take, and a `timeout_ms` of more
/// than `u32::MAX` seconds. An import that leads outside `project_root` is
/// refused.
pub fn prepare(
    contract: &JsonContent,
    vars: &Vars,
    project_root: &Path,
) -> Result<PreparedCall, String> {
    let grpc = contract
        .grpc
        .as_ref()
        .ok_or("The contract has no `grpc` body")?;
    let (tls, host, port) = endpoint(contract, vars)?;
    let timeout = contract_timeout(grpc.timeout_ms, DEFAULT_GRPC_TIMEOUT_MS)?;

    let proto = confine_to_dir(project_root, &project_root.join(grpc.proto.trim()))?;
    let dir = proto.parent().unwrap_or(project_root);
    let file = proto
        .file_name()
        .ok_or_else(|| format!("Invalid proto path: {}", grpc.proto))?;
    let mut resolver = ChainFileResolver::new();
    resolver.add(ProjectProtos {
        root: project_root.into(),
        dir: dir.into(),
    });
    resolver.add(GoogleFileResolver::new());
    let mut compiler = protox::Compiler::with_file_resolver(resolver);
    compiler
        .include_imports(true)
        .open_file(file)
        .map_err(|e| format!("Cannot compile {}: {e}", grpc.proto))?;
    let set = compiler.file_descriptor_set();
    let pool = DescriptorPool::from_file_descriptor_set(set)
        .map_err(|e| format!("Invalid proto {}: {e}", grpc.proto))?;
    let service = pool
        .get_service_by_name(&grpc.service)
        .or_else(|| pool.services().find(|s| s.name() == grpc.service))
        .ok_or_else(|| format!("Service `{}` not found in {}", grpc.service, grpc.proto))?;
    let method = service
        .methods()
        .find(|m| m.name() == grpc.rpc)
        .ok_or_else(|| {
            format!(
                "Rpc `{}` not found in service {}",
                grpc.rpc,
                service.full_name()
            )
        })?;
    let (client_streaming, server_streaming) =
        (method.is_client_streaming(), method.is_server_streaming());
    if !client_streaming && grpc.messages.len() != 1 {
        return Err(format!(
            "Rpc {} takes exactly one message, the contract has {}",
            grpc.rpc,
            grpc.messages.len()
        ));
    }
    let input = method.input();
    let messages = grpc
        .messages
        .iter()
        .enumerate()
        .map(|(i, m)| {
            DynamicMessage::deserialize(input.clone(), substitute_json(m, vars))
                .map(|d| d.encode_to_vec())
                .map_err(|e| format!("grpc.messages[{i}] does not fit {}: {e}", input.full_name()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let metadata = build_headers(contract, vars, "")
        .into_iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v))
        .filter(|(k, _)| k != "content-type" && k != "te")
        .collect();
    let prepared = PreparedCall {
        host,
        port,
        tls,
        path: format!("/{}/{}", service.full_name(), method.name()),
        metadata,
        messages,
        output: method.output(),
        streaming: client_streaming || server_streaming,
        server_streaming,
        timeout,
    };
    request_head(&prepared)?;
    Ok(prepared)
}

/// The raw outcome of the exchange, before decoding.
struct Raw {
    status: u32,
    message: String,
    metadata: Vec<(String, String)>,
    frames: Vec<Vec<u8>>,
}

fn frame(msg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(msg.len() + 5);
    out.push(0);
    out.extend_from_slice(&(msg.len() as u32).to_be_bytes());
    out.extend_from_slice(msg);
    out
}

fn unframe(buf: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut total = 0;
    while at < buf.len() {
        let head = buf
            .get(at..at + 5)
            .ok_or("The reply ended inside a message header")?;
        if head[0] != 0 {
            return Err("The reply is compressed, which apic does not support".into());
        }
        let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let body = buf
            .get(at + 5..at + 5 + len)
            .ok_or("The reply ended inside a message")?;
        count_message(&mut total, len)?;
        out.push(body.to_vec());
        at += 5 + len;
    }
    Ok(out)
}

fn h2err(e: impl std::fmt::Display) -> String {
    format!("gRPC call failed: {e}")
}

/// The request line and headers of the call for `p`, with no body. Refuses a
/// header that cannot be sent.
fn request_head(p: &PreparedCall) -> Result<Request<()>, String> {
    let scheme = if p.tls { "https" } else { "http" };
    let host = if p.host.contains(':') {
        format!("[{}]", p.host)
    } else {
        p.host.clone()
    };
    let uri = format!("{scheme}://{host}:{}{}", p.port, p.path);
    let mut req = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/grpc")
        .header("te", "trailers");
    for (k, v) in &p.metadata {
        req = req.header(k.as_str(), v.as_str());
    }
    req.body(()).map_err(|e| format!("Invalid request: {e}"))
}

async fn exchange<T>(io: T, p: &PreparedCall) -> Result<Raw, String>
where
    T: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (client, conn) = h2::client::Builder::new()
        .handshake::<T, Cursor<Vec<u8>>>(io)
        .await
        .map_err(h2err)?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let mut client = client.ready().await.map_err(h2err)?;
    let req = request_head(p)?;
    let (resp, mut send) = client.send_request(req, false).map_err(h2err)?;
    for m in &p.messages {
        send.send_data(Cursor::new(frame(m)), false)
            .map_err(h2err)?;
    }
    send.send_data(Cursor::new(Vec::new()), true)
        .map_err(h2err)?;

    let (parts, mut body) = resp.await.map_err(h2err)?.into_parts();
    let mut buf = Vec::new();
    while let Some(chunk) = body.data().await {
        let chunk = chunk.map_err(h2err)?;
        if (buf.len() + chunk.len()) as u64 > BODY_LIMIT {
            return Err(over_limit());
        }
        buf.extend_from_slice(&chunk);
        body.flow_control()
            .release_capacity(chunk.len())
            .map_err(h2err)?;
    }
    let trailers = body.trailers().await.map_err(h2err)?;

    let mut metadata = Vec::new();
    let (mut status, mut message) = (None, String::new());
    for map in std::iter::once(&parts.headers).chain(trailers.as_ref()) {
        for (k, v) in map {
            let val = String::from_utf8_lossy(v.as_bytes()).into_owned();
            match k.as_str() {
                "grpc-status" => status = val.trim().parse::<u32>().ok(),
                "grpc-message" => {
                    message = String::from_utf8_lossy(&percent_decode(&val)).into_owned()
                }
                _ => metadata.push((k.to_string(), val)),
            }
        }
    }
    let status = status.ok_or("The reply has no grpc-status")?;
    Ok(Raw {
        status,
        message,
        metadata,
        frames: unframe(&buf)?,
    })
}

async fn connect_and_exchange(p: &PreparedCall, connect: Duration) -> Result<Raw, String> {
    let addr = format!("{}:{}", p.host, p.port);
    let tcp = timeout(connect, TcpStream::connect(&addr))
        .await
        .map_err(|_| format!("Cannot connect to {addr}: timed out"))?
        .map_err(|e| format!("Cannot connect to {addr}: {e}"))?;
    // HTTP/2 sends small window updates, which Nagle would delay.
    tcp.set_nodelay(true).ok();
    let call = async {
        if p.tls {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let mut config =
                ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
                    .with_safe_default_protocol_versions()
                    .map_err(|e| format!("TLS setup failed: {e}"))?
                    .with_root_certificates(roots)
                    .with_no_client_auth();
            config.alpn_protocols = vec![b"h2".to_vec()];
            let name = ServerName::try_from(p.host.clone())
                .map_err(|e| format!("Invalid TLS host {}: {e}", p.host))?;
            let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
                .connect(name, tcp)
                .await
                .map_err(|e| format!("TLS handshake with {addr} failed: {e}"))?;
            exchange(tls, p).await
        } else {
            exchange(tcp, p).await
        }
    };
    timeout(p.timeout, call)
        .await
        .map_err(|_| format!("The gRPC call timed out after {} ms", p.timeout.as_millis()))?
}

/// Connects, sends every message and reads the reply. The exchange after
/// connecting is bounded by the contract's `timeout_ms`.
pub fn run(prepared: &PreparedCall, connect_timeout: Duration) -> Result<Call, String> {
    let start = Instant::now();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Cannot start the runtime: {e}"))?;
    let raw = rt.block_on(connect_and_exchange(prepared, connect_timeout))?;
    let opts = SerializeOptions::new().skip_default_fields(false);
    let messages = raw
        .frames
        .iter()
        .map(|f| {
            let msg = DynamicMessage::decode(prepared.output.clone(), f.as_slice())
                .map_err(|e| format!("Cannot decode a reply message: {e}"))?;
            msg.serialize_with_options(serde_json::value::Serializer, &opts)
                .map_err(|e| format!("Cannot convert a reply message: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Call {
        status: raw.status,
        message: raw.message,
        metadata: raw.metadata,
        messages,
        server_streaming: prepared.server_streaming,
        elapsed: start.elapsed(),
    })
}

/// Fills `contract` with `vars` and runs it.
pub fn call(
    contract: &JsonContent,
    vars: &Vars,
    project_root: &Path,
    connect_timeout: Duration,
) -> Result<Call, String> {
    run(&prepare(contract, vars, project_root)?, connect_timeout)
}

/// A local echo server for tests, here and in the crates that drive gRPC.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::{frame, unframe};
    use prost_reflect::{DescriptorPool, DynamicMessage, Value};
    use std::io::Cursor;
    use std::path::Path;
    use tokio::net::TcpListener;
    use ureq::http::{HeaderMap, HeaderValue, Response};

    /// Serves `echo.v1.Echo` from `proto` on 127.0.0.1 until the process
    /// exits and returns its `grpc://127.0.0.1:<port>` URL.
    pub fn serve(proto: &Path) -> String {
        let dir = proto.parent().unwrap();
        let set = protox::compile([proto.file_name().unwrap()], [dir]).unwrap();
        let pool = DescriptorPool::from_file_descriptor_set(set).unwrap();
        let msg = pool.get_message_by_name("echo.v1.Msg").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = TcpListener::from_std(listener).unwrap();
                loop {
                    let Ok((sock, _)) = listener.accept().await else {
                        continue;
                    };
                    sock.set_nodelay(true).ok();
                    let msg = msg.clone();
                    tokio::spawn(async move {
                        let Ok(mut conn) = h2::server::Builder::new()
                            .handshake::<_, Cursor<Vec<u8>>>(sock)
                            .await
                        else {
                            return;
                        };
                        while let Some(Ok((req, resp))) = conn.accept().await {
                            tokio::spawn(handle(msg.clone(), req, resp));
                        }
                    });
                }
            });
        });
        format!("grpc://127.0.0.1:{port}")
    }

    async fn handle(
        desc: prost_reflect::MessageDescriptor,
        req: ureq::http::Request<h2::RecvStream>,
        mut resp: h2::server::SendResponse<Cursor<Vec<u8>>>,
    ) {
        use prost_reflect::prost::Message;
        let rpc = req
            .uri()
            .path()
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();
        let auth = req.headers().get("authorization").cloned();
        let trace = req.headers().get("x-trace").cloned();
        let seen_types = req.headers().get_all("content-type").iter().count();
        let mut body = req.into_body();
        let mut buf = Vec::new();
        while let Some(Ok(chunk)) = body.data().await {
            buf.extend_from_slice(&chunk);
            let _ = body.flow_control().release_capacity(chunk.len());
        }
        let msgs: Vec<DynamicMessage> = unframe(&buf)
            .unwrap_or_default()
            .iter()
            .map(|b| DynamicMessage::decode(desc.clone(), b.as_slice()).unwrap())
            .collect();
        let text = |m: &DynamicMessage| {
            m.get_field_by_name("text")
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default()
        };
        let n = |m: &DynamicMessage| {
            m.get_field_by_name("n")
                .and_then(|v| v.as_i32())
                .unwrap_or(0)
        };
        let make = |t: String, n: i32| {
            let mut m = DynamicMessage::new(desc.clone());
            m.set_field_by_name("text", Value::String(t));
            m.set_field_by_name("n", Value::I32(n));
            m
        };
        let first = msgs.first().map(&text).unwrap_or_default();
        if first == "slow" {
            std::future::pending::<()>().await;
        }
        let mut head = Response::builder()
            .status(200)
            .header("content-type", "application/grpc");
        if let Some(a) = auth {
            head = head.header("x-seen-auth", a);
        }
        if let Some(t) = trace {
            head = head.header("x-seen-trace", t);
        }
        head = head.header("x-seen-content-types", seen_types.to_string());
        if first == "fail" {
            let head = head
                .header("grpc-status", "3")
                .header("grpc-message", "bad")
                .body(())
                .unwrap();
            let _ = resp.send_response(head, true);
            return;
        }
        let replies: Vec<DynamicMessage> = match rpc.as_str() {
            "Collect" => {
                let joined = msgs.iter().map(&text).collect::<Vec<_>>().join(",");
                vec![make(joined, msgs.len() as i32)]
            }
            "Repeat" => msgs
                .first()
                .map(|m| (0..n(m)).map(|_| make(text(m), 0)).collect())
                .unwrap_or_default(),
            _ => msgs,
        };
        let Ok(mut out) = resp.send_response(head.body(()).unwrap(), false) else {
            return;
        };
        for r in replies {
            let _ = out.send_data(Cursor::new(frame(&r.encode_to_vec())), false);
        }
        let mut trailers = HeaderMap::new();
        trailers.insert("grpc-status", HeaderValue::from_static("0"));
        let _ = out.send_trailers(trailers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .into()
    }

    fn server() -> String {
        testing::serve(&root().join("tests/fixtures/grpc/echo.proto"))
    }

    fn contract(url: &str, service: &str, rpc: &str, msgs: Value, timeout_ms: u64) -> JsonContent {
        serde_json::from_value(json!({
            "name": "g", "description": "", "method": "POST", "url": url,
            "query": [], "headers": [{"name": "Authorization", "value": "Bearer {{tok}}"}],
            "grpc": { "proto": "tests/fixtures/grpc/echo.proto", "service": service,
                      "rpc": rpc, "messages": msgs, "timeout_ms": timeout_ms },
            "responses": []
        }))
        .unwrap()
    }

    fn vars() -> Vars {
        [("tok".to_string(), "abc".to_string())].into()
    }

    fn go(url: &str, rpc: &str, msgs: Value) -> Result<Call, String> {
        call(
            &contract(url, "echo.v1.Echo", rpc, msgs, 2000),
            &vars(),
            &root(),
            Duration::from_secs(2),
        )
    }

    #[test]
    fn unary_say() {
        let c = go(&server(), "Say", json!([{"text": "hi", "n": 2}])).unwrap();
        assert_eq!((c.status, c.status_name()), (0, "OK"));
        assert_eq!(c.messages, vec![json!({"text": "hi", "n": 2})]);
        let r = c.to_reply();
        assert_eq!(r.status, 0);
        assert_eq!(r.reason, "OK");
        assert_eq!(
            serde_json::from_slice::<Value>(&r.body).unwrap(),
            json!({"text": "hi", "n": 2})
        );
    }

    #[test]
    fn contract_content_type_is_not_sent_as_metadata() {
        let mut c = contract(
            &server(),
            "echo.v1.Echo",
            "Say",
            json!([{"text": "hi"}]),
            2000,
        );
        c.headers = serde_json::from_value(json!([
            {"name": "Content-Type", "value": "application/json"},
            {"name": "TE", "value": "gzip"},
            {"name": "x-trace", "value": "1"}
        ]))
        .unwrap();
        let r = call(&c, &vars(), &root(), Duration::from_secs(2)).unwrap();
        let has = |k: &str, v: &str| r.metadata.contains(&(k.into(), v.into()));
        assert!(has("x-seen-content-types", "1"), "{:?}", r.metadata);
        assert!(has("x-seen-trace", "1"), "{:?}", r.metadata);
    }

    #[test]
    fn client_streaming_collect() {
        let c = go(&server(), "Collect", json!([{"text": "a"}, {"text": "b"}])).unwrap();
        assert_eq!(c.messages, vec![json!({"text": "a,b", "n": 2})]);
    }

    #[test]
    fn server_streaming_repeat() {
        let c = go(&server(), "Repeat", json!([{"text": "x", "n": 3}])).unwrap();
        assert_eq!(c.messages.len(), 3);
        assert!(c.server_streaming);
        let body: Value = serde_json::from_slice(&c.to_reply().body).unwrap();
        assert_eq!(body.as_array().unwrap().len(), 3);
    }

    #[test]
    fn bidirectional_chat() {
        let c = go(&server(), "Chat", json!([{"text": "a"}, {"text": "b"}])).unwrap();
        assert_eq!(
            c.messages,
            vec![json!({"text": "a", "n": 0}), json!({"text": "b", "n": 0})]
        );
    }

    #[test]
    fn failing_status() {
        let c = go(&server(), "Say", json!([{"text": "fail"}])).unwrap();
        assert_eq!((c.status, c.message.as_str()), (3, "bad"));
        assert_eq!(c.status_name(), "INVALID_ARGUMENT");
        assert!(c.messages.is_empty());
        assert!(c.to_reply().body.is_empty());
    }

    #[test]
    fn slow_call_times_out() {
        let url = server();
        let start = Instant::now();
        let err = call(
            &contract(&url, "echo.v1.Echo", "Say", json!([{"text": "slow"}]), 200),
            &vars(),
            &root(),
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert!(err.contains("timed out after 200 ms"), "{err}");
        assert!(start.elapsed() < Duration::from_millis(2000));
    }

    #[test]
    fn variables_are_filled() {
        let url = server().replace("127.0.0.1", "{{h}}");
        let mut v = vars();
        v.insert("h".into(), "127.0.0.1".into());
        v.insert("t".into(), "filled".into());
        let c = call(
            &contract(&url, "echo.v1.Echo", "Say", json!([{"text": "$t"}]), 2000),
            &v,
            &root(),
            Duration::from_secs(2),
        )
        .unwrap();
        assert_eq!(c.messages[0]["text"], "filled");
        assert!(
            c.metadata
                .contains(&("x-seen-auth".into(), "Bearer abc".into())),
            "{:?}",
            c.metadata
        );
    }

    #[test]
    fn unsendable_metadata_is_refused_by_prepare() {
        let mut c = contract(
            "grpc://h:1",
            "echo.v1.Echo",
            "Say",
            json!([{"text": "a"}]),
            100,
        );
        c.headers = serde_json::from_value(json!([{"name": "x y", "value": "1"}])).unwrap();
        let err = prepare(&c, &vars(), &root()).err().unwrap_or_default();
        assert!(err.contains("Invalid request"), "{err}");
    }

    #[test]
    fn replies_past_the_limit_are_an_error() {
        let text = "x".repeat(1024 * 1024);
        let c = contract(
            &server(),
            "echo.v1.Echo",
            "Repeat",
            json!([{"text": text, "n": 60}]),
            30000,
        );
        let err = call(&c, &vars(), &root(), Duration::from_secs(2)).unwrap_err();
        assert!(err.contains("50 MiB"), "{err}");
    }

    #[test]
    fn empty_replies_reach_the_limit() {
        let err = unframe(&[0u8; 5].repeat(204801)).unwrap_err();
        assert!(err.contains("50 MiB"), "{err}");
        assert!(unframe(&[0u8; 5].repeat(3)).is_ok());
    }

    #[test]
    fn a_wrong_scheme_error_shows_the_contract_url() {
        let c = contract(
            "{{tok}}://h:1/$tok",
            "echo.v1.Echo",
            "Say",
            json!([{}]),
            100,
        );
        let mut v = vars();
        v.insert("tok".into(), "s3cret".into());
        let shows = |err: String| {
            assert!(err.ends_with("{{tok}}://h:1/$tok"), "{err}");
            assert!(!err.contains("s3cret"), "{err}");
        };
        shows(prepare(&c, &v, &root()).err().unwrap());
        shows(crate::http::preview(&c, &v, &root()).unwrap_err());
    }

    #[test]
    fn an_invalid_url_error_ends_with_the_contract_url() {
        let c = contract("grpc://{{h}}/x", "echo.v1.Echo", "Say", json!([{}]), 100);
        let err = prepare(&c, &vars(), &root()).err().unwrap();
        assert!(err.ends_with(": grpc://{{h}}/x"), "{err}");
    }

    #[test]
    fn prepare_refuses_bad_contracts() {
        let ok = json!([{"text": "a"}]);
        let p = |url: &str, svc: &str, rpc: &str, m: Value| {
            prepare(&contract(url, svc, rpc, m, 100), &vars(), &root())
                .err()
                .unwrap_or_default()
        };
        assert!(p("ftp://h:1", "echo.v1.Echo", "Say", ok.clone()).contains("grpc://"));
        assert!(p("grpc://h:1", "echo.v1.Nope", "Say", ok.clone()).contains("Nope"));
        assert!(p("grpc://h:1", "echo.v1.Echo", "Nope", ok.clone()).contains("Nope"));
        assert!(
            p("grpc://h:1", "echo.v1.Echo", "Say", json!([{"bogus": 1}])).contains("messages[0]")
        );
        assert!(p("grpc://h:1", "echo.v1.Echo", "Say", json!([{}, {}])).contains("exactly one"));
        assert!(p("grpc://h:1/{id}", "echo.v1.Echo", "Say", ok).contains("{id}"));
        let good = prepare(
            &contract("grpc://h:1", "echo.v1.Echo", "Chat", json!([]), 100),
            &vars(),
            &root(),
        )
        .unwrap();
        assert_eq!(good.path(), "/echo.v1.Echo/Chat");
        assert!(good.is_streaming());
    }

    #[cfg(unix)]
    #[test]
    fn imports_must_stay_inside_the_project() {
        use std::fs;
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("apic_grpc_import_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = dir.join("project");
        fs::create_dir_all(project.join("protos")).unwrap();
        fs::create_dir_all(project.join("shared")).unwrap();
        let message = "syntax = \"proto3\";\npackage t;\nmessage C { string text = 1; }\n";
        for path in [
            "project/protos/c.proto",
            "project/shared/c.proto",
            "c.proto",
        ] {
            fs::write(dir.join(path), message).unwrap();
        }
        symlink("../shared/c.proto", project.join("protos/inside.proto")).unwrap();
        symlink(dir.join("c.proto"), project.join("protos/outside.proto")).unwrap();
        symlink(&dir, project.join("protos/vendor")).unwrap();

        let prepare_with = |import: &str| {
            let main = format!(
                "syntax = \"proto3\";\npackage t;\nimport \"{import}\";\n\
                 import \"google/protobuf/empty.proto\";\n\
                 service S {{ rpc Go(C) returns (google.protobuf.Empty); }}\n"
            );
            fs::write(project.join("protos/main.proto"), main).unwrap();
            let mut contract = contract("grpc://h:1", "t.S", "Go", json!([{"text": "a"}]), 100);
            contract.grpc.as_mut().unwrap().proto = "protos/main.proto".into();
            prepare(&contract, &vars(), &project).err()
        };
        for import in ["c.proto", "inside.proto"] {
            assert_eq!(prepare_with(import), None, "{import}");
        }
        let absolute = dir.join("c.proto").display().to_string();
        for import in [
            "../../c.proto",
            "outside.proto",
            "vendor/c.proto",
            absolute.as_str(),
        ] {
            let err = prepare_with(import).unwrap();
            assert!(
                err.contains(import) && err.contains("leads outside"),
                "{import}: {err}"
            );
        }
        let err = prepare_with("nope.proto").unwrap();
        assert!(
            err.contains("nope.proto") && err.contains("not found"),
            "{err}"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
