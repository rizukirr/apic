//! Sending a contract's request on a background thread, so the window keeps
//! drawing while the server answers. No egui: the caller polls the channel.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use apic_core::http::{self, Reply};
use apic_core::json::JsonContent;
use apic_core::vars::Vars;
use apic_core::ws::{self, Session};

/// How long a send may take, from connecting to the end of the body.
const TIMEOUT: Duration = Duration::from_secs(30);

/// Sends `contract` filled from `vars` on a new thread, giving up after 30 s.
///
/// # Arguments
///
/// * `contract` - the request to send
/// * `vars` - the variable values to fill it with
/// * `project_root` - the directory file parts resolve under
///
/// # Returns
///
/// The channel the reply or the error arrives on, once. Dropping it discards
/// the result when it arrives.
pub(crate) fn start(
    contract: JsonContent,
    vars: Vars,
    project_root: PathBuf,
) -> Receiver<Result<Reply, String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let result = if contract.grpc.is_some() {
            apic_core::grpc::call(&contract, &vars, &project_root, TIMEOUT).map(|c| c.to_reply())
        } else if contract.websocket.is_some() {
            ws::send(&contract, &vars, TIMEOUT).map(session_reply)
        } else {
            http::send(&contract, &vars, &project_root, TIMEOUT)
        };
        // A cancelled send dropped the receiver, so nobody is left to tell.
        let _ = tx.send(result);
    });
    rx
}

/// Shows a WebSocket session as a reply: the handshake as the status line and
/// headers, the transcript as a text body.
fn session_reply(s: Session) -> Reply {
    let mut headers = s.headers.clone();
    headers.push(("content-type".into(), "text/plain; charset=utf-8".into()));
    Reply {
        status: s.status,
        reason: "Switching Protocols".into(),
        headers,
        body: s.transcript().into_bytes(),
        elapsed: s.elapsed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::test_support::{serve_once, tempdir};

    #[test]
    fn start_delivers_the_reply_on_its_channel() {
        let (url, _request) = serve_once("HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        let contract = apic_core::json::json_get(
            &format!(
                r#"{{ "name": "x", "method": "GET", "url": "{url}/ping", "headers": [], "responses": [] }}"#
            ),
            None,
        )
        .expect("contract parses");

        let rx = start(contract, Vars::new(), tempdir());

        let reply = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the job answers")
            .expect("the send succeeds");
        assert_eq!(reply.status, 204);
    }

    #[test]
    fn a_grpc_contract_replies_with_the_message_json() {
        let root = tempdir();
        let proto = root.join("echo.proto");
        std::fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../tests/fixtures/grpc/echo.proto"
            ),
            &proto,
        )
        .unwrap();
        let url = apic_core::grpc::testing::serve(&proto);
        let contract = apic_core::json::json_get(
            &format!(
                r#"{{ "name": "x", "method": "POST", "url": "{url}", "headers": [], "grpc": {{ "proto": "echo.proto", "service": "echo.v1.Echo", "rpc": "Say", "messages": [{{ "text": "hi" }}], "timeout_ms": 2000 }}, "responses": [] }}"#
            ),
            None,
        )
        .expect("contract parses");

        let rx = start(contract, Vars::new(), root);

        let reply = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the job answers")
            .expect("the send succeeds");
        assert_eq!(reply.status, 0);
        let body = String::from_utf8(reply.body).unwrap();
        assert!(body.contains(r#""text": "hi""#), "{body}");
    }

    #[test]
    fn a_websocket_contract_replies_with_the_transcript() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut sock = tungstenite::accept(stream).unwrap();
            while let Ok(m) = sock.read() {
                if m.is_text() && sock.send(m).is_err() {
                    break;
                }
            }
        });
        let contract = apic_core::json::json_get(
            &format!(
                r#"{{ "name": "x", "method": "GET", "url": "ws://127.0.0.1:{port}", "headers": [], "websocket": {{ "messages": [{{ "name": "hi", "type": "text", "content": "ping" }}], "timeout_ms": 500 }}, "responses": [] }}"#
            ),
            None,
        )
        .expect("contract parses");

        let rx = start(contract, Vars::new(), tempdir());

        let reply = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the job answers")
            .expect("the send succeeds");
        assert_eq!(reply.status, 101);
        let body = String::from_utf8(reply.body).unwrap();
        assert!(body.contains("> hi: ping"), "{body}");
        assert!(body.contains("< ping"), "{body}");
    }
}
