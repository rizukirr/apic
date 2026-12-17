# Contract format

How an apic contract file is laid out, what each field means, and how templates and the project config work. For the commands that read and write these files, see [COMMAND.md](COMMAND.md).

A contract is a single JSON object describing one endpoint. See
[`apic-core/src/templates/contract.json`](apic-core/src/templates/contract.json)
for the built-in template `apic create` seeds from (and [Templates](#templates)
for how to make it your own), or [`example/`](example) for complete projects.

```json
{
    "name": "update-user",
    "description": "Update a user",
    "method": "PUT",
    "url": "https://api.example.com/users/{id}",
    "query": [
        {
            "name": "notify",
            "value": "true",
            "description": "Send a notification email",
            "required": false
        }
    ],
    "headers": [
        { "name": "Content-Type", "value": "application/json", "required": true },
        { "name": "Authorization", "value": "Bearer $token", "required": true }
    ],
    "request": {
        "name": "Rizki Rakasiwi"
    },
    "responses": [
        {
            "code": 200,
            "description": "User updated",
            "headers": [
                { "name": "X-Request-Id", "value": "abc-123", "required": false }
            ],
            "schema": {
                "status": 200,
                "message": "OK"
            }
        }
    ]
}
```

A **body is a raw JSON payload**, the exact thing you would send or receive. The
request body is written **directly** under `request`; a response body is written
under the response's **`schema`** key. There is no separate field-level schema:
the payload is the contract's source of truth for a body's shape, and `apic read`
prints it verbatim. Omit `request` (or a response's `schema`) when there is no
body.

## Fields

| Field | Required | Description |
|-------|----------|-------------|
| `name` | yes | Endpoint name. |
| `description` | no | Short description of the endpoint. |
| `method` | yes | HTTP method: `GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`, or `OPTIONS`. |
| `url` | yes | Request URL as a single free-form string, e.g. `https://api.example.com/users/{id}`. Path parameters are written inline as `{name}` tokens. |
| `query` | no | Array of query parameters; see below. |
| `headers` | yes | Array of request headers; see below. |
| `request` | no | Request body: the raw JSON payload, written directly. With a `Content-Type` that is not JSON a string is sent as plain text, and with `application/x-www-form-urlencoded` an object is sent as form fields. Omit it when the endpoint has no body. |
| `multipart` | no | A multipart request body, as an array of parts; see [Multipart bodies](#multipart-bodies). Use it instead of `request`, not alongside it. |
| `graphql` | no | A GraphQL request body, as an object with `query`, `variables` and `operationName`. See [GraphQL bodies](#graphql-bodies). Use it instead of `request` and `multipart`. |
| `websocket` | no | A WebSocket exchange, as an object with `messages` and `timeout_ms`. See [WebSocket bodies](#websocket-bodies). Use it instead of `request`, `multipart` and `graphql`. |
| `grpc` | no | A gRPC call, as an object with `proto`, `service`, `rpc`, `messages` and `timeout_ms`. See [gRPC bodies](#grpc-bodies). Use it instead of `request`, `multipart`, `graphql` and `websocket`. |
| `responses` | yes | Array of responses; see below. |

Each **query** parameter:

| Field | Required | Description |
|-------|----------|-------------|
| `name` | yes | Parameter key, e.g. `page`. |
| `value` | no | Example value, e.g. `2`. |
| `description` | no | What the parameter is for. |
| `required` | no | Whether the parameter is required (default `false`). |

Each **header** (request or response):

| Field | Required | Description |
|-------|----------|-------------|
| `name` | yes | Header name, e.g. `Authorization`. |
| `value` | yes | Example value, e.g. `Bearer $token`. `$token` is filled when the request is sent, see [Variables and environments](#variables-and-environments). |
| `required` | no | Whether the header is required (default `false`). |

Each **response**:

| Field | Required | Description |
|-------|----------|-------------|
| `code` | yes | HTTP status code, e.g. `200`. |
| `description` | yes | Short description, e.g. `OK`. |
| `headers` | no | Array of response headers (same shape as request headers). |
| `schema` | no | The response body: the raw JSON payload for this response. |
| `multipart` | no | A multipart response body, as an array of parts. Use it instead of `schema`, not alongside it. |

Path parameters are not a separate section: write them inline in the `url`
string as `{name}` (e.g. `{id}` in `.../users/{id}`). The name starts with a letter or `_` and may hold letters, digits, `_`, `-` and `.`.

> The request body has no wrapper key, it is the JSON value itself. A response's
> body lives under `schema` (not `example`). Contracts written for the older
> `{ "example": ... }` body shape do not carry over and must be updated.

## Multipart bodies

A request or a response can carry a multipart body (form data and file
uploads) instead of a JSON one. Each part is one form field:

```json
"multipart": [
    { "name": "title", "value": "Hello", "required": true },
    {
        "name": "avatar",
        "filename": "avatar.png",
        "contentType": "image/png",
        "description": "Profile picture",
        "required": false
    }
]
```

| Field | Required | Description |
|-------|----------|-------------|
| `name` | yes | Form field name. |
| `value` | no | Example value for a text part. |
| `filename` | no | Present on a file part, e.g. `avatar.png`. A part with a `filename` is a file part; one without is a text part. |
| `contentType` | no | The part's own media type, e.g. `image/png`. |
| `description` | no | What the part is for. |
| `required` | no | Whether the part is required (default `false`). |

A request sets `request` or `multipart`, and a response sets `schema` or
`multipart`, never both: an HTTP message carries one body, and `apic validate`
rejects a contract that sets both. In the desktop GUI, the body-type dropdown
switches a body between JSON and Multipart while editing.

## GraphQL bodies

A request can carry a GraphQL operation instead of a JSON or multipart body. Set the method to `POST` and write the operation as a `graphql` object:

```json
"graphql": {
    "query": "query GetUser($id: ID!) { user(id: $id) { id name } }",
    "variables": { "id": "$userId" },
    "operationName": "GetUser"
}
```

| Field | Required | Description |
|-------|----------|-------------|
| `query` | yes | The GraphQL document. It must not be empty. |
| `variables` | no | A JSON object of variables for the operation. |
| `operationName` | no | Which operation to run when the document holds more than one. |

A request sets one of `request`, `multipart` or `graphql`, and `apic validate` rejects a contract that sets more than one. `apic send` posts the three fields as the standard JSON envelope. The `$name` substitution applies to `variables` only, so a `$` in the `query` is GraphQL syntax and is never replaced.

## WebSocket bodies

A request can describe a WebSocket exchange instead of an HTTP body. Set the method to `GET`, use a `ws://` or `wss://` URL, and write the messages to send as a `websocket` object:

```json
"websocket": {
    "messages": [
        { "name": "subscribe", "type": "json", "content": { "channel": "$channel" } },
        { "name": "ping", "type": "text", "content": "ping" }
    ],
    "timeout_ms": 3000
}
```

| Field | Required | Description |
|-------|----------|-------------|
| `messages` | no | The messages to send, in order. Each has a `name`, a `type` and a `content`. |
| `timeout_ms` | no | How long to listen after the last message, in milliseconds. It defaults to 5000. The most is 4294967295999. |

A message has one of two types. A `json` message takes any JSON value as its `content`, and a `text` message takes a string. Both go out as text frames, and the `$name` substitution applies to the content of both.

A request sets one of `request`, `multipart`, `graphql`, `websocket` or `grpc`, and `apic validate` rejects a contract that sets more than one. It also rejects a `websocket` contract whose method is not `GET`.

## gRPC bodies

A request can describe a unary or streaming gRPC call. Set the method to `POST`, use a `grpc://`, `grpcs://`, `http://` or `https://` URL, and write the call as a `grpc` object:

```json
"grpc": {
    "proto": "protos/echo.proto",
    "service": "echo.v1.Echo",
    "rpc": "Repeat",
    "messages": [{ "text": "$greeting", "times": 2 }],
    "timeout_ms": 3000
}
```

| Field | Required | Description |
|-------|----------|-------------|
| `proto` | yes | The `.proto` file, as a path from the project root. |
| `service` | yes | The service name, with its package (`echo.v1.Echo`). The name without the package (`Echo`) is accepted too. |
| `rpc` | yes | The rpc name. |
| `messages` | no | The request messages, each a JSON object that fits the rpc's input type. |
| `timeout_ms` | no | How long the call may take once connected, in milliseconds. It defaults to 5000. The most is 4294967295999. |

The `proto` path must stay inside the project, and `import` lines in the file resolve against the folder that holds it. An import must stay inside the project too, so one that leads outside it through a symlink, `..` or an absolute path stops the send. The `$name` substitution applies to the messages. No reflection is used, so the `.proto` is always needed. The messages are checked against the rpc when you send. An rpc that does not stream requests takes exactly one message, and an rpc that streams requests takes any number. Whether an rpc streams is read from the `.proto`, so the contract does not say it.

Each entry in `responses` documents one gRPC status code, so `code` is the gRPC status, `0` for OK, `5` for NOT_FOUND and so on, and not an HTTP status. The example body is the reply message as JSON. A rpc that streams replies has an array of messages as its body.

A request sets one of `request`, `multipart`, `graphql`, `websocket` or `grpc`, and `apic validate` rejects a contract that sets more than one. It also rejects a `grpc` contract whose method is not `POST`, one with an empty `proto`, `service` or `rpc`, and a message that is not a JSON object.

## Templates

A **template** is a starter contract that `apic create -f <file>` copies from
when you scaffold a new endpoint. `apic init` seeds one at
`.apic/template/convention.json` from the built-in default; a project can hold
several named templates (`apic create --template <name>` authors more), and
`--use-template <name>` chooses which one seeds a new contract (with several and
no `--use-template`, `apic create` uses `convention.json`). A template is never overwritten once it exists.

The project template is **overlaid onto the built-in default**, so it only needs
to carry the fields you want to standardize, it can be a small partial contract.
It lives in `.apic/template/`, committed to the repo like everything else, so the
whole team scaffolds from the same starting point.

### Put your general API design in the template

The template is the single thing every new contract inherits from, so it is where
a team's shared API conventions belong. Encode the *general* design once and every
endpoint starts consistent, with none of the boilerplate re-typed:

- **Base URL and versioning**, e.g. `https://api.example.com/v1/...` (or a
  `{{baseUrl}}/{{base_path}}/...` placeholder), so every endpoint targets the same
  host and version.
- **Standing headers**, the ones every request carries, `Content-Type`,
  `Authorization: Bearer $token`, a `DeviceID`/`AppID`, each with its `required`
  flag set the way your API expects.
- **A house response envelope**, if your API always wraps responses (e.g.
  `{ "statusCode", "message", "error", "value" }`), put that shape in the
  template's example responses so new endpoints follow it by default.
- **Common query parameters**, pagination (`page`, `limit`) or filter keys that
  most list endpoints share.

Because scaffolding always starts from these defaults, the template turns your API
design guidelines into something executable: consistency becomes the path of least
resistance, drift shows up as a diff in review, and adding an endpoint is "edit
what's different" instead of "remember every convention". When the convention
itself changes, you edit one file and every *new* contract picks it up.

## Variables and environments

Strings in the URL, query, headers and body can hold variables. `$name`, `${name}` and `{{name}}` are all replaced by the variable's value, and `$$` stands for a literal `$`. A name with no value is left as written, and `apic send` warns about it on stderr. Path params written `{name}` are filled from the same values, in the URL only.

Values come from an environment and from `--var` flags, and the flags win. An environment is a TOML file of `name = "value"` pairs. `.apic/env/<name>.toml` is shared with the team. `.apic/env/<name>.local.toml` holds your own values and overrides the shared file. Local files are gitignored through `.apic/.gitignore`.

In a multipart body, a file part sends the file at its `value`, resolved relative to the project root. [SENDING.md](SENDING.md) has the full guide.

## Configuration

`apic init` writes `.apic/config.toml`:

```toml
name = "apic"
version = "0.1.0"

[root]
working_dir = "api-contract"
```

`working_dir` is stored relative to the project root, so `.apic/config.toml`
is safe to commit and share, it resolves correctly on any clone. `apic`
locates the project by walking up from the current directory to find the
`.apic` directory, so commands work from anywhere inside the project tree.
