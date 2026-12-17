//! Running a contract's WebSocket exchange.
//!
//! [`prepare`] is pure: it fills variables and refuses what cannot be run.
//! [`run`] connects, sends each message, then listens for the window.

use crate::http::{
    append_query, build_headers, contract_timeout, count_message, parse_url, ready_url,
    substitute_json,
};
use crate::json::{DEFAULT_WS_TIMEOUT_MS, JsonContent, WsContent};
use crate::vars::{Vars, substitute};
use serde_json::Value;
use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::error::ProtocolError;
use tungstenite::http::{HeaderName, HeaderValue};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message};

/// A WebSocket request ready to run.
#[derive(Debug, Clone)]
pub struct PreparedWs {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub messages: Vec<(String, WsContent)>,
    pub listen: Duration,
}

/// One frame of the exchange, in the order it happened.
#[derive(Debug, Clone)]
pub struct Frame {
    pub sent: bool,
    /// The message name for a sent frame, empty for a received one.
    pub name: String,
    pub data: FrameData,
    /// Time since the connection was opened.
    pub at: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FrameData {
    Text(String),
    Json(Value),
    Binary(Vec<u8>),
}

/// What happened: the handshake status and headers, every frame, and
/// whether the server closed the connection before the window ended.
#[derive(Debug, Clone)]
pub struct Session {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub frames: Vec<Frame>,
    pub closed: bool,
    pub elapsed: Duration,
}

/// Builds the exchange for `contract` with `vars`. Refuses a contract without
/// `websocket`, an unfilled `{name}` path param, a URL that is not
/// `ws://` or `wss://`, and a `timeout_ms` of more than `u32::MAX` seconds.
pub fn prepare(contract: &JsonContent, vars: &Vars) -> Result<PreparedWs, String> {
    let ws = contract
        .websocket
        .as_ref()
        .ok_or("The contract has no `websocket` body")?;
    let mut url = ready_url(contract, vars)?;
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("ws://") && !lower.starts_with("wss://") {
        return Err(format!(
            "The URL must start with ws:// or wss:// after filling variables: {}",
            contract.url
        ));
    }
    append_query(&mut url, contract, vars);
    // A request target needs a path before the query: `ws://host?a=1` is not valid.
    let auth = url.find("://").map_or(0, |i| i + 3);
    if url[auth..]
        .find(['/', '?'])
        .is_some_and(|i| url.as_bytes()[auth + i] == b'?')
    {
        url.insert(auth + url[auth..].find('?').unwrap_or(0), '/');
    }
    let messages = ws
        .messages
        .iter()
        .map(|m| {
            let content = match &m.content {
                WsContent::Json(v) => WsContent::Json(substitute_json(v, vars)),
                WsContent::Text(t) => WsContent::Text(substitute(t, vars).0),
            };
            (m.name.clone(), content)
        })
        .collect();
    let prepared = PreparedWs {
        url,
        headers: build_headers(contract, vars, ""),
        messages,
        listen: contract_timeout(ws.timeout_ms, DEFAULT_WS_TIMEOUT_MS)?,
    };
    parse_url(&prepared.url).map_err(|why| format!("{why}: {}", contract.url))?;
    handshake(&prepared)?;
    Ok(prepared)
}

/// The client request for `prepared`, refusing a URL or a header that cannot
/// be sent. The errors never quote a header value.
fn handshake(prepared: &PreparedWs) -> Result<tungstenite::handshake::client::Request, String> {
    parse_url(&prepared.url)?;
    let mut request = prepared
        .url
        .as_str()
        .into_client_request()
        .map_err(|e| format!("Invalid WebSocket URL: {e}"))?;
    for (name, value) in &prepared.headers {
        request.headers_mut().insert(
            HeaderName::from_bytes(name.as_bytes())
                .map_err(|e| format!("Invalid header name {name}: {e}"))?,
            HeaderValue::from_str(value).map_err(|e| format!("Invalid value for {name}: {e}"))?,
        );
    }
    Ok(request)
}

/// Connects to the first of `addrs` that answers, in order. Each attempt gets
/// an equal share of the time left, so an address that never answers leaves
/// time for the ones after it.
fn connect(addrs: &[SocketAddr], timeout: Duration) -> std::io::Result<TcpStream> {
    let start = Instant::now();
    let mut last = std::io::Error::new(ErrorKind::NotFound, "the host has no address");
    for (i, addr) in addrs.iter().enumerate() {
        let left = timeout.saturating_sub(start.elapsed());
        match TcpStream::connect_timeout(addr, left / (addrs.len() - i) as u32) {
            Ok(tcp) => return Ok(tcp),
            Err(err) => last = err,
        }
    }
    Err(last)
}

/// Connects, sends every message as a text frame, then records frames until
/// the window ends, a read times out or the server closes. A timeout ending
/// the window is not an error, but replies past the limit are.
pub fn run(prepared: &PreparedWs, connect_timeout: Duration) -> Result<Session, String> {
    let start = Instant::now();
    let request = handshake(prepared)?;
    let uri = request.uri();
    let host = uri.host().ok_or("The URL has no host")?;
    let port = uri
        .port_u16()
        .unwrap_or(if uri.scheme_str() == Some("wss") {
            443
        } else {
            80
        });
    // An IPv6 host is written in brackets in a URL and without them here.
    let addrs: Vec<SocketAddr> = (host.trim_matches(['[', ']']), port)
        .to_socket_addrs()
        .map_err(|e| format!("Cannot resolve {host}: {e}"))?
        .collect();
    let tcp = connect(&addrs, connect_timeout)
        .map_err(|e| format!("Cannot connect to {host}:{port}: {e}"))?;
    // The handshake must not hang on a server that accepts and stays silent.
    tcp.set_read_timeout(Some(connect_timeout)).ok();
    let (mut socket, response) = tungstenite::client_tls_with_config(request, tcp, None, None)
        .map_err(|e| format!("WebSocket handshake failed: {e}"))?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.to_string(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();

    let mut frames = Vec::new();
    for (name, content) in &prepared.messages {
        let (text, data) = match content {
            WsContent::Json(v) => (v.to_string(), FrameData::Json(v.clone())),
            WsContent::Text(t) => (t.clone(), FrameData::Text(t.clone())),
        };
        socket
            .send(Message::text(text))
            .map_err(|e| format!("Failed to send a message: {e}"))?;
        frames.push(Frame {
            sent: true,
            name: name.clone(),
            data,
            at: start.elapsed(),
        });
    }

    let deadline = Instant::now() + prepared.listen;
    let mut closed = false;
    let mut received = 0;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        // Set on the stream the socket reads from. A timeout set through a
        // cloned handle did not take effect on the Windows CI runner.
        match socket.get_ref() {
            MaybeTlsStream::Plain(t) => t.set_read_timeout(Some(left)),
            MaybeTlsStream::Rustls(t) => t.sock.set_read_timeout(Some(left)),
            // Only plain and rustls streams are built, see the features in Cargo.toml.
            _ => Ok(()),
        }
        .ok();
        let data = match socket.read() {
            Ok(Message::Text(t)) => FrameData::Text(t.to_string()),
            Ok(Message::Binary(b)) => FrameData::Binary(b.to_vec()),
            Ok(Message::Close(_))
            | Err(
                Error::ConnectionClosed
                | Error::AlreadyClosed
                | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
            ) => {
                closed = true;
                break;
            }
            Ok(_) => continue,
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                break;
            }
            Err(Error::Io(e)) if e.kind() == ErrorKind::UnexpectedEof => {
                closed = true;
                break;
            }
            Err(e) => return Err(format!("WebSocket read failed: {e}")),
        };
        let size = match &data {
            FrameData::Text(t) => t.len(),
            FrameData::Binary(b) => b.len(),
            FrameData::Json(_) => 0,
        };
        count_message(&mut received, size)?;
        frames.push(Frame {
            sent: false,
            name: String::new(),
            data,
            at: start.elapsed(),
        });
    }
    Ok(Session {
        status,
        headers,
        frames,
        closed,
        elapsed: start.elapsed(),
    })
}

/// Fills `contract` with `vars` and runs it.
pub fn send(
    contract: &JsonContent,
    vars: &Vars,
    connect_timeout: Duration,
) -> Result<Session, String> {
    run(&prepare(contract, vars)?, connect_timeout)
}

impl Session {
    /// One line per frame, `> name: data` for sent and `< data` for received,
    /// then a last line saying how the session ended.
    pub fn transcript(&self) -> String {
        let mut out = String::new();
        for f in &self.frames {
            let body = match &f.data {
                FrameData::Text(t) => t.clone(),
                FrameData::Json(v) => v.to_string(),
                FrameData::Binary(b) => format!("[binary {} bytes]", b.len()),
            };
            if f.sent {
                out.push_str(&format!("> {}: {body}\n", f.name));
            } else {
                out.push_str(&format!("< {body}\n"));
            }
        }
        if self.closed {
            out.push_str("closed by server");
        } else {
            out.push_str(&format!("listened for {} ms", self.elapsed.as_millis()));
        }
        out
    }
}

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod tests {
    use super::*;
    use crate::http;
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};
    use std::thread::JoinHandle;
    use tungstenite::WebSocket;

    type Sock = WebSocket<TcpStream>;

    /// Accepts one client, hands back its handshake request head and runs
    /// `f` on the socket.
    fn serve(
        f: impl FnOnce(&mut Sock) + Send + 'static,
    ) -> (String, Receiver<String>, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = channel();
        let h = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept_hdr(
                stream,
                |req: &tungstenite::handshake::server::Request,
                 resp: tungstenite::handshake::server::Response| {
                    let head = format!("{} {:?}", req.uri(), req.headers());
                    tx.send(head).unwrap();
                    Ok(resp)
                },
            )
            .unwrap();
            f(&mut ws);
        });
        (format!("ws://{addr}"), rx, h)
    }

    fn echo(ws: &mut Sock) {
        while let Ok(m) = ws.read() {
            if m.is_text() {
                ws.send(m).unwrap();
            } else if m.is_close() {
                break;
            }
        }
    }

    fn contract(url: &str, extra: &str) -> JsonContent {
        serde_json::from_str(&format!(
            r#"{{ "name": "w", "description": "", "method": "GET", "url": "{url}",
            "query": [{{"name":"q","value":"$v"}}], "headers": [{{"name":"X-T","value":"{{{{v}}}}"}}],
            "websocket": {{ {extra} }}, "responses": [] }}"#
        ))
        .unwrap()
    }

    fn vars() -> Vars {
        [("v".to_string(), "val".to_string())].into()
    }

    #[test]
    fn replies_past_the_limit_are_an_error() {
        let (url, _rx, h) = serve(|ws| {
            for _ in 0..60 {
                if ws
                    .send(Message::Binary(vec![0u8; 1024 * 1024].into()))
                    .is_err()
                {
                    break;
                }
            }
        });
        let c = contract(&url, r#""messages": [], "timeout_ms": 30000"#);
        let err = send(&c, &vars(), Duration::from_secs(2)).unwrap_err();
        assert!(err.contains("50 MiB"), "{err}");
        h.join().ok();
    }

    #[test]
    fn an_invalid_url_error_ends_with_the_contract_url() {
        let c = contract("ws://{{h}}/x", "");
        let err = prepare(&c, &vars()).unwrap_err();
        assert!(err.ends_with(": ws://{{h}}/x"), "{err}");
    }

    const MSGS: &str = r#""messages": [
        {"name":"a","type":"json","content":{"k":"$v"}},
        {"name":"b","type":"text","content":"hi {{v}}"}], "timeout_ms": 300"#;

    #[test]
    fn echo_session_and_variable_fill() {
        let (url, rx, h) = serve(echo);
        let c = contract(&url, MSGS);
        let s = send(&c, &vars(), Duration::from_secs(2)).unwrap();
        let head = rx.recv().unwrap();
        assert!(head.contains("q=val"), "{head}");
        assert!(head.contains("val"), "{head}");
        assert_eq!(s.status, 101);
        let got: Vec<(bool, FrameData)> =
            s.frames.iter().map(|f| (f.sent, f.data.clone())).collect();
        let j = serde_json::json!({"k":"val"});
        assert_eq!(got[0], (true, FrameData::Json(j)));
        assert_eq!(got[1], (true, FrameData::Text("hi val".into())));
        assert_eq!(got[2], (false, FrameData::Text("{\"k\":\"val\"}".into())));
        assert_eq!(got[3], (false, FrameData::Text("hi val".into())));
        assert!(!s.closed);
        let t = s.transcript();
        assert!(
            t.starts_with("> a: {\"k\":\"val\"}\n> b: hi val\n< {"),
            "{t}"
        );
        assert!(t.contains("\n< hi val\n"));
        assert!(t.contains("listened for"));
        drop(s);
        h.join().ok();
    }

    #[test]
    fn header_is_filled() {
        let (url, rx, h) = serve(|_| {});
        let c = contract(&url, r#""messages": [], "timeout_ms": 50"#);
        send(&c, &vars(), Duration::from_secs(2)).unwrap();
        assert!(rx.recv().unwrap().contains("\"x-t\": \"val\""));
        h.join().ok();
    }

    #[test]
    fn server_close_sets_closed() {
        let (url, _rx, h) = serve(|ws| {
            ws.close(None).ok();
            ws.flush().ok();
        });
        let c = contract(&url, r#""messages": [], "timeout_ms": 3000"#);
        let s = send(&c, &vars(), Duration::from_secs(2)).unwrap();
        assert!(s.closed);
        assert!(s.transcript().ends_with("closed by server"));
        h.join().ok();
    }

    #[test]
    fn silent_server_ends_after_window() {
        let (url, _rx, h) = serve(|ws| {
            std::thread::sleep(Duration::from_millis(600));
            ws.close(None).ok();
        });
        let c = contract(&url, r#""messages": [], "timeout_ms": 100"#);
        let s = send(&c, &vars(), Duration::from_secs(2)).unwrap();
        assert!(!s.closed);
        assert!(s.elapsed >= Duration::from_millis(100));
        assert!(s.elapsed < Duration::from_millis(1000));
        h.join().ok();
    }

    #[test]
    fn a_closed_address_is_skipped() {
        let closed = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let open = TcpListener::bind("127.0.0.1:0").unwrap();
        let open_addr = open.local_addr().unwrap();
        let tcp = connect(&[closed, open_addr], Duration::from_secs(2)).unwrap();
        assert_eq!(tcp.peer_addr().unwrap(), open_addr);
        assert!(connect(&[closed], Duration::from_secs(2)).is_err());
        assert!(connect(&[], Duration::from_secs(2)).is_err());
    }

    #[test]
    fn a_silent_address_leaves_time_for_the_next() {
        let open = TcpListener::bind("127.0.0.1:0").unwrap();
        let open_addr = open.local_addr().unwrap();
        let silent = "192.0.2.1:9".parse().unwrap();
        assert!(connect(&[silent, open_addr], Duration::from_secs(1)).is_ok());
    }

    #[test]
    fn an_ipv6_address_in_brackets_connects() {
        let Ok(listener) = TcpListener::bind("[::1]:0") else {
            return;
        };
        let port = listener.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            tungstenite::accept(stream).unwrap();
        });
        let c = contract(
            &format!("ws://[::1]:{port}"),
            r#""messages": [], "timeout_ms": 50"#,
        );
        let s = send(&c, &vars(), Duration::from_secs(2)).unwrap();
        assert_eq!(s.status, 101);
        h.join().ok();
    }

    #[test]
    fn schemes_are_checked() {
        let c = contract("http://localhost/x", "");
        assert!(
            prepare(&c, &vars())
                .unwrap_err()
                .contains("ws:// or wss://")
        );
        let mut plain = contract("ws://localhost/x", "");
        plain.websocket = None;
        assert!(prepare(&plain, &vars()).is_err());
        assert!(
            http::prepare(&plain, &vars(), std::path::Path::new("."))
                .unwrap_err()
                .contains("http:// or https://")
        );
    }
}
