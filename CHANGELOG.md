# Changelog

All notable changes to apic are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.4.0] - 2026-12-20

A desktop app release for Linux. The GUI follows the system's light or dark setting there too, the theme button can go back to the system setting, and each release ships AppImages that update tools can keep current. The CLI and the contract format are unchanged.

### Added

- AppImages of the desktop app for x86_64 and aarch64 on each release, with version metadata, embedded update information and `.zsync` files, so AppManager and AppImageUpdate can update them (#136).
- The desktop app follows the system's light or dark setting on Linux too, through the desktop portal, and changes with it while open. The theme button now goes round system, light and dark, so a manual choice can be undone.

### Fixed

- `apic-gui --desktop-entry` run from an AppImage points the launcher at the AppImage file. It pointed at the temporary mount, which is gone once the app closes.

## [1.3.0] - 2026-12-17

A protocols release. Contracts can now be GraphQL queries, WebSocket exchanges and gRPC calls besides HTTP requests, and `apic convert --bruno` imports Bruno collections. It also fixes the bugs, security issues and slow screens a review of the whole app found: secrets sent to another host on a redirect, unbounded replies, symlinks that led out of the project, edits the GUI lost, and a GUI that slowed down on large JSON replies.

### Added

- gRPC contracts. A `POST` request with a `grpc://`, `grpcs://`, `http://` or `https://` URL can carry a `grpc` body with a `proto` file path, a `service`, an `rpc`, `messages` as JSON objects and a `timeout_ms` limit, 5000 by default. `apic create` and `apic edit` author it with `--grpc-proto`, `--grpc-method`, `--grpc-message` and `--grpc-timeout`. `apic send` loads the proto, makes the call over HTTP/2 and prints the gRPC status, the metadata and each reply as JSON, or the same as JSON with `--json`. The proto and its imports must stay inside the project. `apic check` compares the gRPC status code and the reply with the documented responses and skips streaming calls, and a folder run needs `--unsafe` as for any `POST`. The Postman and OpenAPI exports skip gRPC contracts. The Bruno import now maps gRPC requests that name a proto file, with a warning to check the proto path, and skips those that rely on server reflection. The GUI Body menu offers gRPC with the proto, service, rpc, messages and timeout, and Send shows the status code and the reply JSON in the response pane.
- WebSocket contracts. A `GET` request with a `ws://` or `wss://` URL can carry a `websocket` body with named `json` or `text` messages and a `timeout_ms` listening window, 5000 by default. `apic create` and `apic edit` author it with `--ws-message` and `--ws-timeout`. `apic send` connects, sends the messages in order, listens for the window and prints the transcript, or the same as JSON with `--json`. `apic check` and the Postman and OpenAPI exports skip WebSocket contracts, and the Bruno import now maps WebSocket requests instead of leaving them out. The GUI offers a WebSocket body in the Body dropdown with a message list editor (name, JSON or text, content, add and remove) and a listen timeout, and Send shows the exchange as a text log with status 101.
- `apic convert --bruno <dir>` imports a Bruno collection folder, in the `.bru` or the YAML OpenCollection format, as one contract per HTTP or GraphQL request in the same folders. Collection and folder headers and bearer auth are carried into each contract, and the collection's environments are written to `.apic/env`, with secret names in `<env>.local.toml` to fill in. Scripts, tests, assertions, other auth modes, gRPC requests without a proto file, form-urlencoded and file bodies are left out with a warning. Symlinks that lead out of the collection are not followed. COMMAND.md lists what is mapped.
- GraphQL contracts. A request can carry a `graphql` body with a `query`, `variables` and an operation name instead of a JSON or multipart one. `apic create` and `apic edit` author it with `--graphql`, `--variables` and `--operation`, `apic read` and `apic send --dry-run` show it, and `apic send` and `apic check` post it as the standard JSON envelope with `$name` filled in the variables only. The desktop GUI edits it with a GraphQL option in the body-type dropdown, and Postman and OpenAPI exports carry it.

### Changed

- The GUI shows a contract's name in bold at heading size, with the description on its own line under it, wrapped. The description was cut off at the end of the toolbar.

### Fixed

- A request to another origin after a redirect carries none of the contract's headers. Only `Authorization` and `Cookie` were dropped, so a key such as `X-Api-Key` reached the other host.
- WebSocket and gRPC replies are limited to 50 MiB in total, as HTTP bodies are. A server could fill the memory.
- A gRPC URL error names the URL as the contract writes it, without filled values, so a secret no longer shows in the error or in `--dry-run`.
- A WebSocket call tries every address of its host, so `ws://localhost` reaches a server on IPv4 when the name resolves to IPv6 first.
- A `--timeout` too large to add to the clock is refused. It crashed.
- A query string written in a URL is stored decoded and sent encoded once. `?q=a%20b` reached the server as `a%2520b`.
- Path values are percent-encoded when they are filled in, and path params with a `-` or `.` in their name, such as `{user-id}`, are filled. A URL or header that cannot be sent is refused before connecting, with exit 1. It exited 4 as a network error.
- The Postman export encodes the query values in the raw URL.
- `apic vars --convert --write` keeps the `$` of `${{name}}`, so the converted contract sends the same bytes.
- An undefined `${name}` in a URL is sent as written. It was read as a missing path value and refused.
- The project template and the docs write the auth header as `Bearer $token`. The `{token}` they used is only filled in the URL.
- The GUI draws a large JSON reply or example quickly. It formats and highlights it once and paints only the lines on screen. A 1 MB reply made every frame take about 56 ms.
- The GUI works out a contract's field changes in the git view off the UI thread, and stops redrawing every frame while a git job or a file dialog is open.
- The GUI repair editor and the sidebar selection follow their file by path. After a delete, a create, an import or a branch switch, fixing a broken contract could write over another file.
- The GUI asks about unsaved edits before it creates a request or template, and keeps edits made while a branch switch, pull or merge runs. Both dropped the edits without asking.
- The GUI's stage and discard read file names literally, so discarding a file named `*.json` no longer reverts every file it matches, and the log passes a branch name so it cannot be read as an option.
- The GUI conflict resolver reads the conflict again when the same file conflicts again. It kept the old choices.
- The GUI disables the git buttons while a git job runs, with a Waiting for git hint. A click was dropped without a word.
- `apic convert --openapi` finishes on a spec whose schemas or examples use the same `$ref` many times. The parts of a spec used more than once add at most about 10,000 values to a body, with a warning when parts are left out. It could use all memory.
- A form body from an OpenAPI or Swagger spec is sent as a form.
- `apic convert --postman` imports form-data, `x-www-form-urlencoded` and GraphQL bodies from v1 and v2 collections, which it dropped without a warning, and warns about a file body.
- Text and XML bodies from Postman and Bruno keep their text and get the `Content-Type` those tools send. They were sent as a quoted JSON string.
- `apic send` sends a string body as plain text when the contract's `Content-Type` is not JSON, and an object under `application/x-www-form-urlencoded` as form fields. Both went out as JSON with a false label. The dry run and the Postman export show the same.
- `apic check` validates each contract before sending it. A folder run called a gRPC contract marked `GET` without `--unsafe`.
- `apic check` prints paths relative to the working directory, the form `-f` accepts. They were relative to the project root.
- `apic check` no longer reports a `HEAD` contract with an example body, or a text reply documented as a string, as a mismatch.
- A reply to `HEAD`, or a 204 or 304, marked `Content-Encoding: gzip` is read as an empty body. It failed with exit 4.
- A contract file that is not UTF-8 or is larger than 5 MiB exits 3 as `invalid` from `send`, `check`, `read`, `edit` and `export -f`, as it did from `validate`. It exited 1.
- apic no longer writes `.apic/.gitignore` through a symlink. A symlinked `.gitignore`, which git does not read, is an error.
- apic adds the line `env/*.local.toml` to `.apic/.gitignore` again when a later `!` line could undo it or when the line is indented. Git tracked the local env files in both cases.
- `apic skill --install` no longer writes outside the project through a symlink. Links inside the project still work, and `--global` follows links in the home directory.
- `apic edit` and the GUI keep the keys of a contract they do not know, at every level, and write numbers in bodies as they were written. Before, unknown keys were dropped and an integer past 64 bits was rounded.
- `apic validate` no longer reports a template header marked `"required": false` as missing.

## [1.2.1] - 2026-11-30

An agent skill release. The skill that `apic skill` prints and installs now has the agent set up the project template before writing contracts, and lists the checks a production-ready contract must pass. The CLI, the GUI and the contract format are unchanged.

### Changed

- The agent skill now has the agent set up the project template before writing contracts, and lists what a production-ready contract needs: exact success and error codes, complete realistic example bodies, documented response headers, and a validate, dry-run and check pass before calling it done.

## [1.2.0] - 2026-11-23

An import and export release. apic now reads OpenAPI 3.0, OpenAPI 3.1 and Swagger 2.0 specs, and writes contracts back out as Postman collections and OpenAPI documents, from both the CLI and the desktop GUI. The GUI is now built from one shared set of components, so its text, buttons, menus and inputs look the same on every screen. The contract format is unchanged, so existing projects need no migration.

### Added

- `apic convert --openapi <file>` imports an OpenAPI 3.0, OpenAPI 3.1 or Swagger 2.0 spec, in JSON or YAML, as one contract per operation, in a folder per first tag and named from the `operationId`. Bodies come from the spec's examples, or are built from the schemas with local `$ref`s followed, including `$ref`s inside example values. Several named examples under one status become separate responses. The URL uses the operation, path or document server, with server variables filled from their defaults or kept as apic variables when the default is empty. An operation's security scheme adds an `Authorization: Bearer $token`, `Basic $basic_auth` or API key header. COMMAND.md lists what is mapped and what warns.
- `apic export --postman <file>` writes contracts as a Postman Collection v2.1: folders become Postman folders, contracts become requests, and documented responses become saved examples. `$name` variables become `{{name}}` and `{id}` path params become `:id`. `-f` exports one contract or a folder, and `--env` fills the collection variables from that environment's shared file only, so local secrets are never exported.
- `apic export --openapi <file>` writes contracts as an OpenAPI 3.0 document, or 3.1 with `--openapi-version 3.1`, in YAML or JSON by the file's extension. Each body is exported as its example plus a schema inferred from it. Leading URL variables become server variables, `Authorization` headers become security schemes, and a status documented more than once becomes named examples. Exporting GitHub's REST spec after importing it and importing it again gives back all 1281 contracts unchanged.
- The GUI project menu has Import and Export submenus, each with Postman collection and OpenAPI spec. Export writes the open project to a file you choose, with variable values from the selected environment's shared file.

### Changed

- The git diff opens a changed contract on its field changes. "Show field changes" is now checked by default, and unchecking it shows the line diff.
- The GUI Templates section moved from the bottom of the sidebar to the top, under the Contracts and Changes switcher, and its list scrolls once it holds more than about six templates.
- Every GUI dropdown now shares one look: menu dropdowns all end in a `⌄` caret, including the git log's Branch, User, Date and Paths filters, which had none, and the Contracts/Changes switcher highlights the view you are on. The git log's text and path filter boxes use the same bordered input as the dialogs.
- The agent skill now covers importing with `apic convert --openapi` and `--postman` and exporting with `apic export --postman` and `--openapi`, including when to pass `--force`, which variables an import leaves for the user to fill, and that exported OpenAPI schemas are inferred. Run `apic skill --install` again to update an installed copy.

### Fixed

- `apic convert --postman` now keeps request descriptions stored on the request, as Postman's own exports write them, query param descriptions, and response headers.

### Packaging

- Flatpak: the app now builds on the `org.freedesktop.Platform` 26.08 runtime, up from 25.08, and the manifest pins its git source to the release commit as well as the tag.
- winget: `submit.ps1` takes `ReleaseNotes` from this changelog's section for the version when the GitHub release has no notes.
- Copr and Debian: `release.sh` scripts build and upload a release, and Launchpad uploads for the Ubuntu PPA are signed with a new OpenPGP key.

## [1.1.0] - 2026-11-15

A CLI release for scripts, CI and AI coding agents. Every command can print JSON, exit codes now tell failures apart, `apic check` tests a live server against its contracts, `apic send --dry-run` previews a request without revealing secrets, and apic ships an agent skill. apic is also on Homebrew and has an MSIX for the Microsoft Store. The GUI and the contract format are unchanged, so existing projects need no migration.

### Added

- `--json` on every command. It can go before or after the subcommand, and the command then prints exactly one JSON document on stdout: its result, or `{"error": {"kind", "message"}}` on failure. Nothing is coloured, and warnings stay as text on stderr. `send --json` returns the status, reason, time, headers and body, with JSON bodies as JSON values, other text as a string and binary bodies as base64. COMMAND.md lists what each command prints.
- `apic check` sends contracts and compares each live response with the documented ones. The status must be documented, and the body must match the example's shape: every example key present, JSON types equal, and `null` matching anything. Required response headers must be present. It takes `-f` for one contract or a folder ending in `/`, or checks the whole project with no query, plus `--env`, `--var`, `--status` and `--timeout`. Folder and project runs send only GET, HEAD and OPTIONS contracts unless `--unsafe` is given, and report the rest as skipped. A mismatch exits 5 and lists each difference with a JSON path.
- `apic send --dry-run` prints the request `send` would build and sends nothing: the target server, method, URL, headers and body, or one line per multipart part. Every variable value shows as `$name`, so env files never leak into a terminal, a log or an agent's context. Undefined variables are listed, and the dry run refuses wherever `send` would, with the same message.
- An agent skill for AI coding agents. `skills/apic/SKILL.md` in the [Agent Skills](https://agentskills.io) format teaches Claude Code, Codex, Antigravity, Cursor, pi and Hermes to find, preview, send and check contracts safely, without reading `.apic/env/*.local.toml`. `apic skill` prints it, and `apic skill --install` writes it into the project's `.agents/skills/apic/` and `.claude/skills/apic/`. With `--global` it goes to `~/.agents`, `~/.claude`, `~/.gemini/config` and `~/.hermes` instead. `npx skills add rizukirr/apic` installs the same file.
- `apic docs command|sending|contract` prints COMMAND.md, SENDING.md or CONTRACT.md as built into the binary, so the reference always matches the installed version and works offline.

### Changed

- Exit codes now tell failures apart: 1 for usage, setup and file errors, 2 when no contract or template matches a query or several do, 3 for an invalid contract (including `validate` failures), 4 for a network failure, and 5 for a `check` mismatch. In 1.0.0 every failure exited 1, so scripts that test for a non-zero exit need no change.

### Packaging

- Homebrew: `brew install rizukirr/tap/apic` installs the CLI and `brew install --cask rizukirr/tap/apic-gui` the desktop app on macOS, from the `rizukirr/homebrew-tap` tap.
- Microsoft Store: the `msix.yml` workflow builds an unsigned MSIX of the GUI for Store submission. The MSI stays for winget.
- winget: submissions now set `License` and `ReleaseNotes`, and the manifests carry a `PrivacyUrl`.

## [1.0.0] - 2026-11-08

The first stable release. The desktop GUI now covers the whole loop of working on API contracts in git: edit a contract, send it, review and commit the change, pull, merge and resolve conflicts, and read the history with the new git log panel. The CLI moves to curl-style `create` and `edit`, gains `apic send` with environments, and apic is now licensed under GPL-3.0-only. The contract format is unchanged, so existing projects need no migration.

### Added

- **Git log panel.** The clock button next to the branch dropdown opens a resizable log at the bottom of the window, remembered across launches. It shows a branch's commits with a painted graph, ref labels, author and date, 500 at a time with Load more, and filters by text or hash, branch, user, date range and path. Clicking a commit lists its changed files, and clicking a file shows that commit's diff in the main area. Right-click a commit to copy its hash or revert it after a confirmation. A conflicting revert lands in the conflict resolver.
- **Merge conflict popup.** When a git status finds a file newly conflicted, whether from a Pull or Merge in the branch menu, from git outside the app, or on opening a project mid-merge, a popup lists every conflicted file so the conflict is not missed. OK closes it until another file becomes conflicted.
- **New request and New template without a project.** With no project open, the sidebar's `+` and the Templates section's `+` ask for a folder first, set it up as a project unless it already is one, open it, and then show the dialog. Before, the dialog opened and Create only said "no project".
- **Pull and merge from the GUI branch dropdown.** Each branch has a ⋮ button with Pull, Merge and Delete. It replaces the right-click menu, which closed the dropdown and never showed. Pull lists remote branches and fetches every remote before merging, Merge lists local and remote branches, and both confirm in a popup naming the two branches. A branch that is not checked out is checked out first. Conflicts land in the conflict resolver, and both are refused while a contract has unsaved edits.
- **Sending from the GUI.** The Send button in the URL bar, or Ctrl+Enter (Cmd+Enter on macOS), sends the open contract as shown, unsaved edits included, with a 30 s timeout, and Cancel drops the reply. The environment dropdown in the app bar picks an environment per project, and every send reloads it from disk. A `{name}` path param the environment leaves empty is asked for in a popup. The right pane switches between the documented Examples and the Live reply with its status, time, size, body and headers. The URL bar and values colour `$name`, `${name}`, `{{name}}` and `{name}`, in the warning colour when the selected environment does not define the name.
- **`apic send`, environments and variables.** `apic send -f <query>` sends a contract's request and prints the response body, with `--env <name>`, `--var NAME=VALUE`, `-i` and `--timeout`. `$name`, `${name}` and `{{name}}` are filled from `.apic/env/<name>.toml`, overlaid by the gitignored `<name>.local.toml`. `apic env` lists the environments without printing values, and `apic vars --convert [--write]` rewrites `{{name}}` to `$name`.
- **JSON syntax highlighting in `apic read`.** Request and response bodies are coloured by token on a terminal: keys blue, string values green, numbers yellow, `true`, `false` and `null` magenta, and punctuation dim, using the terminal's own basic colours. Piped or redirected output stays plain.
- `apic read` and `apic list` honour `NO_COLOR`: when it is set and not empty, no colour is written even on a terminal.

### Changed

- **New app icon.** The green flame is now a blue flame, in the window, the Linux launcher, the Windows installer and the macOS bundle.
- **apic is now licensed under the GNU General Public License, version 3 only (GPL-3.0-only)**, replacing the MIT License, starting with this release. `LICENSE`, the crate manifests, the Windows installer's license page and the AUR, Copr, Debian, Flatpak and winget metadata all say so. Releases up to and including 0.5.1 were published under MIT and stay available under it.
- **Curl-style CLI authoring (breaking).** `apic create -f <file> [<url>] [flags]` now writes a contract in one command instead of opening an editor. It seeds from the project template (`--use-template` picks one, and with several templates `convention.json` is used), defaults the name to the file stem, appends `.json` when missing, never overwrites, and prints `created <path>`. The new `apic edit -f <query> [<url>] [flags]` changes only the fields it is given and prints `updated <path>`. Both take the same flags: `-X` for the method, a URL whose query string is split into query params, `-H 'Name: value'` to add or replace a header and `-H 'Name:'` to remove one, `-d` with text, `@file` or `@-`, `-F name=value` or `name=@file[;type=mime]` for multipart parts, `--response CODE:DESC`, `--response-body CODE BODY`, `--response-header CODE HEADER`, `--name` and `--description`. A `-d` on a multipart body or a `-F` on a JSON body fails and points at `apic open`, a `--response-body` or `--response-header` for a missing code fails and points at `--response`, and nothing is written on any error.
- **`apic open` always uses your editor.** It opens the contract in `-e`, then `$VISUAL`, then `$EDITOR`, then `vi`, so the `-e` flag no longer switches away from a built-in editor.
- **The TUI editor and the inline picker are gone.** An ambiguous name in `open`, `edit`, `remove` or `--use-template` now fails and lists the candidates instead of prompting, and `apic create` no longer prompts for a template when several exist. `apic remove` still asks `y/N` on a terminal, and the new `-y`/`--yes` skips the question.
- The `ratatui` and `ratatui-textarea` dependencies were dropped with the TUI. `crossterm` stays, since it colours `apic read` and `apic list` output.

## [0.5.1] - 2026-08-27

A packaging release on top of 0.5.0, plus one change to how the git panel presents a diff. The CLI, the TUI, and the contract format are unchanged, so existing projects need no migration. The packaging work makes apic installable from `apt` on Ubuntu, which required moving the GUI back one egui release.

### Added

- **Debian source package for Launchpad.** `packaging/debian/` builds `apic` and `apic-gui` as native `.deb` packages for Ubuntu 26.04 on amd64 and arm64, published through the PPA `ppa:rizukirr/apic`. Unlike the AUR and Copr packages, which ship prebuilt binaries, Launchpad compiles from source on builders with no network access, so `release.sh` vendors all 566 crate dependencies into the orig tarball and verifies the vendor tree is internally consistent before writing it. `apic-gui` now declares the `git` runtime dependency it has always needed.
- **MSRV guard in CI.** A new `msrv` job builds and tests the workspace on the minimum supported Rust version, so a routine dependency update cannot silently push the project past what the Ubuntu archive can compile.

### Changed

- `eframe` and `egui_extras` moved back to 0.35, and the declared MSRV dropped from 1.97 to 1.92. `epaint 0.36.1` requires Rust 1.95, while Ubuntu 26.04 ships 1.93 as its newest archive toolchain, which put the desktop GUI out of reach of the current LTS. The downgrade needed no source change and the full test suite passes on 1.92.
- **The git panel opens a changed contract on its field list**, rather than on the whole file with the changed lines tinted. The checkbox that used to read `Show changed fields` now reads `Show raw diff` and gives git's own output, with hunk headers and `+`/`-` markers, instead of the entire file. It stays where you put it when you click a different file, rather than resetting each time. Anything the field list cannot describe, a non-contract file, an untracked file, or a change that is only formatting, falls through to the diff, so a selection never lands on an empty pane.

### Fixed

- The git panel's diff renderer kept only the first hunk header and printed every later one a character short. It now keeps the markers git emits and colors each `@@` header, so a diff touching two places in a file reads correctly.

### Packaging

- The AUR `apic-bin` PKGBUILD and `.SRCINFO`, the Copr `apic.spec`, the winget manifests for `rizukirr.apic` and `rizukirr.apic-gui`, and the Flatpak manifest and metainfo were synced to the 0.5.1 artifacts and checksums. The winget GUI ProductCode was refreshed to the value baked into the 0.5.1 MSI, since `apic-gui/wix/main.wxs` declares `Product Id='*'` and so mints a new one on every build. The Launchpad source package gained a `0.5.1-1~resolute1` changelog entry.

## [0.5.0] - 2026-08-25

A feature release on top of 0.4.1. The CLI, the TUI, and the contract format are unchanged, so existing projects need no migration. Everything new lives in the desktop GUI, which gained a git panel, and that panel is the headline: status, staging, commit, branch switching, branch creation and deletion, and merge conflict resolution, all built on top of a restructured `apic-gui` codebase.

### Added

- **Git panel in the desktop GUI.** A new Git sidebar tab shows the working tree's status, nested by folder, with a dirty indicator on the tab and per-file symbol buttons for staging. A worker thread keeps status current, the central panel renders a diff for the selected file (including the content of untracked files, not just a field list), and stage, unstage, discard, and commit actions are wired to a git service layer built on the porcelain v2 status format.
- **Branch support.** List, switch, create, and delete branches from a branch row in the git panel. Switching guards against unsaved edits and reconciles open contracts against the new branch's state, and the branch list stops retrying indefinitely when a fetch comes back empty.
- **Merge conflict resolution.** Conflicted files get their own sidebar section. A conflict parser renders each conflict block as a colorized diff with a live preview of the resolved result, whole-file take-ours, take-theirs and resolve actions sit in the file's header row, and resolving a conflict writes the merged content and stages it.
- **Semantic diff for contracts.** Git status for a contract file is summarized field by field (what actually changed in the JSON) rather than shown as a raw text diff.

### Changed

- **`apic-gui` restructured into `app`, `features`, and `ui` layers.** `main.rs` was split into app modules, `ContractsState` and `ShellState` were extracted from `App`, the sidebar and central panel frames moved into a shell, `ui/widgets.rs` became `ui/components` plus `ui/focus`, and `ui/theme.rs` became separate token modules for colors, spacing, and typography. Item visibility was narrowed throughout to what callers actually need.
- **A suite of git wiring tests was added**, including an `App` test fixture and a bounded settle helper, and it pinned (then fixed) several defects in git status and staging that unit tests on individual functions had not caught.
- The top bar now reads as a menu bar (New, Open, Import) rather than a row of filled buttons, and the sidebar's tab row and header are visually unified with it.

### Fixed

- Scope paths are resolved through symlinks before comparison, closing a case where a symlinked directory made the git panel treat in-scope files as out of scope.
- Unstaging an untracked file works correctly, instead of leaving it staged.

### Documentation

- README documents the new git panel.

### Packaging

- The AUR `apic-bin` PKGBUILD and `.SRCINFO`, the Copr `apic.spec`, the winget manifests for `rizukirr.apic` and `rizukirr.apic-gui`, and the Flatpak manifest and metainfo were synced to the 0.5.0 artifacts and checksums. The winget GUI ProductCode was refreshed to the value baked into the 0.5.0 MSI, since `apic-gui/wix/main.wxs` declares `Product Id='*'` and so mints a new one on every build.

## [0.4.1] - 2026-07-30

A maintenance release on top of 0.4.0. No contract format changes and no new
commands, so 0.4.0 projects work as they are. The bulk of the work is the
eframe/egui 0.35 upgrade behind the desktop GUI, a dependency refresh across the
workspace, and a higher minimum supported Rust version.

### Changed

- **Desktop GUI now builds on eframe/egui 0.35** (up from 0.33.3), including the
  Windows wgpu renderer feature. The upgrade required following three breaking
  changes in egui:
  - `eframe::App` no longer exposes `update(&mut self, ctx, frame)`. The GUI
    implements `ui(&mut self, ui, frame)` instead, so the root of the app is a
    `Ui` with no margin or background rather than a `Context`. Panels attach to
    that `Ui`, while the file dialogs and modals keep working off the `Context`
    reached through `ui.ctx()`.
  - `TopBottomPanel` and `SidePanel` are replaced by the unified `egui::Panel`
    (`Panel::top`, `Panel::bottom`, `Panel::left`), and the sidebar's
    `default_width`/`min_width` become `default_size`/`min_size`. Nested panels
    use `show` rather than `show_inside`.
  - `TextEdit::frame(bool)` is replaced by `TextEdit::frame(egui::Frame)`, so
    every frameless inline input now passes `egui::Frame::NONE`.
- **The neon theme is installed for every egui theme variant.** egui 0.35 dropped
  the single global `Context::set_style` in favour of per-theme styles, so
  `apply_theme` uses `all_styles_mut`. The dark monospace palette holds no matter
  what the host OS reports as its light/dark preference.
- **Minimum supported Rust version raised to 1.97**, declared uniformly across
  `apic-cli`, `apic-core`, and `apic-gui`. The previous floor across all three
  crates was 1.88. One version for the whole workspace means any toolchain that
  builds one crate builds all of them.
- **Dependencies refreshed and pinned to the patch level.** `clap` 4.6.1 to
  4.6.4, `serde` 1.0.228 to 1.0.229, `serde_json` 1.0.150 to 1.0.151, plus
  explicit patch floors for `libc` (0.2.189), `ratatui` (0.30.2), and
  `ratatui-textarea` (0.9.2) that were previously loose minor requirements.
- CI and release workflows use `actions/checkout@v5` instead of `v4`, and the
  runner images were refreshed.

### Fixed

- `egui_extras`' frame cache now returns an owned value in the JSON syntax
  highlighter, matching the 0.35 API and keeping the cached layout job valid for
  the rest of the frame.
- The GUI frame-timing test drives the app through `Context::run_ui` instead of
  the removed `Context::run`, so it exercises the same root `Ui` path that
  eframe hands the real app.

### Documentation

- `apic_core::fuzzy::fuzzy_find`'s example is a real, compiled doctest rather
  than an ` ```ignore ` block, so the documented usage is verified on every test
  run.
- Rewrote the Flatpak packaging guidance in `packaging/flatpak/README.md` to
  match the current update flow.

### Packaging

- The AUR `apic-bin` PKGBUILD and `.SRCINFO`, and the Copr `apic.spec`, were
  synced to the 0.4.0 artifacts and checksums.

## [0.4.0] - 2026-07-06

A large release: a simplified, breaking contract format plus full redesigns of
both the TUI and the desktop GUI editors around it.

### Changed

- **Contract format (breaking).** The request URL is now a single free-form
  string (`"url": "https://api.example.com/v1/users/{id}"`) with inline `{name}`
  path tokens, replacing the old structured URL object. Query parameters are
  `{ name, value, description, required }`, both query parameters and headers
  gain a `required` flag, and each response can carry its own `headers`. A
  request body is the raw JSON payload written directly under `request`, and a
  response body is written under the response's `schema` key. The old
  `type`/`schema` field-level model and the `{ "example": ... }` body wrapper are
  gone.
- User-facing messages use commas instead of semicolons and em-dashes.
- **TUI editing, redesigned.** The endpoint header is one inline-editable
  ` METHOD url` line; the method is chosen from a picker popup instead of cycling.
  `QUERY` and `HEADERS` are `NAME/VALUE(/DESCRIPTION)` tables. `RESPONSE` is a
  `code - title` tab strip: `a` opens a `Status / Short Description` form and then
  the JSON editor, `e` edits a tab's status/title (or opens the editor on its
  body), and `d` removes a response. The JSON editor saves with `Ctrl-S`, cancels
  with `Esc`, and pretty-prints with `Ctrl-P`; saving an empty body removes its
  response.
- **Desktop GUI, redesigned.** A single tabbed editor (Overview, Headers, Query,
  Request, Response) with a line-numbered JSON editor, metadata tables carrying a
  Required/Optional chip, editable response-code tabs, frameless inline inputs,
  and a calmer green theme.

### Added

- The HTTP method is selected from a **dropdown** in the GUI (and a picker popup
  in the TUI) listing all methods, rather than cycling one click at a time.
- A `required` flag on request headers and query parameters, surfaced across the
  CLI/TUI/GUI, the Postman converter, and the project template.
- Response-level `headers`, editable in both the TUI and the GUI.
- `apic convert --postman` gains a `--force` flag to overwrite contracts that
  already exist. The default still refuses (erroring on an existing file), and
  the error now points to `--force`.
- Refreshed bundled `example/` project (`authentication/` and `profile/` sets).

### Removed

- The structured body schema, `type`, field `schema`, typed fields, `properties`,
  `file`/`accept` parts, and `object[]` array bodies, along with the structured
  URL object. Request and response bodies are now raw JSON payloads (the request
  written directly under `request`, a response under `schema`).
- `apic read --example` (bodies are already example-only) and the TUI schema
  generate/infer keys, which no longer have a schema to operate on.

### Fixed

- GUI: the sidebar method badge now refreshes when a contract is saved.
- GUI: warn when installing a per-user launcher entry would duplicate an existing
  system-wide `apic` entry.
- TUI: numerous editing-correctness fixes (method focus on the url line, modal
  key handling after close, selected response-tab text color, empty-row cleanup).
- Windows: statically link the MSVC CRT so binaries run without VCRedist, and
  install `apic-gui.exe` at the MSI root so winget resolves the executable.

## [0.3.6] - 2026-06-30

### Added
- Windows: `apic-gui` now ships as an MSI installer (via winget) that adds an
  **apic** entry to the Start menu and an uninstaller in Settings → Apps.

### Fixed
- Windows: `apic-gui` uses the wgpu (DirectX) renderer, so it launches in
  environments without an OpenGL driver (VMs, RDP, fresh installs) where the
  previous OpenGL backend failed to open a window.

## [0.3.5] - 2026-06-24

### Added
- `apic-gui` renders JSON request/response examples with syntax highlighting, in
  both the read-only view and the editable body editor.
- Generate a body's schema from its example JSON (the inverse of generating an
  example from the schema): a "generate schema from example" button in
  `apic-gui`, and the `G` key in the TUI, with each field's type inferred from
  its value.
- TUI `e` key to edit a body's example directly, so an example can be written
  even when the schema is empty (then `G` infers the schema from it).

### Changed
- The TUI keeps a body's example visible when its schema is empty, so the
  example stays reachable and editable.

## [0.3.4] - 2026-06-22

### Added
- `apic-gui` new-file and new-template dialogs submit on Enter (not only the
  Create button) and auto-focus the name input the moment the dialog opens.
- Newly created contracts and templates open immediately in the central editor,
  with no extra click.
- A `+ field` button at the bottom of each nested object in the schema editor.

### Changed
- Contract creation rules in `apic-gui`: a trailing slash creates a folder,
  otherwise a contract file is created with `.json` appended when omitted (so a
  bare `logout` becomes `logout.json`).
- Template names already ending in `.json` no longer get a duplicate extension.
- Extracted the `apic-gui` layout, widgets, and theme into a `ui` module so the
  presentation lives apart from app state.

### Fixed
- Restored the response tabs and the add-response button in the schema editor,
  including in preview mode.

## [0.3.3] - 2026-06-21

### Added
- `apic-gui` can collapse its sidebar: a top-bar button toggles the sidebar, the
  collapsed sidebar (and its search) is skipped from rendering to give the
  editor more room, and the open/closed state is tracked via a `sidebar_open`
  flag and `ToggleSidebar` action.
- `apic-gui` schema editor now lets you edit field descriptions in request and
  response schemas, and request/response templates are editable.

### Changed
- New responses default to HTTP status code `200`, with a clearer error message
  for invalid codes.
- Invalid GUI inputs are flagged via an explicit error state, and the response
  code label is centered.
- Reworded the CLI `about` / `long_about` help text for clarity.
- Removed the search icon from the GUI search field.

### Fixed
- Editing a contract and then cancelling now restores the original contract
  data instead of keeping the partial edits.

## [0.3.2] - 2026-06-20

### Changed
- `apic-gui` adopts the flatpak app id (`FLATPAK_ID`) as its window app id when
  running inside a Flatpak, so the compositor associates the window with the
  installed desktop entry (correct icon and name). Behavior is unchanged outside
  Flatpak.

### Packaging
- Distribution packaging added: AUR (`apic-bin`), Fedora COPR (`apic-cli` /
  `apic-gui`), winget (`rizukirr.apic` / `rizukirr.apic-gui`), and a Flathub
  Flatpak manifest (`io.github.rizukirr.apic`).

## [0.3.1] - 2026-06-19

### Added
- `apic-gui --desktop-entry` registers the GUI in the Linux application launcher
  (writes a `.desktop` file and icon into the per-user XDG data dir, pointing at
  the running binary). Useful after `cargo install apic-gui`, which otherwise
  only puts the binary on `PATH`.

## [0.3.0] - 2026-06-18

### Added
- `apic-gui`, a styled desktop GUI front-end for browsing and editing contracts,
  built on the shared core. Published to crates.io (`cargo install apic-gui`)
  and shipped as prebuilt binaries on tagged releases.

### Changed
- Refactored the project into a workspace: the contract model and logic now live
  in the `apic-core` crate, shared by both the CLI/TUI (`apic`) and the GUI so
  the two cannot drift. `apic-core` is published to crates.io.

## [0.2.4] - 2026-06-16

### Added
- `apic validate` now checks each contract for conformance against
  `.apic/template.json`, in addition to schema validation. The template is
  treated as a partial: only the sections it declares are enforced. Checks cover
  headers (names, case-insensitive), `url.protocol`/`url.host` (exact values),
  `url.path`/`query`/`variable` (declared segments and names present), and
  `request`/`responses` schema field names (recursing into nested `properties`;
  responses matched by code). `.apic/` is excluded from the validate scan so a
  partial template is not itself validated as a contract (#23).

### Security
- Path confinement is now symlink-aware. `confine_to_dir` rejects a path whose
  component is a symlink, closing a bypass where a symlinked directory or file
  inside the working directory could redirect `apic create`, `convert
  --destination`, or `remove` to write or resolve outside the configured root
  (#22, #24).
- Absolute paths in command output now collapse the user's home directory to
  `~`, so the `Created` line and error messages no longer disclose the username
  or full filesystem layout. Paths outside home are left intact (#25).

### Changed
- Tightened item visibility across the crate (`pub` narrowed to `pub(crate)`,
  single-module helpers made private) and enabled the `unreachable_pub` lint as
  a guardrail. No behavior change (#26).

## [0.2.3] - 2026-06-15

### Changed
- The default schema view now renders `(none)` whenever a request or response
  has no schema, in both `apic read` and the TUI viewer. Previously it fell back
  to printing the example payload; example payloads remain available via
  `apic read -e` (#20).
- `apic open --template` now seeds the editor the same way `apic create` does —
  the project template's own values layered over a blanked built-in structure —
  instead of merging `.apic/template.json` onto the full built-in default. The
  template's schema is preserved while the built-in's placeholder headers,
  schema fields, and examples are no longer pulled in; only the built-in's
  scalar `name`/`description`/`url` defaults fill in when the template omits
  them (#20).

## [0.2.2] - 2026-06-13

### Added
- `apic convert --postman <file> [--destination <dir>]` — import a Postman
  collection (v1.0.0 / v2.0.0 / v2.1.0, auto-detected) as per-endpoint
  contracts, mirroring the collection's folder nesting at any depth.
  `--destination` is optional and defaults to the working directory; paths are
  confined to it and existing files are never overwritten.
- Recursive folder validation: a `validate` query ending in `/` (e.g.
  `apic validate -f auth/`) validates every contract under that folder.
- `HEAD` and `OPTIONS` are now first-class HTTP methods — in contracts, the
  `read`/`validate` rendering, and the TUI method cycler. `apic convert` maps
  them natively; a method apic still does not model (`TRACE`, `CONNECT`, custom
  verbs) is imported as `GET` with a warning so nothing is downgraded silently.

### Changed
- The long flag `--filename` is renamed to `--find` on `read`, `open`,
  `remove`, and `validate` (the short `-f` is unchanged; `create` keeps
  `--filename` since it names a new file).
- `validate` prints contract paths with forward slashes on every OS.

## [0.2.1] - 2026-06-13

### Fixed
- `apic open --template` no longer fails to launch the TUI. The partial
  `.apic/template.json` is now merged onto the built-in default before it is
  parsed, so a template missing required fields (e.g. `name`) opens correctly
  (#15).

## [0.2.0] - 2026-06-13

### Added
- Interactive authoring TUI — the default surface for `apic create` and
  `apic open`. Edit contracts in place: inline text cells, enum cycling, and
  boolean toggles; an inline JSON example editor (generate one from the schema
  with `g`); nested schema editing; response editing; selectable section titles;
  `Tab`/`Shift-Tab` cell navigation; and accurate unsaved-changes detection. The
  external editor remains available behind `--editor`.

### Changed
- `apic create` seeds builtin scalar defaults and empty arrays, so a fresh
  contract is valid and ready to edit.
- Upgraded to ratatui 0.30 (via ratatui-textarea), consolidating on
  crossterm 0.29.

## [0.1.1] - 2026-06-09

### Added
- `apic validate --template` — validates the project's `.apic/template.json`
  (as merged onto the built-in default), printing `ok`/`FAIL` and exiting
  non-zero on failure. Mutually exclusive with `--filename`.

### Changed
- `apic create` now aborts with an error (writing nothing) when
  `.apic/template.json` exists but is invalid, instead of silently falling back
  to the built-in template. The zero-config path (no project, a missing template
  file, or a freshly seeded template) is unchanged.

## [0.1.0] - 2026-06-09

First crates.io release. Adds interactive resolution, tree output, project
templates, an editor flag, and a `remove` command on top of the betas.

### Added
- `list` renders contracts as a box-drawing tree on terminals, with fuzzy-match
  highlighting; piped/non-TTY output stays flat for scripts.
- Interactive picker that prompts you to choose when a contract name is ambiguous,
  wired into `read`, `open`, and `validate -f`.
- `--editor <cmd>` flag to choose the editor per invocation, replacing the editor
  setting in config.
- `.apic/template.json` is seeded on `init` and used by `apic create`; supports
  partial template merge so you only override the fields you set.
- `open --template` to open the project template directly.
- `remove` command to delete a contract.
- `init` now recovers a partially-initialized project instead of erroring.

### Changed
- Contract `url` restructured into a `url` object (base + path + query + variables).
- `init` template seeding is best-effort and no longer blocks initialization.
- Contract paths are displayed and stored with forward slashes on every OS, so
  the committed `working_dir` and contract references stay portable across
  Windows, macOS, and Linux.

## [0.1.0-beta.2] - 2026-06-04

### Added
- `read --example` and example payloads rendered beneath the schema tables.

### Changed
- Dropped the `author` field from crate metadata.

## [0.1.0-beta.1] - 2026-06-04

Initial beta release.

### Added
- Core commands: `init`, `config`, `create`, `list`, `read`, `validate`, `open`.
- Contracts stored as plain per-endpoint JSON files, designed to be diffed and
  reviewed in git.
- Security hardening: path confinement, file-size cap, output sanitization.
- SIGPIPE handling so piped output (e.g. `apic read | head`) exits cleanly.
- CI (fmt, clippy, build, test) and unit + end-to-end test suites.
- MIT license.

[Unreleased]: https://github.com/rizukirr/apic/compare/v1.4.0...HEAD
[1.4.0]: https://github.com/rizukirr/apic/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/rizukirr/apic/compare/v1.2.1...v1.3.0
[1.2.1]: https://github.com/rizukirr/apic/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/rizukirr/apic/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/rizukirr/apic/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/rizukirr/apic/compare/v0.5.1...v1.0.0
[0.5.1]: https://github.com/rizukirr/apic/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/rizukirr/apic/compare/v0.4.1...v0.5.0
[0.4.1]: https://github.com/rizukirr/apic/compare/v0.4.0...v0.4.1
[0.4.0]: https://github.com/rizukirr/apic/compare/v0.3.6...v0.4.0
[0.2.4]: https://github.com/rizukirr/apic/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/rizukirr/apic/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/rizukirr/apic/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/rizukirr/apic/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/rizukirr/apic/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/rizukirr/apic/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/rizukirr/apic/compare/v0.1.0-beta.2...v0.1.0
[0.1.0-beta.2]: https://github.com/rizukirr/apic/compare/v0.1.0-beta.1...v0.1.0-beta.2
[0.1.0-beta.1]: https://github.com/rizukirr/apic/releases/tag/v0.1.0-beta.1
