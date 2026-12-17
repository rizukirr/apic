# harden-sending: Implementation Plan

**Spec:** docs/specs/2026-12-17-harden-sending-design.md
**Goal:** A send never hands a contract's headers to another server, never holds an unlimited reply, never prints a filled gRPC URL, reaches a WebSocket server on any address of its host, and never panics on a timeout.
**Architecture:** `http::execute` follows redirects itself with `ureq` set to follow none, so headers can be dropped between two hops. `http.rs` holds the reply limit and the contract timeout check that `ws.rs` and `grpc.rs` share. `ws.rs` walks the resolved addresses, and `--timeout` is a `u32`.

## Global constraints
- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose or docs.
- Commit by path, never `git add -A`. No Co-Authored-By or other attribution line in a commit message.
- A test server reads the whole request before it replies, including the final chunk of a chunked body.

### Task 1: a redirect to another origin carries no contract header → verify: `cargo test -p apic-core redirect` exits 0 with at least 6 tests passing, `git grep -n 'max_redirects(0)' apic-core/src/http.rs` finds at least 1 match, and `cargo test --workspace` exits 0

**Blocked by:** none

**Files:**
- Modify: `apic-core/src/http.rs`
- Modify: `SENDING.md`

- [x] Step 1: In `apic-core/src/http.rs`, add below `BODY_LIMIT`:

```rust
/// The most redirects followed for one send.
const MAX_REDIRECTS: u32 = 5;
```

- [x] Step 2: Add above `execute`, importing `ureq::http::Method` and `ureq::http::header` (the crate's own `Method` is not imported in this file):

```rust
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
    let upgrade = (from.0.as_str(), from.1) == ("http", 80) && (to.0.as_str(), to.1) == ("https", 443);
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
    parse_url(&target).map_err(|_| "The redirect has a Location that is not valid".to_string())
}

/// Turns `head` into the request for the next hop of a redirect with `status`
/// to `location`. The contract's credentials never follow a redirect, and
/// none of its headers leave its origin.
fn redirect(head: &mut Request<()>, status: u16, location: &[u8]) -> Result<(), String> {
    let keeps_method = matches!(status, 307 | 308);
    if keeps_method && matches!(head.method().as_str(), "POST" | "PUT" | "PATCH" | "DELETE") {
        return Err(ureq::Error::RedirectFailed.to_string());
    }
    let next = redirect_target(head.uri(), &String::from_utf8_lossy(location))?;
    if !same_origin(head.uri(), &next) {
        head.headers_mut().clear();
    }
    for name in [header::AUTHORIZATION, header::COOKIE, header::CONTENT_LENGTH] {
        head.headers_mut().remove(name);
    }
    if !keeps_method && !matches!(*head.method(), Method::GET | Method::HEAD) {
        *head.method_mut() = Method::GET;
    }
    *head.uri_mut() = next;
    Ok(())
}
```

- [x] Step 3: Replace the part of `execute` before `let status = response.status();`, and its doc comment, with:

```rust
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
        let response = match body.take() {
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
    };
```

- [x] Step 4: In the `tests` module, change `serve_once` to bind a listener and call a new `serve_on`, which keeps the present request-reading loop and serves one connection per reply:

```rust
    fn bind() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        (listener, url)
    }

    /// Serves one connection per reply on `listener` and hands back each raw
    /// request.
    fn serve_on(listener: TcpListener, replies: Vec<String>) -> Receiver<Vec<u8>> { /* the loop of serve_once, once per reply */ }

    fn serve_once(reply: &'static str) -> (String, Receiver<Vec<u8>>) {
        let (listener, url) = bind();
        (url, serve_on(listener, vec![reply.to_string()]))
    }

    fn moved(status: &str, location: &str) -> String {
        format!("HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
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
```

- [x] Step 5: Add these tests, each with `redirect` in its name:
  - `a_redirect_to_another_origin_sends_no_contract_header`: server A replies `moved("302 Found", "<B>/x")`, B replies `DONE`. The first request holds `s3cret`. The request B got starts with `GET /x `, and lowercased holds neither `s3cret`, `x-api-key` nor `x-mine`.
  - `a_redirect_chain_back_to_the_first_origin_sends_no_contract_header`: bind A and B first. A replies `moved("302 Found", "<B>/b")` then `DONE`, B replies `moved("302 Found", "<A>/back")`. The second request A got starts with `GET /back ` and holds no `s3cret`.
  - `a_redirect_within_the_origin_keeps_headers_but_no_credentials`: one server replies `moved("302 Found", "/next")` then `DONE`. The second request starts with `GET /next `, holds `x-api-key: s3cret` and `x-mine`, and holds neither `authorization` nor `cookie`.
  - `a_redirected_post_becomes_a_get_without_a_body`: for each of 301, 302 and 303, `send_keyed("POST", .., Some("payload"))` to one server. The second request starts with `GET ` and does not hold `payload`.
  - `a_307_redirect_of_a_post_is_an_error`: for 307 and 308, the result is an error holding `redirect failed`. A 307 for `HEAD` is followed as `HEAD`.
  - `the_sixth_redirect_is_an_error`: six replies of `moved("302 Found", "/again")` give an error holding `too many redirects`, and five followed by `DONE` give status 200.
  - `the_timeout_covers_every_redirect`: a listener thread that answers each connection after 150 ms with `moved("302 Found", "/again")`, reading the request first. `execute` with a timeout of 400 ms is an error holding `timeout`, and it returns in under 2 seconds.
  - `a_redirect_status_without_a_location_is_a_reply`: a 302 and a 304 with no `Location` come back with their status.
  - `same_origin_redirects_compare_scheme_host_and_port`: true for `http://h/a` with `http://H:80/b`, and for `http://h/` with `https://h/`. False for `http://h/` with `http://h:81/`, `http://h:8080/` with `https://h/`, `https://h/` with `http://h/`, `http://h/` with `http://x.h/`, `http://h/` with `ftp://h/`.
  - `redirect_targets_resolve_against_the_base`: with base `http://h:8/a/b?q=1`, this table: `http://o/x` gives `http://o/x`, `//o/x` gives `http://o/x`, `/x?y=1` gives `http://h:8/x?y=1`, `c/d` gives `http://h:8/a/c/d`, `../c` gives `http://h:8/c`, `../../../c` gives `http://h:8/c`, `.` gives `http://h:8/a/`, `?z=../2` gives `http://h:8/a/b?z=../2`, `#top` gives `http://h:8/a/b?q=1`, and `c#top` gives `http://h:8/a/c`. `http://h:99999/` and `/a b` are errors.
- [x] Step 6: In `SENDING.md`, replace the sentence `A redirect drops the `Authorization` header.` with: `A redirect never carries the `Authorization` and `Cookie` headers. A redirect to another host, port or scheme carries none of the contract's headers, and they stay off for the rest of the chain. Moving from `http` to `https` on the same host with the default ports counts as the same place.`
- [x] Step 7: Run `cargo fmt --all`, `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.
- [x] Step 8: Commit the files by path with the message `fix(core): send no contract header on a redirect to another origin`.

### Task 2: WebSocket and gRPC replies have a total limit and gRPC URL errors show no value → verify: `cargo test -p apic-core limit` exits 0 with at least 4 tests passing, `cargo test -p apic-core a_wrong_scheme_error_shows_the_contract_url` exits 0 with at least 1 test passing, and `cargo test --workspace` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-core/src/http.rs`
- Modify: `apic-core/src/ws.rs`
- Modify: `apic-core/src/grpc.rs`
- Modify: `SENDING.md`

- [x] Step 1: In `http.rs`, make `BODY_LIMIT` `pub(crate)` with the doc `/// The largest response body, or total of streamed replies, read into memory.` and add:

```rust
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
```

- [x] Step 2: In `ws::run`, declare `let mut received = 0;` before the listening loop and, between reading `data` and pushing the frame, add:

```rust
        let size = match &data {
            FrameData::Text(t) => t.len(),
            FrameData::Binary(b) => b.len(),
            FrameData::Json(_) => 0,
        };
        count_message(&mut received, size)?;
```

Received frames are only text or binary. Say in the doc comment of `run` that replies past the limit are an error.

- [x] Step 3: In `grpc.rs`, `unframe` declares `let mut total = 0;` and calls `count_message(&mut total, len)?;` before it copies a message. In `exchange`, before `buf.extend_from_slice(&chunk);` add:

```rust
        if (buf.len() + chunk.len()) as u64 > BODY_LIMIT {
            return Err(over_limit());
        }
```

- [x] Step 4: In `grpc::endpoint`, end the scheme error with `contract.url` in place of `{url}`:

```rust
        return Err(format!(
            "The URL must start with grpc://, grpcs://, http:// or https:// after filling variables: {}",
            contract.url
        ));
```

- [x] Step 5: Add the tests.
  - `http.rs`, `empty_messages_reach_the_reply_limit`: calling `count_message` with 0 bytes returns an error after at most `BODY_LIMIT / MESSAGE_COST + 1` calls, and the first call is `Ok`.
  - `ws.rs`, `replies_past_the_limit_are_an_error`: a `serve` closure sends 1 MiB binary messages, 60 at most, and stops at the first send error. The contract has no messages and a `timeout_ms` of 30000. The error holds `50 MiB`.
  - `grpc.rs`, `replies_past_the_limit_are_an_error`: a `Repeat` call with a 1 MiB `text`, `n` of 60 and a `timeout_ms` of 30000. The error holds `50 MiB`.
  - `grpc.rs`, `empty_replies_reach_the_limit`: `unframe` on five zero bytes repeated 204801 times (50 MiB divided by 256, plus one) is an error holding `50 MiB`, and on five zero bytes repeated 3 times is `Ok`.
  - `grpc.rs`, `a_wrong_scheme_error_shows_the_contract_url`: for the contract URL `{{tok}}://h:1/$tok` with `tok` = `s3cret`, both `prepare` and `crate::http::preview` fail with an error that ends with the contract URL and does not hold `s3cret`.
- [x] Step 6: In `SENDING.md`, add to the paragraph after the WebSocket example that describes the transcript, and to the `--timeout` paragraph of the gRPC section, the sentence: `Replies larger than 50 MiB in total stop the send with exit code 4, where each message counts 256 bytes more than its content.`
- [x] Step 7: Run `cargo fmt --all`, `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.
- [x] Step 8: Commit the files by path with the message `fix(core): limit streamed replies and keep values out of gRPC URL errors`.

### Task 3: a WebSocket send tries every address of its host → verify: `cargo test -p apic-core address` exits 0 with at least 3 tests passing, and `cargo test --workspace` exits 0

**Blocked by:** Task 2

**Files:**
- Modify: `apic-core/src/ws.rs`

- [x] Step 1: Add above `run`, importing `std::net::SocketAddr`:

```rust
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
```

- [x] Step 2: In `run`, replace the `addr` and `tcp` bindings with:

```rust
    // An IPv6 host is written in brackets in a URL and without them here.
    let addrs: Vec<SocketAddr> = (host.trim_matches(['[', ']']), port)
        .to_socket_addrs()
        .map_err(|e| format!("Cannot resolve {host}: {e}"))?
        .collect();
    let tcp =
        connect(&addrs, connect_timeout).map_err(|e| format!("Cannot connect to {host}:{port}: {e}"))?;
```

- [x] Step 3: Add the tests.
  - `a_closed_address_is_skipped`: bind a listener and drop it for a closed address, bind another and keep it. `connect(&[closed, open], 2 s)` is `Ok` with `peer_addr` equal to the open one. `connect(&[closed], 2 s)` and `connect(&[], 2 s)` are errors.
  - `a_silent_address_leaves_time_for_the_next`: `connect(&["192.0.2.1:9".parse().unwrap(), open], 1 s)` is `Ok`. 192.0.2.0/24 is reserved for documentation, so it never answers.
  - `an_ipv6_address_in_brackets_connects`: bind `[::1]:0` and return early from the test when that fails, since a machine may have no IPv6. Serve one handshake with `tungstenite::accept` on it, and `send` a contract for `ws://[::1]:<port>` with no messages and a `timeout_ms` of 50. The status is 101.
- [x] Step 4: Run `cargo fmt --all`, `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.
- [x] Step 5: Commit `apic-core/src/ws.rs` with the message `fix(core): try every address of a WebSocket host`.

### Task 4: a timeout that overflows is refused → verify: `cargo test --workspace oversized_timeout` exits 0 with at least 3 tests passing, `git grep -n 'timeout: u64' src` finds no match, and `cargo test --workspace` exits 0

**Blocked by:** Task 3

**Files:**
- Modify: `src/cli.rs`
- Modify: `src/send.rs`
- Modify: `src/check.rs`
- Modify: `apic-core/src/http.rs`
- Modify: `apic-core/src/ws.rs`
- Modify: `apic-core/src/grpc.rs`
- Modify: `tests/cli.rs`
- Modify: `SENDING.md`
- Modify: `CONTRACT.md`

- [ ] Step 1: Change `timeout: u64` to `timeout: u32` in `src/cli.rs` for `Send` and `Check`, in `SendArgs` and in `CheckArgs`. Every `Duration::from_secs(args.timeout)` becomes `Duration::from_secs(args.timeout.into())`. clap then refuses a larger number as a usage error.
- [ ] Step 2: In `apic-core/src/http.rs` add:

```rust
/// A contract's `timeout_ms`, or `default` milliseconds without one. Refuses
/// more than `u32::MAX` seconds, the most `--timeout` takes, which a deadline
/// can always hold.
pub(crate) fn contract_timeout(timeout_ms: Option<u64>, default: u64) -> Result<Duration, String> {
    let timeout = Duration::from_millis(timeout_ms.unwrap_or(default));
    if timeout.as_secs() > u64::from(u32::MAX) {
        return Err(format!("`timeout_ms` is too large: {}", timeout.as_millis()));
    }
    Ok(timeout)
}
```

- [ ] Step 3: `ws::prepare` sets `listen: contract_timeout(ws.timeout_ms, DEFAULT_WS_TIMEOUT_MS)?`. `grpc::prepare` computes `let timeout = contract_timeout(grpc.timeout_ms, DEFAULT_GRPC_TIMEOUT_MS)?;` right after `endpoint` and uses it. In `http::preview`, the gRPC branch becomes `else if let Some(grpc) = &contract.grpc` and calls `contract_timeout(grpc.timeout_ms, DEFAULT_GRPC_TIMEOUT_MS)?;` after `endpoint`. Update the doc comments of both `prepare` functions and the comment in `preview` to name the timeout check.
- [ ] Step 4: Add the tests.
  - `http.rs`, `an_oversized_timeout_is_refused`: `contract_timeout(None, 5000)` is 5 seconds, `Some(4294967295999)` is `Ok`, and `Some(4294967296000)` and `Some(u64::MAX)` are errors holding `timeout_ms`.
  - `tests/cli.rs`, `an_oversized_timeout_flag_is_a_usage_error`: in a project from `json_send_project` with the URL `http://127.0.0.1:1`, for `send` and for `check`, `-f ping --timeout 18446744073709551615 --json` exits 1 with the error kind `usage`. `send -f ping --timeout 4294967295` exits 4, which shows that the largest value runs.
  - `tests/cli.rs`, `an_oversized_timeout_in_a_contract_exits_1`: take `ws_project` with `ws://127.0.0.1:1` and replace `"timeout_ms": 300` in the written file with `"timeout_ms": 18446744073709551615`. Take `grpc_project` with `grpc://127.0.0.1:1` and replace `"rpc": "Say",` with `"rpc": "Say", "timeout_ms": 18446744073709551615,`. For both, `send`, with and without `--dry-run`, exits 1 with `timeout_ms` on stderr.
- [ ] Step 5: In `SENDING.md`, end the sentence `The timeout is 30 seconds, changed with `--timeout <secs>`.` with `, 4294967295 at most` before the full stop. In `CONTRACT.md`, add `The most is 4294967295999.` to both `timeout_ms` rows.
- [ ] Step 6: Run `cargo fmt --all`, `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Step 7: Commit the files by path with the message `fix: refuse a timeout that overflows`.
