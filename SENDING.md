# Sending requests

`apic send` fires the request a contract describes and prints the real response. Values that change between servers or people, such as the base URL or an access token, live in environments and fill the contract's variables at send time.

The desktop GUI can send too, see the Sending section of [GUI.md](GUI.md#sending).

## Your first request

```bash
mkdir -p .apic/env
cat > .apic/env/dev.toml <<'EOF'
baseUrl = "https://api.dev.example.com"
EOF
cat > .apic/env/dev.local.toml <<'EOF'
access_token = "paste-your-token-here"
EOF

apic send -f auth/login --env dev
```

With a contract whose URL is `$baseUrl/auth/login` and a header `Authorization: Bearer $access_token`, this sends `POST https://api.dev.example.com/auth/login` with your token, prints the response body on stdout, and prints a line such as `HTTP 200 OK · 143 ms` on stderr.

To try it without a server of your own, this repository has a `demo` environment and contracts in `example/demo/` that call the public mock APIs dummyjson.com and httpbin.org. From the repository root, run `apic send -f demo/login --env demo`, then put the returned `accessToken` in `.apic/env/demo.local.toml` as `access_token = "..."` to make `demo/me` work. `demo/get_product` needs `--var id=1`, and `demo/echo_upload` sends a multipart file.

## Variables

Any string in a contract's URL, query, headers or body can hold variables.

| You write | It becomes |
|-----------|------------|
| `$name` | the value of `name` |
| `${name}` | the value of `name`, for when text follows directly, as in `${version}beta` |
| `{{name}}` | the value of `name`, the form Postman uses |
| `{name}` in the URL | the value of `name`, for path params such as `/users/{id}`, percent-encoded, so `a/b` is sent as `a%2Fb` |
| `$$` | a literal `$` |

A name starts with a letter or `_` and continues with letters, digits and `_`. Only names that have a value are replaced. Everything else stays exactly as written, so `$set`, `$5` or a lone `$` in a JSON example is never touched. When the URL or a header uses a name with no value, `apic send` prints a warning and sends the text as written.

A path param name may also hold `-` and `.`, as in `{user-id}`. In an environment file a name with a dot needs quotes: `"user.id" = "7"`. A path param in the host, such as `https://{host}/users`, is not encoded, and neither is `$name`, which is the form to use for a value that holds several path segments.

In a JSON body, variables are filled inside string values. Keys, numbers and booleans are sent as they are.

## Environments

An environment is a name, such as `dev` or `staging`, backed by up to two TOML files in `.apic/env/`:

| File | Purpose | In git |
|------|---------|--------|
| `<name>.toml` | values the team shares, such as base URLs and client IDs | committed |
| `<name>.local.toml` | your own values, such as tokens and passwords | ignored |

Both files are flat lists of `name = "value"` lines, and every value is a string. When the same name is in both files, the local one wins. An environment exists as soon as either file exists, so a local-only environment is fine.

apic keeps the line `env/*.local.toml` in `.apic/.gitignore`. `apic init` writes it, and every `apic send` adds it again if it went missing, so a local file stays out of commits. It also adds the line again when a later line that starts with `!` could undo it. Git does not read a symlinked `.gitignore`, so apic stops with an error when it finds one. Check with `git status` before your first commit anyway if your repository has unusual ignore rules.

```toml
# .apic/env/staging.toml
baseUrl = "https://api.staging.example.com"
app_id = "apic-staging"
```

```toml
# .apic/env/staging.local.toml
access_token = "eyJhbGciOi..."
```

`apic env` lists the environments and marks those with a local file. It never prints values.

```
$ apic env
dev (+local)
staging
```

Without `--env`, no environment is used.

## One-off values

`--var NAME=VALUE` sets a variable for one send and wins over the environment. It is repeatable. It is the usual way to fill a path param:

```bash
apic send -f users/get --env dev --var id=42
apic send -f users/get --env dev --var id=42 --var access_token="$TOKEN"
```

When the URL still has a `{name}` with no value, `apic send` stops before sending and tells you which `--var` to pass.

## What gets sent

| Part | Sent as |
|------|---------|
| method | the contract's `method` |
| URL | `url` with variables filled, then every `query` entry appended as `name=value`, URL-encoded |
| headers | every `headers` entry, values filled |
| JSON body | `request`, filled and compact, with `Content-Type: application/json` unless the contract sets its own `Content-Type` |
| text body | `request` when it is a string and the contract sets a `Content-Type` that is not JSON, sent as the text itself, without quotes |
| form body | `request` when it is an object and the `Content-Type` is `application/x-www-form-urlencoded`, sent as `name=value` pairs, with each value percent-encoded after its variables are filled, an array repeating its field and `null` empty |
| multipart body | `multipart`, as `multipart/form-data` with its own boundary |
| GraphQL body | `graphql`, as the JSON envelope `{"query", "variables", "operationName"}` with `Content-Type: application/json` unless the contract sets its own |
| WebSocket body | `websocket`, as text frames over a WebSocket connection, see [WebSocket](#websocket) |
| gRPC body | `grpc`, as length-prefixed protobuf messages over HTTP/2, see [gRPC](#grpc) |

For a GraphQL contract, `variables` is filled like a JSON body, but `query` is never substituted, so a `$id` in the document stays GraphQL syntax.

In a multipart body, a text part sends its `value`. A file part, one with a `filename`, sends the contents of the file whose path is in `value`, relative to the project root:

```json
{ "name": "avatar", "value": "fixtures/avatar.png", "filename": "avatar.png", "contentType": "image/png" }
```

A file part with no path, a missing file, or a path that leads outside the project stops the send.

The URL must start with `http://` or `https://` once variables are filled. A URL still starting with `$baseUrl` means the variable has no value.

## WebSocket

A contract with a `websocket` body does not make an HTTP request. `apic send` connects, sends each message in order as a text frame, listens for the contract's `timeout_ms` after the last one (5000 ms when it is not set), then closes. The URL must start with `ws://` or `wss://` once variables are filled, and a `{name}` path param still unfilled stops the send as it does for HTTP. Query params and headers are applied to the handshake. Variables are filled in the content of every message.

`--timeout <secs>` is the connect and handshake timeout, 30 seconds by default. It does not change the listening window, which is the contract's `timeout_ms`.

```bash
apic send -f chat/live --env dev
```

```text
101
upgrade: websocket

> subscribe: {"channel":"news"}
< {"event":"subscribed"}
listened for 3012 ms
```

`>` is a message sent, named as in the contract, and `<` is a frame received. The last line is `closed by server` when the server ended the session before the window did. With `--json` the output is `{"status", "headers", "messages": [{"direction", "type", "data", "elapsed_ms"}], "closed", "elapsed_ms"}`. `--dry-run` lists the messages without connecting. A failed connection or handshake exits 4. Replies larger than 50 MiB in total stop the send with exit code 4, where each message counts 256 bytes more than its content.

## gRPC

A contract with a `grpc` body does not make an HTTP request. `apic send` compiles the `.proto` named by `proto`, a path inside the project whose imports resolve against its folder and must stay inside the project too, and finds the service and rpc in it. It encodes each message as protobuf, connects over HTTP/2, sends the messages in order and collects the replies until the call ends or the contract's `timeout_ms` passes (5000 ms when it is not set). Headers are sent as call metadata with lowercase names, and variables are filled in the messages, the URL and the headers. A `{name}` path param still unfilled stops the send as it does for HTTP.

The URL scheme picks the transport. `grpc://` and `http://` are plain HTTP/2 and the default port is 80. `grpcs://` and `https://` use TLS with the HTTP/2 protocol negotiated, and the default port is 443. Any other scheme stops the send. The server certificate is checked against the built-in web roots.

`--timeout <secs>` is the connect timeout, 30 seconds by default. It does not change how long the call may run, which is the contract's `timeout_ms`. Replies that use message compression are refused. Replies larger than 50 MiB in total stop the send with exit code 4, where each message counts 256 bytes more than its content.

```bash
apic send -f echo/repeat --env dev
```

```text
0 OK
x-trace: abc

{
  "text": "hi"
}
```

The first line is the gRPC status code and its name, followed by the server's message when it sent one. The metadata comes next, then every reply message as JSON, with default fields included. With `--json` the output is `{"status", "message", "metadata", "messages", "elapsed_ms"}`. `--dry-run` lists the messages without connecting. A failed connection or a timed out call exits 4.

## Dry run

`--dry-run` prints the request `send` would build and sends nothing. Every variable that has a value is shown as `$name` instead of the value, in the URL, path params, query, headers, body and multipart parts, so the output never contains a secret from your environment files. The `Target:` line shows the real scheme, host and port the request would go to, without any `user:pass@`.

```bash
apic send -f auth/login --env dev --dry-run
```

```text
Target: https://api.example.com
POST $baseUrl/auth/login
Authorization: Bearer $token
Content-Type: application/json

{
  "email": "$email",
  "password": "$password"
}
```

A multipart body is listed one part per line. File parts show their path, filename, content type and size, never their contents:

```text
part avatar: file fixtures/avatar.png as avatar.png, image/png, 20480 bytes
part note: hello $name
```

A dry run refuses wherever `send` would, for example on an unfilled path param, and warns about each undefined variable. With `--json` it prints `{"dry_run": true, "method", "target", "url", "headers", "body", "undefined"}`, plus a `parts` array for a multipart body. `--dry-run` cannot be combined with `-i`.

## Output and exit codes

The response body goes to stdout. On a terminal, a JSON body is pretty-printed and coloured, and `NO_COLOR` turns the colour off. When piped, the body is written exactly as received, so `apic send -f login --env dev | jq .data` works. The status summary and the warnings go to stderr.

`-i` prints the status line and the response headers on stdout before the body.

| Exit code | Meaning |
|-----------|---------|
| 0 | the server replied, with any status, 4xx and 5xx included |
| 1 | the send was refused, for example an unfilled path param or a URL that is not valid |
| 2 | no contract matches the query, or several do |
| 3 | the contract is not valid |
| 4 | the connection failed or timed out |

Up to 5 redirects are followed. A redirect never carries the `Authorization` and `Cookie` headers. A redirect to another host, port or scheme carries none of the contract's headers, and they stay off for the rest of the chain. Moving from `http` to `https` on the same host with the default ports counts as the same place. The timeout is 30 seconds, changed with `--timeout <secs>`, 4294967295 at most.

## Moving from `{{name}}` to `$name`

`{{name}}` keeps working. To switch a project to the `$name` form, run:

```bash
apic vars --convert           # lists each file and how many it would change
apic vars --convert --write   # rewrites them
```

It covers every contract and the project templates. A variable followed directly by a name character becomes `${name}`, so `{{id}}x` turns into `${id}x`. A dollar sign right before a variable is escaped, so `${{price}}` turns into `$$$price` and still sends a dollar sign and the value.
