# apic commands

Every `apic` subcommand, with its flags and examples. For installing apic, the
quick start, templates and the contract format, see the [README](README.md).

Run `apic <command> --help` for the same reference in your terminal.

## `apic init [--set-dir <dir>]`
Initializes an `.apic` project in the current directory by creating
`.apic/config.toml`. The optional `--set-dir` records which directory contract
files are scanned from (defaults to the current directory).

## `apic config [--set-dir <dir>]`
Updates project configuration.

- `--set-dir <dir>`, change the working directory that contracts are scanned
  from (must exist).

## `apic create (-f <filename> | --template <name>) [<url>] [--use-template <name>] [flags]`
Creates a new **contract** (`-f`) or authors a new **template** (`--template`).

With `-f <filename>`, a contract is seeded from a project template, the
authoring flags (listed under [`apic edit`](#apic-edit--f-query-url-flags)) are
applied on top, and the result is validated and written. A relative path is
resolved against the configured working directory and confined to it, `.json`
is appended when the name lacks it, and `apic` refuses to overwrite an existing
file. The contract name defaults to the file stem unless `--name` is given. When
`.apic/template/` holds a single template it is used; when it holds several,
`convention.json` is used unless `--use-template <name>` selects one
(fuzzy-matched). With no usable template, the built-in default is used. On
success it prints `created <path>`.

With `--template <name>`, a new template is authored at
`.apic/template/<name>.json` (a flat name), seeded from the built-in default or,
with `--use-template <name>`, from an existing template, with the same flags
applied. It refuses to overwrite an existing template. `--template` and `-f` are
mutually exclusive; `--use-template` composes with either.

```bash
apic create -f auth/login                            # contract from the project template
apic create -f auth/login --use-template mobile      # contract from the `mobile` template
apic create -f auth/login -X POST 'https://api.example.com/auth/login?remember=true' \
  -H 'Content-Type: application/json' -d @body.json --response '200:OK'
apic create --template mobile                        # author a new template
apic create --template mobile --use-template convention  # seed it from `convention`
```

## `apic edit -f <query> [<url>] [flags]`
Resolves `<query>` exactly like `read` (path, extensionless, or fuzzy) and
changes only the fields the flags name, leaving the rest of the contract as it
is. The result is validated before it is written, and on success it prints
`updated <path>`. An ambiguous query fails and lists the candidates.

Keys apic does not know stay in the object that holds them, after the known ones, and numbers in bodies stay as written, however large.

The same flags work on `apic create`:

- `<url>`, the request URL. A `?a=1&b=2` query string is split off into query
  params, each added or updated by name. The text is stored decoded, so `%20`
  and `+` become a space, and `apic send` encodes it again:
  `apic edit -f login 'https://api.example.com/auth/login?remember=true'`
- `-X`/`--request <method>`, the HTTP method, in any case:
  `apic edit -f login -X POST`
- `-H`/`--header 'Name: value'`, adds a request header or replaces the one with
  that name (names compare without case). `'Name:'` with no value removes it.
  Repeatable: `apic edit -f login -H 'Authorization: Bearer $token' -H 'DeviceID:'`
- `-d`/`--data <body>`, the JSON request body, as literal text, `@file`, or
  `@-` for stdin: `apic edit -f login -d @body.json`
- `-F`/`--form <part>`, a multipart part, `name=value` for a text part or
  `name=@file` (optionally `'name=@file;type=mime'`) for a file part, which
  records the file's name, not its contents. Added or replaced by name,
  repeatable: `apic edit -f upload -F title=Hello -F 'avatar=@me.png;type=image/png'`
- `--graphql <query>`, the GraphQL query document, as literal text, `@file`, or
  `@-` for stdin. It also adds `Content-Type: application/json` when the
  contract has none: `apic edit -f user -X POST --graphql '{ me { id } }'`
- `--variables <json>`, the GraphQL variables, a JSON object in the `-d` forms:
  `apic edit -f user --variables '{"id": "$userId"}'`
- `--operation <name>`, the GraphQL operation name, and an empty string removes
  it: `apic edit -f user --operation GetUser`
- `--ws-message <name=content>`, a WebSocket message to send. Content that parses as a JSON object or array is a `json` message and anything else is a `text` message. Repeatable, and the messages given replace the existing ones, in order:
  `apic edit -f chat --ws-message 'hello={"type": "hello"}' --ws-message ping=ping`
- `--ws-timeout <ms>`, how long to listen after the last message, in milliseconds: `apic edit -f chat --ws-timeout 3000`
- `--grpc-proto <path>`, the `.proto` file, as a path from the project root: `apic edit -f echo --grpc-proto protos/echo.proto`
- `--grpc-method <service/rpc>`, the service and rpc, split at the last `/`: `apic edit -f echo --grpc-method echo.v1.Echo/Repeat`
- `--grpc-message <json>`, a request message, which must be a JSON object. Repeatable, and the messages given replace the existing ones, in order: `apic edit -f echo --grpc-message '{"text": "hi"}'`
- `--grpc-timeout <ms>`, how long the call may take once connected, in milliseconds: `apic edit -f echo --grpc-timeout 3000`
- `--response <code:desc>`, adds a response or updates the description of the
  first one with that code. A gRPC contract takes a gRPC status code from 0 to 16, as `--response '0:OK'`. Repeatable: `apic edit -f login --response '401:Unauthorized'`
- `--response-body <code> <body>`, the JSON body of response `<code>`, in the
  `-d` forms: `apic edit -f login --response-body 200 @ok.json`
- `--response-header <code> <header>`, a header on response `<code>`, with the
  `-H` rules: `apic edit -f login --response-header 200 'X-Request-Id: abc-123'`
- `--name <name>`, the contract name: `apic edit -f login --name login-v2`
- `--description <text>`, the contract description:
  `apic edit -f login --description 'Log a user in'`

A request body is either JSON or multipart, so `-d` on a contract with multipart
parts, and `-F` on one with a JSON body, fail and point you at `apic open`.
A GraphQL body is a third kind: `--graphql` on a contract with a JSON or multipart body, and `-d` or `-F` on one with a GraphQL body, fail the same way. `--variables` and `--operation` need a GraphQL body, so pass `--graphql` first or in the same command.
A WebSocket body is a fourth kind: `--ws-message` and `--ws-timeout` fail when given with `-d`, `-F` or a GraphQL flag, and `-d`, `-F` or `--graphql` on a contract with a WebSocket body fail the same way. On `apic create` and `apic edit` either flag makes the method `GET` unless `-X` is given, since a WebSocket handshake is always a `GET`. `apic validate` rejects a WebSocket contract that is not `GET`, so `-X POST` with a WebSocket flag fails.
A gRPC body is a fifth kind: the `--grpc-*` flags fail when given with `-d`, `-F`, a GraphQL flag or a `--ws-*` flag, and those flags fail the same way on a contract with a gRPC body. On `apic create` and `apic edit` any `--grpc-*` flag makes the method `POST` unless `-X` is given. `apic validate` rejects a gRPC contract that is not `POST`, so `-X GET` with a gRPC flag fails.
`--response-body` and `--response-header` for a code with no response fail and
point you at `--response`, which you can pass in the same command to add it
first. Nothing is written when any flag fails or the result is not a valid
contract.

## `apic list [--filter <query>] [--absolute <true|false>]`
Lists discovered `.json` contract files under the working directory.

- `--filter <query>`, show only contracts whose path fuzzy-matches the query,
  best match first (e.g. `apic list --filter user`).
- `--absolute <true|false>`, print absolute paths or paths relative to the
  working directory (`false`, the default).

## `apic read -f <query> [-s <status>]`
Renders a contract as formatted tables. `-s <status>` filters the response
section to a single HTTP status code.

`<query>` is resolved flexibly, an exact match wins, then fuzzy:

1. a path relative to the working directory, `user/user.json`
2. the same without the `.json` extension, `user/user`, `auth/login`
3. a fuzzy fragment, `user`, `logn`

```bash
apic read -f user/user.json   # exact path
apic read -f auth/login       # extension optional
apic read -f login            # fuzzy
apic read -f login -s 401     # show only the 401 response
apic read --template          # render the project template
```

It prints the endpoint header (name, description, and the ` METHOD url` line),
the `QUERY` and `HEADERS` tables, and the request/response bodies as their inline
JSON example payloads:

```text
 REQUEST
 {
   "agentCode": "79009901",
   "password": "newPassword123!"
 }

 RESPONSE 200 — OK
 {
   "statusCode": 200,
   "message": "Login berhasil",
   "value": { "accessToken": "...", "tokenType": "Bearer" }
 }
```

## `apic send -f <query> [--env <name>] [--var <name=value>]... [-i] [--timeout <secs>] [--dry-run]`
Resolves `<query>` like `read`, fills the variables and sends the contract's request. The response body goes to stdout, pretty-printed and coloured on a terminal and raw when piped. The status summary and warnings about undefined variables go to stderr. Up to 5 redirects are followed. The exit code is 0 for any HTTP reply, including 4xx and 5xx, 1 for a refusal, and 4 for a connection failure or timeout. Variables, environments and what gets sent are covered in [SENDING.md](SENDING.md).

- `--env <name>` takes values from `.apic/env/<name>.toml`, overlaid by `<name>.local.toml`.
- `--var <name=value>` sets a variable and overrides the environment. Repeatable.
- `-i` prints the status line and response headers before the body.
- `--timeout <secs>` gives up after that many seconds, 30 by default.
- `--dry-run` prints the request with every variable value shown as `$name`, and sends nothing. See [SENDING.md](SENDING.md#dry-run).

A contract with a `websocket` body opens a WebSocket instead. It connects, sends each message in order, listens for the contract's `timeout_ms`, then closes. `--timeout` is the connect and handshake timeout, and the listening window is the contract's `timeout_ms`. The output is the handshake status code, the handshake headers, a blank line, then one line per frame and a last line saying how it ended:

```text
101
upgrade: websocket

> subscribe: {"channel":"news"}
< {"event":"subscribed"}
listened for 3012 ms
```

A sent frame is `> name: content` and a received one is `< content`. The last line is `closed by server` when the server ended the session first. With `--json` it prints `{"status", "headers": [{"name", "value"}], "messages": [{"direction", "type", "data", "elapsed_ms"}], "closed", "elapsed_ms"}`. `direction` is `sent` or `received`, `type` is `text`, `json` or `binary`, and binary data is base64. A refused or failed connection exits 4, as for HTTP. `-i` does not apply, since the headers are always printed. `--dry-run` prints the target, the `GET` line, the headers and a `messages` list of `> name: content` lines, and with `--json` a `websocket` array of `{"name", "content"}`.

A contract with a `grpc` body makes a gRPC call instead. It loads the `.proto`, connects over HTTP/2, sends each message in order and collects the replies until the call ends or the contract's `timeout_ms` passes. `--timeout` is the connect timeout. The output is the gRPC status code and its name, then the reply metadata, then each reply message as indented JSON after a blank line:

```text
0 OK
x-trace: abc

{
  "text": "hi"
}
```

A status other than `0` adds the server's message after the name, as `5 NOT_FOUND: no such item`. With `--json` it prints `{"status", "message", "metadata": [{"name", "value"}], "messages", "elapsed_ms"}`, where `messages` holds every reply as JSON. A gRPC status other than `0` is still a completed call and exits 0, as an HTTP error status does. A refused or failed connection, a call that times out and a reply that cannot be read exit 4, and a contract that cannot be built exits 1: an unreadable or invalid `.proto`, an unknown service or rpc, a message that does not fit the rpc, a URL or header that is not valid, or a URL that does not start with `grpc://`, `grpcs://`, `http://` or `https://`. `-i` does not apply, since the metadata is always printed. `--dry-run` prints the target, a `POST /package.Service/Rpc` line, the headers and one `> message` line per message, and with `--json` a `grpc` object of `{"path", "messages"}`.

```bash
apic send -f auth/login --env dev
apic send -f login --env dev --var tok=abc -i | head
```

## `apic env`
Lists the environments in `.apic/env`. A name followed by `(+local)` has a local file next to it. Values are never printed.

```bash
apic env
```

## `apic vars --convert [--write]`
Finds `{{name}}` variables in every contract and template and shows the file and the count for each. Without `--write` nothing changes. With `--write` each `{{name}}` becomes `$name`.

```bash
apic vars --convert           # dry run
apic vars --convert --write   # apply
```

## `apic open (-f <query> | --template) [-e <editor>]`
Resolves `<query>` exactly like `read` (path, extensionless, or fuzzy) and
opens the matching contract in your external editor. An ambiguous query fails
and lists the candidates. Editor resolution order: `--editor` flag → `$VISUAL`
→ `$EDITOR` → `vi`. The flag picks the editor for a single invocation and the
value may include arguments. GUI editors need their wait flag (`code --wait`,
`subl -w`) so `apic` waits for the file to be saved.

Pass `--template` instead of `-f` to edit the project template in
`.apic/template/` that `apic create` scaffolds from (the sole template, or
`convention.json` by default); it is seeded from the built-in default first if
none exists yet. `--template` and `-f` are mutually exclusive, and exactly one
is required. To author a *new* named template, use `apic create --template <name>`.

```bash
apic open -f user/user.json
apic open -f user
apic open -f user -e nano       # open with a one-off editor
apic open -f user -e "code --wait"
apic open --template            # edit the project template
```

Output is colorized when stdout is a terminal and plain when piped, so it stays
clean in scripts. Contract strings are sanitized before display, so a file from
an untrusted source cannot inject terminal escape sequences.

## `apic remove (-f <query> | --template <name>) [-y]`
Resolves `<query>` exactly like `read`/`open` (path, extensionless, or
fuzzy, failing with the candidates when ambiguous) and deletes the matching
contract file. On an interactive terminal it asks `Remove <path>? [y/N]` first
and only deletes on `y`/`yes`; `-y`/`--yes` skips the question, and when
stdin/stdout is not a terminal (scripts) it removes without prompting.

Pass `--template <name>` instead of `-f` to remove a project template from
`.apic/template/` (fuzzy-matched the same way, with the same confirmation). No
template is protected — removing `convention.json` or the last template is
allowed; `apic create` reseeds `convention.json` from the built-in default next
time. `--template` and `-f` are mutually exclusive.

```bash
apic remove -f user/user.json
apic remove -f login            # fuzzy, with confirmation
apic remove -f login -y         # no confirmation
apic remove --template mobile   # remove a project template
```

## `apic validate [-f <query>] [--template]`
Checks that contracts parse and match the required contract format. With no `-f`, every
contract under the working directory is checked. A query ending in `/` (e.g.
`auth/`) validates every contract under that folder, recursively; otherwise the
query resolves to a single contract like `read` (path, extensionless, or fuzzy).
Prints `ok`/`FAIL` per file with the parse error (line and column) for failures,
and **exits 3 if any contract is invalid**, so it drops straight into a
CI step or pre-commit hook.

Each contract must also carry the headers, query parameters and response codes the project template declares. A template header marked `"required": false` may be left out.

```bash
apic validate               # check every contract
apic validate -f login      # check one
apic validate -f auth/      # check every contract under auth/, recursively
apic validate --template    # check the project template (in .apic/template/)
```

```text
ok   auth/login.json
FAIL user/user.json: EOF while parsing an object at line 12 column 1

2 passed, 1 failed
```

## `apic check [-f <query>] [--env <name>] [--var <name=value>]... [--status <code>] [--unsafe] [--timeout <secs>]`
Sends each contract's request and compares the live response with the documented responses. Targets resolve like `validate`: no `-f` checks every contract, a query ending in `/` checks every contract under that folder, and any other query checks one contract. `--env`, `--var` and `--timeout` work as in `send`.

The live status must be one the contract documents, and equal `--status` when given. The reply passes when it matches any documented response with that status:

- every key in the example body exists in the live body with the same JSON type. Extra keys are fine, and integers and floats count as one type.
- a `null` on either side matches anything.
- live array elements are compared against the example's first element, and an empty array matches.
- every header marked `required` is present, in any case.

Only types are compared, never values. A response with no example body, or a multipart one, accepts any body. A `HEAD` reply has no body, so only its status and headers are compared.

A text response is documented as a JSON string. Unless the reply's `Content-Type` is a JSON type, such an example accepts any UTF-8 text that is not empty and is not a JSON object or array.

A folder or whole-project run sends only `GET`, `HEAD` and `OPTIONS` contracts and reports the others as skipped, unless `--unsafe` is given. A single contract is always sent.

A contract that breaks the contract rules, such as a gRPC contract marked `GET`, is never sent and counts as an error.

A WebSocket contract is always reported as skipped with the reason `websocket contracts are not checked`, since there is no documented response to compare.

A gRPC contract is a `POST`, so a folder or whole-project run needs `--unsafe` to call it. A call that streams requests or replies is skipped with the reason `streaming gRPC calls are not checked`. For the others the gRPC status code is compared with the `code` of the documented responses, and the reply message with that response's example body, as for HTTP.

The run **exits 5 if any contract mismatched**, otherwise 4 if a connection failed, 3 if a contract is not valid, 1 for any other error, and 0 when every contract passed or was skipped.

```bash
apic check --env staging                  # every GET, HEAD and OPTIONS contract
apic check -f auth/ --unsafe              # every contract under auth/, POST included
apic check -f get_product --status 200    # one contract, and it must answer 200
```

```text
pass      contracts/demo/get_product.json   200 · 118 ms
mismatch  contracts/demo/me.json   200 · 95 ms
          $.value.id: expected number, got string
skipped   contracts/demo/login.json   POST, pass --unsafe to send it

1 passed, 1 mismatched, 1 skipped, 0 failed
```

## `apic convert --postman <file> [--destination <dir>]`
Imports a Postman collection as apic contracts, one JSON file per request,
mirroring the collection's folder nesting. Accepts Postman Collection exports of
v1.0.0, v2.0.0, and v2.1.0 (auto-detected).

- `--postman <file>`, the Postman collection JSON to import.
- `--destination <dir>`, where to write the contracts, relative to the working
  directory (created if missing). **Optional**, defaults to the working
  directory itself. The path is confined to the working directory (`..`/absolute
  escapes are rejected). An existing contract is left untouched (the import
  errors) unless `--force` is passed.
- `--force`, overwrite contracts that already exist instead of erroring.

Each Postman folder becomes a directory and each request becomes
`folder/request_name.json`. Only the fields apic models are imported (method,
URL, headers, request/response bodies), Postman-specific data (auth blocks,
scripts, events, variables) is ignored. A request whose HTTP method apic does
not model (anything other than `GET`/`POST`/`PUT`/`PATCH`/`DELETE`/`HEAD`/
`OPTIONS`) is imported as `GET` with a warning, so nothing is downgraded
silently.

Form-data bodies become `multipart` parts, `x-www-form-urlencoded` bodies a `request` object with that `Content-Type`, GraphQL bodies a `graphql` body, and text, XML and other raw bodies keep their text with the `Content-Type` Postman would send. A file part keeps the path Postman stored, which apic reads from the project root, so it may need changing. A binary file body is left out with a warning, and so are GraphQL variables that are not a JSON object. A body marked as JSON that does not parse, for example because a variable stands outside quotes, is imported as a JSON string with a warning.

```bash
apic init                                   # an apic project is required
apic convert --postman MyAPI.postman.json   # writes into the working directory
apic convert --postman MyAPI.postman.json --destination imported
apic convert --postman MyAPI.postman.json --force   # overwrite existing contracts
```

```text
warning: request "Preflight" uses method TRACE, unsupported by apic — imported as GET
Converted 12 contract(s) into imported (1 warning)
```

## `apic convert --openapi <file> [--destination <dir>]`
Imports an OpenAPI spec as apic contracts, one JSON file per operation. Accepts OpenAPI 3.0, OpenAPI 3.1 and Swagger 2.0, written in JSON or YAML (auto-detected). `--destination` and `--force` work as they do for `--postman`, and exactly one of `--postman` and `--openapi` is required.

Each operation lands in a folder named after its first tag, or at the root when it has no tag. The file is named from the `operationId` (`listPets` becomes `list_pets.json`), then the `summary`, then the method and path. The contract `name` is the `summary`, then the `operationId`.

- **URL.** The first server URL, with its variables filled from their defaults, followed by the path. Swagger 2.0 builds it from `schemes`, `host` and `basePath`. A spec with no server, or a relative one, starts with `{{baseUrl}}`, so the host comes from an environment variable.
- **Parameters.** Query and header parameters become `query` and `headers` entries, with their `required` flags. Path parameters stay inline in the URL as `{name}`. Cookie parameters are ignored.
- **Bodies.** A contract body is an example payload, so each body uses the spec's `example` or the first of its `examples` when present. Otherwise apic builds one from the schema, following local `$ref`s, merging `allOf` and taking the first `oneOf`/`anyOf` branch: strings become `"string"` (or a value shaped by `format`, such as a date or an email), numbers `0`, booleans `false`, and a recursive reference `null`. A `multipart/form-data` body becomes `multipart` parts, with `format: binary` properties as file parts. The parts of a spec used more than once add at most about 10,000 values to a body. A body that would be larger is built with less nesting, its deeper parts `null`, and a warning names the request. A form body becomes an object sent as form fields and a text example a string sent as text.
- **Responses.** Each status code becomes a response with its description, headers and body. A range such as `2XX` becomes `200`, and `default` is left out because it has no status code.

These are imported with a warning: a binary body such as `application/octet-stream` is imported with an empty body, any other type apic cannot write, such as an XML body described by a schema, is imported as a JSON body, an example too large to import whole has its deeper parts left `null`, an external or missing `$ref` is left out, and a `TRACE` operation is imported as `GET`.

```bash
apic convert --openapi openapi.yaml
apic convert --openapi swagger.json --destination imported
```

```text
warning: request "Upload a release asset" sends application/octet-stream, imported with an empty body
Converted 42 contract(s) into imported (1 warning)
```

## `apic convert --bruno <dir> [--destination <dir>] [--force]`
Imports a Bruno collection folder as apic contracts, one JSON file per request. The format is detected from the folder root, `bruno.json` for `.bru` files and `opencollection.yml` for YAML. `--destination` and `--force` work as they do for `--postman`, and exactly one of `--postman`, `--openapi` and `--bruno` is required.

Each request keeps its place in the collection, so a folder becomes a folder of contracts. The file is named from the request name and the contract `name` is the request name.

- **Requests.** HTTP, GraphQL, WebSocket and gRPC requests are imported. Query params, headers, and JSON, text, XML and multipart bodies carry over, and a GraphQL request becomes a `graphql` body with its query and variables. A text, XML or SPARQL body gets the `Content-Type` Bruno sends it with, unless the request sets one. A WebSocket request becomes a `GET` contract with a `websocket` body. Its messages keep their order and become `json` messages when Bruno marks them as JSON and parse, and `text` otherwise. A message with no name is called `message 1`, `message 2` and so on, and the listening window is left at the default. A gRPC request becomes a `POST` contract with a `grpc` body, with the service and rpc taken from its `/service/rpc` method, its messages as JSON objects and the call timeout left at the default. A URL with no scheme gets `grpc://`, but a URL that starts with a variable is kept as written. Bruno resolves the `.proto` path against the collection, so the import warns to check the proto path, which apic reads from the project root. A gRPC request with no proto file uses server reflection, which apic does not support, so it is skipped with a warning, and so is one whose method is not `/service/rpc` or whose message is not a JSON object.
- **Headers and auth.** Collection and folder headers are merged into each request below them, with the closest one winning. Bearer auth, set on the request, a folder or the collection, becomes an `Authorization: Bearer` header. Requests that inherit auth take it from the nearest folder or the collection.
- **Environments.** Each file in `environments/` becomes `.apic/env/<name>.toml`. Secret variables get their names in `.apic/env/<name>.local.toml` with empty values, so fill those in. Bruno `{{name}}` variables are kept as they are and apic substitutes them.

These are left out with a warning: scripts, tests and assertions, auth other than bearer, form-urlencoded and file bodies, a `TRACE` request (imported as `GET`), and variable names with characters other than letters, digits and `_`, which apic cannot substitute. A file that does not parse or cannot be read is skipped with a warning, and a symlinked folder is skipped with a warning instead of being followed. A symlinked file is read only when it leads to a file inside the collection, and is otherwise skipped with a warning.

```bash
apic convert --bruno ./my-collection --destination imported
```

```text
warning: request "Login" uses basic auth, which apic does not import
Converted 12 contract(s) and 2 environment(s) into imported (1 warning)
```

## `apic export --postman <file> [-f <query>] [--env <name>] [--name <name>] [--force]`
Exports contracts as a Postman Collection v2.1 file, ready to import into Postman.

- `--postman <file>`, the collection file to write. An existing file is left untouched unless `--force` is passed.
- `-f <query>`, one contract (path, extensionless or fuzzy), or a folder ending in `/`. Omit it to export every contract.
- `--env <name>`, fill the collection variables from that environment's shared file, `.apic/env/<name>.toml`. The local file is never read, so secrets stay on your machine.
- `--name <name>`, the collection name. Defaults to the project folder's name.

Each contract folder becomes a Postman folder, each contract a request, and each documented response a saved example with its status, headers and body. `$name`, `${name}` and `{{name}}` become `{{name}}`, `$$` becomes `$`, and a `{id}` path param in the URL becomes `:id`. Query names and values are percent-encoded around their variables, as Postman stores them. Every variable the contracts use is listed as a collection variable, with an empty value when the shared env file has none. A multipart body becomes `formdata`, with each file part's path as its `src`. A string body under a `Content-Type` that is not JSON is exported as its text, and a form body as `urlencoded`.

Postman has no `required` flag on query params or headers, so that is not exported. A contract that does not parse is skipped with a warning. A WebSocket or gRPC contract is skipped with a warning too, since Postman collections here carry no such requests.

Keep the output file outside the contracts folder. A collection written inside it is read as a contract, so `apic validate` reports it as broken, and the export warns about it.

```bash
apic export --postman ../MyAPI.postman.json --env dev
apic export --postman ../users.postman.json -f users/ --name "Users API"
```

```text
Exported 12 contract(s) to ../MyAPI.postman.json
```

## `apic export --openapi <file> [--openapi-version <3.0|3.1>] [-f <query>] [--env <name>] [--name <name>] [--force]`
Exports contracts as an OpenAPI document, written as YAML when the file ends in `.yaml` or `.yml` and as JSON otherwise. `-f`, `--env`, `--name` (the `info.title`) and `--force` work as they do for `--postman`. `--openapi-version` picks 3.0 (the default, `3.0.3`, supported by the most tools) or 3.1 (`3.1.0`).

- **Operations.** Each contract becomes one operation. Its folder is the tag, its file name the `operationId` (prefixed with the folder when two files share a name), its `name` the `summary` and its `description` the description.
- **Servers.** A URL that starts with variables, such as `$base/users` or `{{baseUrl}}/{{base_path}}/users`, uses them as the server (`{base}` or `{baseUrl}/{base_path}`), with each server variable's default taken from the shared env file named by `--env`, or empty. A URL with a scheme uses its origin. The server most contracts use goes at the top level, and an operation on another server gets its own `servers` entry.
- **Parameters.** `{id}` path params and any other variable in the path become required path params. Query params and headers keep their `required` flags and descriptions. Their values become examples, typed as a boolean or number when the text reads back exactly (`20`, `true`), otherwise kept as text, variables included.
- **Bodies.** Each JSON body is exported as its example plus a schema inferred from it: objects with `properties`, arrays typed by their first item, and `null` as an untyped value. The schema only knows what the example shows, so enums, formats, bounds and `required` lists are not recovered. A multipart body becomes `multipart/form-data` with file parts as `format: binary`. A `Content-Type` header sets the request body's media type instead of becoming a parameter.
- **Auth.** OpenAPI does not allow `Authorization` as a header parameter. An `Authorization: Bearer ...` header becomes a `bearerAuth` security scheme, `Basic ...` becomes `basicAuth`, and any other value an API key scheme.
- **Responses.** Each documented status becomes a response with its headers and body. When a contract documents a status more than once, the bodies become named `examples` under that status, each with its description as the summary, and `apic convert --openapi` turns them back into separate responses. A contract with no responses gets a `default` one, since OpenAPI requires one.

A WebSocket or gRPC contract is left out with a warning, since OpenAPI has no such operation. These also warn: two contracts with the same method and path (OpenAPI keys operations by path, so the second is skipped even if it targets another server), a status outside 100 to 599, and a repeated status with a multipart body. File paths of multipart file parts are not exported.

```bash
apic export --openapi ../openapi.yaml --env dev
apic export --openapi ../openapi.json --openapi-version 3.1 -f users/
```

```text
warning: skipped profile/logout.json: POST /auth/logout is already exported from authentication/logout.json
Exported 14 contract(s) to ../openapi.yaml (1 warning)
```

## `apic docs <name>`
Prints a reference doc built into apic, as Markdown. `<name>` is `command` (this file), `sending` (environments, variables and dry runs) or `contract` (the contract file format). The text always matches the installed version, and the command works outside a project.

```bash
apic docs command
apic docs sending | less
```

## `apic skill [--install [--global]]`
Prints the apic agent skill, a `SKILL.md` in the [Agent Skills](https://agentskills.io) format that teaches AI coding agents to use apic safely. With `--install` it writes the skill into the project's `.agents/skills/apic/` and `.claude/skills/apic/`, at the project root, or in the current directory outside a project. With `--global` it writes it under your home directory instead, in `.agents/skills/apic/`, `.claude/skills/apic/`, `.gemini/config/skills/apic/` and `.hermes/skills/apic/`. Each file is reported as `created`, `updated` or `unchanged`. A file that differs from the built-in skill is overwritten, so hand edits to an installed `SKILL.md` are lost on the next install. A project install stops when a symlink leads out of the project, and `--global` follows the links in your home directory.

```bash
apic skill --install            # this project
apic skill --install --global   # every project, for your user
```

```text
created    .agents/skills/apic/SKILL.md
created    .claude/skills/apic/SKILL.md
```

## Machine-readable output

Every command takes `--json`, before or after the subcommand. It then prints exactly one JSON document on stdout: the command's result, or an error object. Nothing is coloured, and the output is the same on a terminal and in a pipe. Warnings stay as text on stderr.

```bash
apic list --json
{"contracts":["auth/login.json","user/get_user.json"]}

apic read -f nothing --json
{"error":{"kind":"not_found","message":"No contract found matching 'nothing'"}}
```

The exit code is the same with or without `--json`:

| Code | Error kinds | When |
|------|-------------|------|
| 0 | | success, including `send` getting any HTTP status |
| 1 | `usage`, `not_initialized`, `error` | bad flags, outside a project, a file that cannot be read or written |
| 2 | `not_found`, `ambiguous` | no contract or template matches the query, or several do |
| 3 | `invalid` | a contract is not UTF-8, does not parse or fails the schema, or `validate` found failures |
| 4 | `network` | the connection failed or timed out |
| 5 | `mismatch` | `check` found a live response that differs from its contract |

What each command prints with `--json`:

| Command | Result |
|---------|--------|
| `list` | `{"contracts": [...]}`, best match first with `--filter` |
| `read` | the contract as stored, with `--status` keeping only that response |
| `send` | `{"status", "reason", "elapsed_ms", "headers": [{"name", "value"}], "body", "body_encoding"}` |
| `send --dry-run` | `{"dry_run": true, "method", "target", "url", "headers": [{"name", "value"}], "body", "undefined"}`, plus `parts` for a multipart body |
| `validate` | `{"results": [{"path", "ok", "error"}], "passed", "failed"}` |
| `check` | `{"results": [{"path", "method", "result", "code", "elapsed_ms", "differences": [{"path", "message"}], "reason", "error"}], "passed", "mismatched", "skipped", "failed"}` |
| `env` | `{"environments": [{"name", "has_local"}]}`, never the values |
| `vars --convert` | `{"files": [{"path", "count"}], "total", "written"}` |
| `create`, `edit`, `remove` | `{"action": "created" / "updated" / "removed", "path"}` |
| `convert` | `{"written", "destination"}` |
| `export` | `{"exported", "output"}` |
| `open` | `{"path"}` once the editor closes |
| `init` | `{"status": "initialized" / "template_seeded"}` |
| `config` | `{"working_dir"}` |
| `docs` | `{"name", "content"}` |
| `skill` | `{"content"}`, or with `--install` `{"installed": [{"path", "status"}]}`, where `status` is `created`, `updated` or `unchanged` |

`send` puts a JSON body in `body` as a JSON value and sets `body_encoding` to `json`. Other text bodies are a string with `text`, and binary bodies are base64 with `base64`.

`validate` with failures prints its full results document and exits 3. `remove --json` deletes only with `--yes`, and without it fails with a `usage` error. `check` prints its full results document, with `result` set to `pass`, `mismatch`, `skipped` or `error`. When a single contract cannot be checked, it prints the error document instead, as `send` does.

Contract paths are relative to the working directory, the form `-f` accepts. Template paths are relative to the project root.
