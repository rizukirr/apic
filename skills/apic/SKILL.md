---
name: apic
description: Read, send, check and write API contracts with the apic CLI. Use when the project has a .apic folder, when the user mentions apic or API contracts, or when asked to call, test or document an HTTP endpoint that is stored as a contract.
---

# apic

The `apic` CLI keeps API contracts as JSON files in a git repo. Each contract describes one HTTP request and its documented responses. Use the CLI to read, send, check and write them, rather than hand-written curl calls or hand edits to the JSON.

## When to use it

Use it when the project has a `.apic` folder, or when `apic list` succeeds. If `apic` is not on PATH, tell the user and stop. Do not install it unless they ask.

## The safe loop

Pass `--json` to every command. Each prints one JSON document on stdout.

1. Find contracts with `apic list --json`. Narrow the list with `--filter user`.
2. Read one with `apic read -f auth/login --json`. `-f` takes a path, a path without `.json`, or a fuzzy fragment such as `login`.
3. Preview the request with `apic send -f auth/login --env dev --dry-run --json`. Nothing is sent. Variable values show as `$name`, so secrets never reach you. Check that `target` is the server you expect and that `undefined` is empty.
4. Send it with `apic send -f auth/login --env dev --json`. The document holds the reply's `status`, `headers` and `body`.
5. Check that the server still honours the contract with `apic check -f auth/login --env dev --json`.

Preview before the first send of any contract whose method is not GET, HEAD or OPTIONS. Those requests can change data on the server.

`apic env --json` lists the environments without their values. Pick one with `--env NAME`, and override one value with `--var name=value`.

`apic check` with no `-f`, or with a folder query ending in `/` such as `-f auth/`, checks many contracts at once. It sends only GET, HEAD and OPTIONS contracts and reports the rest as `skipped`.

## Exit codes

A failure prints `{"error": {"kind": "...", "message": "..."}}`.

| Code | Kind | What to do |
|---|---|---|
| 0 | | Success. `send` exits 0 for any HTTP status, so read `status`. |
| 1 | `usage`, `not_initialized`, `error` | Read the message. `not_initialized` means there is no `.apic` folder, so ask before running `apic init`. |
| 2 | `not_found`, `ambiguous` | Run `apic list --json` and pass a more exact path. |
| 3 | `invalid` | The contract file is broken. Run `apic validate -f QUERY --json` and fix the file. |
| 4 | `network` | The server did not answer. Check `target` with `--dry-run` and the chosen env, then tell the user. |
| 5 | `mismatch` | The live response differs from the contract. Report the `differences`. Do not edit the contract to match unless the user says the server is right. |

## Start from a template

Set up the project template before writing the first contract. Every `apic create -f` copies it, so the base URL, standing headers and shared error responses are written once and every contract inherits them.

1. Run `apic read --template --json`. If it still shows the built-in default, with the name `endpoint-name` and the URL `https://api.example.com/v1/resource/{id}`, the project has no convention yet. If it holds a real convention, use it as it is and do not rewrite it unless the user asks.
2. Learn the conventions the API follows from existing contracts, the server code or the user. Do not invent one the server does not follow.
3. Write them into `.apic/template/convention.json`. No flag edits a template, so this is the one file to edit by hand. It is a partial contract, overlaid on the built-in default.
4. Run `apic validate --template --json`.
5. Tell the user what the template now holds, since the whole team scaffolds from it.

`apic validate` checks every contract against `convention.json`: each header name, query parameter and response code the template declares must appear in the contract. A template header with `"required": false` may be left out. So the template holds only what every endpoint shares:

- The URL as `$base` plus the version prefix, such as `$base/v1/resource`, never a hard-coded host. The URL is not enforced, but every contract starts from it.
- The headers every request carries, such as `Accept`, with `required` set the way the server enforces them. Put `Authorization: Bearer $token` here only when every endpoint needs auth. Otherwise add it per contract with `-H`.
- The error responses every endpoint can return, such as 500, each with a body in the house error envelope.

```json
{
  "url": "$base/v1/resource",
  "headers": [
    { "name": "Accept", "value": "application/json", "required": true }
  ],
  "responses": [
    { "code": 500, "description": "Internal Server Error", "schema": { "error": { "code": "internal", "message": "Unexpected error" } } }
  ]
}
```

When a group of endpoints shares more, such as list endpoints with pagination, derive a second template from the convention and pick it per contract. A second template may add fields but never drop one the convention holds, or its contracts fail validation.

```bash
apic create --template list --use-template convention '$base/v1/resource?page=1&limit=20' --json
apic create -f users/list --use-template list '$base/v1/users?page=1&limit=20' --response '200:OK' --json
```

With several templates, `apic create -f` uses `convention.json` unless `--use-template` names another.

## Writing contracts

Write contracts with flags on top of the template, passing only what differs, then validate them:

```bash
apic create -f auth/login -X POST '$base/v1/auth/login' \
  --name login --description 'Exchange email and password for an access token' \
  -H 'Content-Type: application/json' \
  -d '{"email": "$email", "password": "$password"}' \
  --response '200:OK' --response-body 200 '{"token": "eyJhbGciOi...", "expiresIn": 3600}' \
  --response '422:Unprocessable Entity' --response-body 422 '{"error": {"code": "validation", "message": "email is required"}}'
apic edit -f auth/login --response '429:Too Many Requests' --response-header 429 'Retry-After: 30'
apic validate -f auth/login --json
```

For a GraphQL endpoint, pass the query instead of `-d`. `--variables` takes a JSON object and `$name` fills in there only, never in the query:

```bash
apic create -f users/get -X POST '$base/graphql' --graphql 'query GetUser($id: ID!) { user(id: $id) { id } }' --variables '{"id": "$userId"}' --operation GetUser --response '200:OK'
```

For a WebSocket endpoint, pass the messages to send. The URL is `ws://` or `wss://` and the method is `GET`. `--ws-message` is `NAME=CONTENT`, repeatable and sent in order, and content that is a JSON object or array goes out as JSON and anything else as text. `--ws-timeout` is how many milliseconds to listen after the last message, 5000 by default. `$name` fills in the message content:

```bash
apic create -f chat/live '$wsBase/live' --ws-message 'subscribe={"channel": "$channel"}' --ws-message ping=ping --ws-timeout 3000
apic send -f chat/live --env dev
```

`apic send` prints the handshake status and headers, then one line per frame, `> name: content` for a message sent and `< content` for one received, and a last line that says `closed by server` or `listened for N ms`. `--json` gives the same as `{"status", "headers", "messages", "closed", "elapsed_ms"}`. `apic check` skips WebSocket contracts and the exports leave them out with a warning.

For a gRPC endpoint, point at the `.proto` and pass the messages. The URL is `grpc://`, `grpcs://`, `http://` or `https://` and the method is `POST`. `--grpc-proto` is a path from the project root, `--grpc-method` is `SERVICE/RPC`, `--grpc-message` is a JSON object, repeatable and sent in order, and `--grpc-timeout` is how many milliseconds the call may take, 5000 by default. `$name` fills in the messages:

```bash
apic create -f echo/repeat '$grpcBase' --grpc-proto protos/echo.proto --grpc-method echo.v1.Echo/Repeat --grpc-message '{"text": "$greeting"}' --response '0:OK'
apic send -f echo/repeat --env dev
```

`apic send` prints the gRPC status code and name, the metadata, then each reply message as JSON. A status other than `0` still exits 0, so read the first line. `--json` gives `{"status", "message", "metadata", "messages", "elapsed_ms"}`. A response `code` in a gRPC contract is the gRPC status, not an HTTP one. `apic check` needs `--unsafe` to call a gRPC contract in a folder run, skips streaming calls, and the exports leave gRPC contracts out with a warning.

`apic create` refuses to overwrite a file. `apic edit` changes only the fields its flags name. Variables are `$name` or `${name}`, filled at send time from `.apic/env/NAME.toml` and `--var`.

## Production-ready contracts

A contract is what client developers build against and what `apic export --openapi` turns into a published spec. Before calling one done, make sure it meets every point below.

- It has a stable `--name` in kebab-case and a `--description` that says what the endpoint does. Without `--name` the name is the file stem.
- The URL starts with `$base`, follows the template's version prefix and writes path parameters inline as `{id}`.
- The success code is the exact one the server returns: 201 for a create, 204 for no body, 202 for accepted work.
- Every error the endpoint can return is documented: 400 or 422 for bad input, 401 and 403 for auth, 404 for a lookup by id, 409 for a conflict, 429 when rate limited. Document only codes the server really returns.
- Every response with a body has a `--response-body` in the same envelope as the rest of the API.
- Example bodies are realistic and complete. Include every field the server returns, with a real value of the right type, such as `"2026-01-31T09:00:00Z"` for a timestamp, `42` for a count and `"usr_8f2k"` for an id. Never `null`, `"string"` or an empty object, because the OpenAPI export infers each field's type from its example.
- Response headers that clients rely on are documented, such as `Location` on a 201, `Retry-After` on a 429 and pagination or rate limit headers.
- Field names, date formats and id formats match the other contracts in the project.
- Flags cannot set a query parameter's `description` or `required` flag. When a query parameter is required or not obvious, set those fields in the contract file, then validate again.
- No real personal data, tokens or keys appear anywhere. Use invented values and `$variables`.

Then prove it:

1. `apic validate --json` passes for every contract.
2. `apic send -f QUERY --env dev --dry-run --json` shows the expected `target` and an empty `undefined`.
3. When a dev server is reachable, `apic check -f QUERY --env dev --json` passes. Report a contract that was never checked against a live server as a draft.

## Importing and exporting contracts

When the user already has an OpenAPI spec or a Postman collection, import it instead of writing contracts by hand:

```bash
apic convert --openapi openapi.yaml --destination imported --json
apic convert --postman MyAPI.postman.json --destination imported --json
apic convert --bruno ./my-collection --destination imported --json
```

`--openapi` takes OpenAPI 3.0, 3.1 or Swagger 2.0, in JSON or YAML, and writes one contract per operation in a folder per tag. Bodies are examples taken from the spec or built from its schemas, so review them before relying on them. Warnings on stderr name what was imported lossily. An import refuses to overwrite existing contracts. Only pass `--force` when the user asked to replace them.

When the project holds a Bruno collection folder, with `bruno.json` or `opencollection.yml` at its root, use `--bruno`. It imports HTTP, GraphQL, WebSocket and gRPC requests in their folders, collection and folder headers, bearer auth, and the environments into `.apic/env`, with secret names in `<env>.local.toml` to fill in. Read every warning and report what was left out: scripts, tests, assertions, non-bearer auth, gRPC requests without a proto file, form-urlencoded and file bodies, and variable names apic cannot substitute. Then run `apic validate --json`.

An imported spec can leave variables for the user to fill. A URL starts with `{{baseUrl}}`, or another server variable, when the spec names no full server, and a security scheme adds a header holding `$token`, `$basic_auth` or `$api_key`. Tell the user which variables need values in their env files, then run `apic validate --json`.

Export contracts to share them with other tools:

```bash
apic export --postman ../api.postman.json --json
apic export --openapi ../openapi.yaml --json
apic export --openapi ../openapi.json --openapi-version 3.1 -f users/ --json
```

`--openapi` writes YAML or JSON by the file's extension, OpenAPI 3.0 unless `--openapi-version 3.1` is given. Its schemas are inferred from the example bodies, so they lack enums, formats and required lists. Say so before the user publishes the document. `-f folder/` exports one folder, and `--env NAME` fills variable values from that env's shared file only, never the local one. Write a `.json` export outside the contracts folder, or apic reads it as a broken contract. An export refuses to overwrite a file, so only pass `--force` when the user asked to replace it. Report export warnings to the user, since they name contracts or responses that were left out.

## Safety rules

- Never pass `--unsafe` to `apic check` unless the user asked for it. It makes folder runs send POST, PUT, PATCH and DELETE requests.
- Never read, print, copy or commit `.apic/env/*.local.toml`. Those files hold secrets. `apic env` and `--dry-run` show what you need without the values.
- Never put a token, password or key in a contract. Use a `$variable` and tell the user which env file needs the value.
- Never run `apic remove` unless the user asked for that contract to be deleted.

## More detail

Run these when the summary above is not enough. Each prints a full reference in Markdown, matching the installed version.

- `apic docs command` covers every command and flag, and what each prints with `--json`.
- `apic docs sending` covers environments, variables, `--dry-run` and reading replies.
- `apic docs contract` covers the contract file format.
