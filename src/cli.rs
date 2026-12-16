//! Command-line interface: argument parsing and subcommand handlers.

use crate::flags::{AuthorFlags, apply_flags};
use crate::output::{self, CliError, ErrorKind};
use crate::render::{render, sanitize, use_color};
use crate::tree;
use apic_core::config::{Config, InitOutcome, find_apic_dir, read_config_file};
use apic_core::edit::EditModel;
use apic_core::file::{confine_to_dir, home_relative, read_file, to_slash};
use apic_core::fuzzy::{fuzzy_find, fuzzy_match_path};
use apic_core::json::{json_get, load_for_edit, scan_json_file};
use apic_core::template::list_templates;
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

/// Top-level CLI parser for the `apic` binary.
#[derive(Debug, Parser)]
#[command(name = "apic")]
#[command(version = env!("CARGO_PKG_VERSION"))]
#[command(author = "rizukirr")]
#[command(
    about = "A lightweight, Git-friendly tool for designing and collaborating on API contracts "
)]
#[command(
    long_about = "A Free, Full Open Source Git-able api contract tools. Apic stores your API contracts as plain JSON in your repo, so they're diffable, reviewable, and versioned like any other code. No paywalled seats or separate workspaces, if a teammate can clone the repo, they can collaborate on the contract."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Print one JSON document on stdout: the command's result, or
    /// `{"error": {"kind", "message"}}` on failure.
    #[arg(long, global = true)]
    json: bool,
}

/// The subcommands accepted by `apic`.
#[derive(Debug, Subcommand)]
enum Commands {
    /// Change project settings in `.apic/config.toml`.
    ///
    /// Each flag is optional; given together they are all applied. With no
    /// flags, nothing changes.
    Config {
        /// Set the contracts working directory, relative to the project root
        /// (the directory must already exist).
        #[arg(long, value_name = "DIR")]
        set_dir: Option<String>,
    },

    /// Initialize an apic project in the current directory.
    ///
    /// Creates `.apic/config.toml`. Run this once at the root of your repo.
    Init {
        /// Folder that holds your contract files, relative to here. Defaults to
        /// the current directory.
        #[arg(long, value_name = "DIR")]
        set_dir: Option<String>,
    },

    /// List discovered contract files under the working directory.
    List {
        /// Show only contracts whose path fuzzy-matches this query, best match
        /// first (e.g. `--filter user` matches `user/user.json`).
        #[arg(long, value_name = "QUERY")]
        filter: Option<String>,

        /// Print absolute paths (`true`) or paths relative to the working
        /// directory (`false`, the default).
        #[arg(long, value_name = "BOOL", default_value_t = false, action = clap::ArgAction::Set)]
        absolute: bool,
    },

    /// Render a contract as formatted, colorized tables.
    ///
    /// The filename is resolved flexibly: an exact path (`user/user.json`), the
    /// same without the `.json` extension (`user/user`, `auth/login`), or a
    /// fuzzy fragment (`user`, `logn`). Exact matches win over fuzzy ones.
    Read {
        /// Contract to read — path, extensionless path, or fuzzy fragment.
        #[arg(
            long,
            short = 'f',
            value_name = "QUERY",
            required_unless_present = "template",
            conflicts_with = "template"
        )]
        find: Option<String>,

        /// Show only the response with this HTTP status code (e.g. `401`).
        #[arg(long, short = 's', value_name = "CODE")]
        status: Option<u16>,

        /// Show the project template (in `.apic/template/`) instead of a
        /// contract, seeding it from the default if it does not exist.
        #[arg(long)]
        template: bool,
    },

    /// Send a contract's request over the network and print the response.
    ///
    /// `$name`, `${name}` and `{{name}}` in the URL, query, headers and body
    /// are filled from `--env` (`.apic/env/<name>.toml`, overlaid by
    /// `<name>.local.toml`) and `--var`; `{name}` path params too. The body
    /// goes to stdout, the status line and warnings to stderr.
    Send {
        /// Contract to send — path, extensionless path, or fuzzy fragment.
        #[arg(long, short = 'f', value_name = "QUERY")]
        find: String,

        /// Environment to take variable values from.
        #[arg(long, value_name = "NAME")]
        env: Option<String>,

        /// Set a variable, overriding the environment. Repeatable.
        #[arg(long = "var", value_name = "NAME=VALUE")]
        vars: Vec<String>,

        /// Print the status line and response headers before the body.
        #[arg(long, short = 'i')]
        include: bool,

        /// Give up after this many seconds.
        #[arg(long, value_name = "SECS", default_value_t = 30)]
        timeout: u64,

        /// Print the request that would be sent, with variable values shown
        /// as `$name`, and send nothing.
        #[arg(long, conflicts_with = "include")]
        dry_run: bool,
    },

    /// Send contracts' requests and compare the live responses with the
    /// documented ones.
    ///
    /// Targets resolve like `validate`: no query checks every contract, a
    /// query ending in `/` every contract under that folder, any other query
    /// one contract. A folder or whole-project run sends only GET, HEAD and
    /// OPTIONS contracts unless `--unsafe` is given. Exits 5 if any live
    /// response differs from its contract.
    Check {
        /// Contract to check (path, extensionless, or fuzzy), or a folder
        /// ending in `/`. Omit to check every contract.
        #[arg(long, short = 'f', value_name = "QUERY")]
        find: Option<String>,

        /// Environment to take variable values from.
        #[arg(long, value_name = "NAME")]
        env: Option<String>,

        /// Set a variable, overriding the environment. Repeatable.
        #[arg(long = "var", value_name = "NAME=VALUE")]
        vars: Vec<String>,

        /// Require this live status code.
        #[arg(long, value_name = "CODE")]
        status: Option<u16>,

        /// In folder and whole-project runs, also send methods other than
        /// GET, HEAD and OPTIONS.
        #[arg(long = "unsafe")]
        unsafe_methods: bool,

        /// Give up on each request after this many seconds.
        #[arg(long, value_name = "SECS", default_value_t = 30)]
        timeout: u64,
    },

    /// List the environments in `.apic/env`, marking those with a local file.
    /// Values are never printed.
    Env,

    /// Work with `$name` variables in contracts.
    Vars {
        /// Show each `{{name}}` to `$name` rewrite across contracts and
        /// templates.
        #[arg(long)]
        convert: bool,

        /// With `--convert`, apply the rewrites.
        #[arg(long, requires = "convert")]
        write: bool,
    },

    /// Create a new contract, or with `--template` a new project template.
    ///
    /// Seeds the contract from the project template, applies the curl-style
    /// flags, validates the result and writes it, e.g.
    /// `apic create -f auth/login -X POST 'https://api/auth/login?remember=true'
    /// -H 'Content-Type: application/json' -d @body.json --response '200:OK'`.
    /// The name defaults to the file stem. The path is resolved against the
    /// working directory and confined to it, `.json` is appended when missing,
    /// and an existing file is never overwritten.
    ///
    /// With `--template <name>` a new template is authored at
    /// `.apic/template/<name>.json` instead of a contract. `--use-template <name>`
    /// picks which existing template seeds the new contract or template. With
    /// several templates and no `--use-template`, the convention template is used.
    Create {
        /// Path for the new contract, relative to the working directory
        /// (e.g. `auth/login.json`). Required unless `--template` is given.
        #[arg(
            long,
            short = 'f',
            value_name = "FILENAME",
            required_unless_present = "template"
        )]
        filename: Option<String>,

        /// Request URL. A `?a=1&b=2` query string becomes query params.
        #[arg(value_name = "URL")]
        url: Option<String>,

        /// Author a new template at `.apic/template/<NAME>.json` instead of a
        /// contract (flat name; seeded from the built-in default or
        /// `--use-template`).
        #[arg(long, short = 't', value_name = "NAME", conflicts_with = "filename")]
        template: Option<String>,

        /// Seed the new contract or template from this existing template
        /// (fuzzy-matched in `.apic/template/`).
        #[arg(long, value_name = "NAME")]
        use_template: Option<String>,

        #[command(flatten)]
        flags: AuthorArgs,
    },

    /// Change an existing contract with curl-style flags.
    ///
    /// Resolves the contract like `read` (exact, extensionless, or fuzzy),
    /// applies only the given flags, validates the result and writes it, e.g.
    /// `apic edit -f auth/login -H 'X-Trace: 1' -H 'DeviceID:'`. `-d` on a body
    /// with multipart parts, `-F` on a body with a JSON example, and
    /// `--response-body` or `--response-header` for a code with no response
    /// fail and write nothing, as does a result that is not a valid contract.
    Edit {
        /// Contract to edit — path, extensionless path, or fuzzy fragment.
        #[arg(long, short = 'f', value_name = "QUERY")]
        find: String,

        /// Request URL. A `?a=1&b=2` query string is upserted into the query
        /// params.
        #[arg(value_name = "URL")]
        url: Option<String>,

        #[command(flatten)]
        flags: AuthorArgs,
    },

    /// Check that contracts parse and conform to the schema.
    ///
    /// With no query, every contract under the working directory is checked.
    /// A query ending in `/` (e.g. `auth/`) validates every contract under that
    /// folder, recursively; otherwise the query resolves to a single contract
    /// like `read` (path, extensionless, or fuzzy). Prints `ok`/`FAIL` per file
    /// and exits non-zero if any contract is invalid, so it can gate CI or a
    /// pre-commit hook.
    Validate {
        /// Validate a single contract (path, extensionless, or fuzzy), or every
        /// contract under a folder when the query ends in `/`. Omit to check
        /// every contract.
        #[arg(long, short = 'f', value_name = "QUERY", conflicts_with = "template")]
        find: Option<String>,

        /// Validate the project template (in `.apic/template/`) instead of
        /// contracts. Reports `ok`/`FAIL` and exits non-zero on failure.
        #[arg(long, conflicts_with = "find")]
        template: bool,
    },

    /// Open an existing contract in your editor.
    ///
    /// Resolves the filename like `read` (exact, extensionless, or fuzzy) and
    /// opens it in `--editor`, then `$VISUAL`, then `$EDITOR`, then `vi`.
    ///
    /// Pass `--template` instead of a filename to edit the project template
    /// (in `.apic/template/`) that `apic create` scaffolds from.
    Open {
        /// Contract to open — path, extensionless path, or fuzzy fragment.
        /// Required unless `--template` is given.
        #[arg(
            long,
            short = 'f',
            value_name = "QUERY",
            required_unless_present = "template",
            conflicts_with = "template"
        )]
        find: Option<String>,

        /// Open in this editor (e.g. `nvim` or `"code --wait"`), overriding
        /// `$VISUAL` and `$EDITOR`.
        #[arg(long, short = 'e', value_name = "EDITOR")]
        editor: Option<String>,

        /// Open the project template (in `.apic/template/`) instead of a
        /// contract, seeding it from the default if it does not exist yet.
        #[arg(long)]
        template: bool,
    },

    /// Delete a contract file, or a project template with `--template`.
    ///
    /// The filename is resolved like `read`: an exact path (`user/user.json`),
    /// without the `.json` extension (`user/user`), or a fuzzy fragment
    /// (`user`), failing with the candidates when ambiguous. On an interactive
    /// terminal it asks for confirmation before deleting unless `--yes` is
    /// given; in scripts it removes without prompting. With `--template <name>`
    /// a template in `.apic/template/` is removed instead (fuzzy-matched the
    /// same way).
    Remove {
        /// Contract to remove — path, extensionless path, or fuzzy fragment.
        /// Required unless `--template` is given.
        #[arg(
            long,
            short = 'f',
            value_name = "QUERY",
            required_unless_present = "template"
        )]
        find: Option<String>,

        /// Remove a project template from `.apic/template/` (fuzzy-matched)
        /// instead of a contract.
        #[arg(long, short = 't', value_name = "NAME", conflicts_with = "find")]
        template: Option<String>,

        /// Delete without asking for confirmation.
        #[arg(long, short = 'y')]
        yes: bool,
    },

    /// Import a Postman collection or an OpenAPI spec as apic contract files.
    ///
    /// `--postman` reads a Postman Collection export (v1.0.0 / v2.0.0 / v2.1.0)
    /// and writes one JSON contract per request, mirroring the collection's
    /// folder nesting. `--openapi` reads an OpenAPI 3.0 / 3.1 or Swagger 2.0
    /// spec (JSON or YAML) and writes one contract per operation, in a folder
    /// named after the operation's first tag. Files are written under
    /// `--destination`, resolved within the configured working directory; when
    /// omitted, the working directory itself is used. `..` escapes and
    /// absolute paths elsewhere are rejected. An existing contract is left
    /// untouched unless `--force` is passed. `--bruno` reads a Bruno
    /// collection folder in either format, writes one contract per HTTP or
    /// GraphQL request mirroring its folders, and writes its environments to
    /// `.apic/env`. Requires an initialized apic project (`apic init`).
    #[command(group(clap::ArgGroup::new("source").required(true).args(["postman", "openapi", "bruno"])))]
    Convert {
        /// Path to the Postman collection JSON file to import.
        #[arg(long, value_name = "FILE")]
        postman: Option<PathBuf>,

        /// Path to the OpenAPI or Swagger spec (JSON or YAML) to import.
        #[arg(long, value_name = "FILE")]
        openapi: Option<PathBuf>,

        /// Path to a Bruno collection folder (`.bru` or YAML) to import.
        #[arg(long, value_name = "DIR")]
        bruno: Option<PathBuf>,

        /// Destination directory for the generated contracts, relative to the
        /// working directory (created if missing). Defaults to the working
        /// directory from `.apic/config.toml`.
        #[arg(long, value_name = "DIR")]
        destination: Option<String>,

        /// Overwrite contracts that already exist instead of erroring.
        #[arg(long)]
        force: bool,
    },

    /// Export contracts as a Postman collection or an OpenAPI document.
    ///
    /// `--postman` writes a Postman Collection v2.1 file with one folder per
    /// contract folder, one request per contract, and each documented
    /// response as a saved example. `$name` variables become `{{name}}` and
    /// `{id}` path params become `:id`. Every variable used is listed as a
    /// collection variable, with its value from the shared env file named by
    /// `--env`.
    ///
    /// `--openapi` writes an OpenAPI document, as YAML when the file ends in
    /// `.yaml` or `.yml` and JSON otherwise. Each contract becomes an
    /// operation tagged with its folder, and each body is exported as its
    /// example plus a schema inferred from it. A leading `$base` variable in
    /// the URL becomes a server variable, with its default from `--env`.
    ///
    /// Local env files are never read. An existing output file is left
    /// untouched unless `--force` is passed.
    #[command(group(clap::ArgGroup::new("format").required(true).args(["postman", "openapi"])))]
    Export {
        /// Write a Postman collection to this file.
        #[arg(long, value_name = "FILE")]
        postman: Option<PathBuf>,

        /// Write an OpenAPI document to this file.
        #[arg(long, value_name = "FILE")]
        openapi: Option<PathBuf>,

        /// The OpenAPI version to write with `--openapi`: `3.0` (the
        /// default) or `3.1`.
        #[arg(
            long = "openapi-version",
            value_name = "VERSION",
            value_parser = ["3.0", "3.1"]
        )]
        openapi_version: Option<String>,

        /// Contract to export (path, extensionless, or fuzzy), or a folder
        /// ending in `/`. Omit to export every contract.
        #[arg(long, short = 'f', value_name = "QUERY")]
        find: Option<String>,

        /// Fill variable values from this environment's shared file.
        #[arg(long, value_name = "NAME")]
        env: Option<String>,

        /// Collection name or OpenAPI title. Defaults to the project
        /// folder's name.
        #[arg(long, value_name = "NAME")]
        name: Option<String>,

        /// Overwrite the output file if it exists.
        #[arg(long)]
        force: bool,
    },

    /// Print a reference doc built into apic, as Markdown.
    Docs {
        /// Which doc: `command` (every command and flag), `sending`
        /// (environments, variables, dry runs) or `contract` (the file format).
        #[arg(value_enum)]
        name: crate::skill::Doc,
    },

    /// Print the apic agent skill (SKILL.md), or install it for AI coding
    /// agents.
    ///
    /// `--install` writes it to `.agents/skills/apic/` and
    /// `.claude/skills/apic/` in the project. With `--global` it goes under
    /// your home directory instead. A file that differs is overwritten.
    Skill {
        /// Write SKILL.md into the agent skill folders.
        #[arg(long)]
        install: bool,

        /// With `--install`, write to the folders in your home directory.
        #[arg(long, requires = "install")]
        global: bool,
    },
}

/// The curl-style authoring flags shared by `create` and `edit`.
#[derive(Debug, Args)]
struct AuthorArgs {
    /// HTTP method, e.g. `POST`.
    #[arg(long = "request", short = 'X', value_name = "METHOD")]
    method: Option<String>,

    /// Request header `'Name: value'`, added or replaced by name. `'Name:'`
    /// removes it. Repeatable.
    #[arg(long = "header", short = 'H', value_name = "HEADER")]
    headers: Vec<String>,

    /// JSON request body: literal text, `@file`, or `@-` for stdin.
    #[arg(long, short = 'd', value_name = "DATA")]
    data: Option<String>,

    /// Multipart part `name=value`, `name=@file` or `'name=@file;type=mime'`,
    /// added or replaced by name. Repeatable.
    #[arg(long = "form", short = 'F', value_name = "PART")]
    form: Vec<String>,

    /// GraphQL query document: literal text, `@file`, or `@-` for stdin.
    #[arg(long, value_name = "QUERY")]
    graphql: Option<String>,

    /// GraphQL variables as a JSON object, in the `-d` forms.
    #[arg(long, value_name = "JSON")]
    variables: Option<String>,

    /// GraphQL operation name. An empty string removes it.
    #[arg(long, value_name = "NAME")]
    operation: Option<String>,

    /// WebSocket message `NAME=CONTENT`, sent in order. JSON object or array
    /// content is a json message, anything else text. On `edit` the first one
    /// replaces the whole list. Repeatable.
    #[arg(long = "ws-message", value_name = "NAME=CONTENT")]
    ws_messages: Vec<String>,

    /// Milliseconds to listen after the last WebSocket message.
    #[arg(long = "ws-timeout", value_name = "MS")]
    ws_timeout: Option<String>,

    /// gRPC `.proto` file path, relative to the project root.
    #[arg(long = "grpc-proto", value_name = "PATH")]
    grpc_proto: Option<String>,

    /// gRPC method `SERVICE/RPC`, split at the last `/`.
    #[arg(long = "grpc-method", value_name = "SERVICE/RPC")]
    grpc_method: Option<String>,

    /// gRPC request message as a JSON object, sent in order. On `edit` the
    /// first one replaces the whole list. Repeatable.
    #[arg(long = "grpc-message", value_name = "JSON")]
    grpc_messages: Vec<String>,

    /// Milliseconds to wait for the gRPC call.
    #[arg(long = "grpc-timeout", value_name = "MS")]
    grpc_timeout: Option<String>,

    /// Response `CODE:DESC`, added or updating the first with that code.
    /// Repeatable.
    #[arg(long = "response", value_name = "CODE:DESC")]
    responses: Vec<String>,

    /// JSON body for response CODE, in the `-d` forms. Repeatable.
    #[arg(long = "response-body", num_args = 2, value_names = ["CODE", "BODY"])]
    response_bodies: Vec<String>,

    /// Header for response CODE, with the `-H` rules. Repeatable.
    #[arg(long = "response-header", num_args = 2, value_names = ["CODE", "HEADER"])]
    response_headers: Vec<String>,

    /// Contract name.
    #[arg(long, value_name = "NAME")]
    name: Option<String>,

    /// Contract description.
    #[arg(long, value_name = "TEXT")]
    description: Option<String>,
}

impl AuthorArgs {
    /// Converts the parsed flags and the positional `url` into [`AuthorFlags`].
    fn into_flags(self, url: Option<String>) -> AuthorFlags {
        AuthorFlags {
            method: self.method,
            url,
            headers: self.headers,
            data: self.data,
            form: self.form,
            graphql: self.graphql,
            variables: self.variables,
            operation: self.operation,
            ws_messages: self.ws_messages,
            ws_timeout: self.ws_timeout,
            grpc_proto: self.grpc_proto,
            grpc_method: self.grpc_method,
            grpc_messages: self.grpc_messages,
            grpc_timeout: self.grpc_timeout,
            responses: self.responses,
            response_bodies: pairs(self.response_bodies),
            response_headers: pairs(self.response_headers),
            name: self.name,
            description: self.description,
        }
    }
}

/// Groups a flat `num_args = 2` value list into `(first, second)` pairs. clap
/// guarantees an even length.
fn pairs(values: Vec<String>) -> Vec<(String, String)> {
    let mut values = values.into_iter();
    let mut out = Vec::new();
    while let (Some(a), Some(b)) = (values.next(), values.next()) {
        out.push((a, b));
    }
    out
}

/// Updates the configured root working directory.
///
/// A `None` value is a no-op. Prints a success message on change; returns the
/// error message on failure so the caller can set a non-zero exit code.
/// Updates the configured root working directory when `working_dir` is given.
/// In `--json` mode it then prints the current working directory.
fn update_working_dir(working_dir: Option<&str>) -> Result<(), CliError> {
    if let Some(dir) = working_dir {
        read_config_file().and_then(|mut conf| conf.update_root_dir(dir))?;
        if !output::json() {
            println!("Successfully updated");
        }
    }
    if output::json() {
        let root = read_config_file().and_then(|c| c.get_root_dir())?;
        output::emit(&json!({"working_dir": to_slash(&root)}));
    }
    Ok(())
}

/// Initializes a new `.apic` project, optionally pointing at `working_dir`.
///
/// The directory creation and config write are delegated to [`Config::init`].
/// On an already-initialized project a missing template is seeded rather than
/// erroring.
fn init_cmd(working_dir: Option<&str>) -> Result<(), CliError> {
    let status = match Config::init(working_dir)? {
        InitOutcome::Initialized { warning } => {
            if let Some(warning) = warning {
                eprintln!("Warning: {warning}");
            }
            "initialized"
        }
        InitOutcome::TemplateSeeded => "template_seeded",
    };
    if output::json() {
        output::emit(&json!({"status": status}));
    } else if status == "initialized" {
        println!("Successfully initialized");
    } else {
        println!("Already initialized, created the missing template");
    }
    Ok(())
}

/// Lists JSON contract files under the configured root directory, `None` when
/// there are none.
pub(crate) fn list(is_absolute: bool) -> Result<Option<Vec<PathBuf>>, String> {
    let root = read_config_file().and_then(|conf| conf.get_root_dir())?;
    Ok(scan_json_file(&root, is_absolute))
}

/// Outcome of resolving a contract reference against the discovered files.
#[derive(Debug, PartialEq)]
enum Resolution {
    /// Exactly one contract matched.
    One(PathBuf),

    /// The reference is ambiguous; the caller must disambiguate.
    Many(Vec<PathBuf>),

    /// Nothing matched.
    None,
}

/// Classifies `filename` against the discovered contract `files`.
///
/// Resolution tries, in order:
/// 1. an exact path relative to the working directory (`user/user.json`),
///    with or without the `.json` extension — always unambiguous;
/// 2. for bare names only (no path separator), files whose *basename* equals
///    the query (with `.json` appended when missing) — multiple matches are
///    returned as [`Resolution::Many`];
/// 3. the fuzzy fallback — a shared top score is ambiguous, a distinct top
///    score wins.
fn classify(filename: &str, root: &Path, files: &[PathBuf]) -> Resolution {
    let candidates = [
        PathBuf::from(filename),
        PathBuf::from(format!("{filename}.json")),
    ];
    for candidate in candidates {
        if let Ok(path) = confine_to_dir(root, &candidate)
            && path.is_file()
        {
            return Resolution::One(path);
        }
    }

    // basename ties, bare names only — a query with a separator already
    // had its chance at step 1 and falls through to fuzzy.
    if !filename.contains('/') && !filename.contains('\\') {
        let target = if filename.ends_with(".json") {
            filename.to_string()
        } else {
            format!("{filename}.json")
        };
        let matches: Vec<PathBuf> = files
            .iter()
            .filter(|f| f.file_name().is_some_and(|n| n.to_string_lossy() == target))
            .cloned()
            .collect();
        match matches.len() {
            0 => {}
            1 => return Resolution::One(matches.into_iter().next().unwrap()),
            _ => return Resolution::Many(matches),
        }
    }

    let file_str: Vec<String> = files.iter().map(|f| to_slash(f)).collect();
    match fuzzy_find(filename, &file_str) {
        Some(hits) => {
            let top = hits[0].1;
            let tied: Vec<PathBuf> = hits
                .iter()
                .take_while(|(_, score)| *score == top)
                .map(|(path, _)| PathBuf::from(path.as_str()))
                .collect();
            if tied.len() == 1 {
                Resolution::One(tied.into_iter().next().unwrap())
            } else {
                Resolution::Many(tied)
            }
        }
        None => Resolution::None,
    }
}

/// Classifies a `--use-template` `name` against the project `templates`.
///
/// Matches by basename: an exact basename (with or without `.json`) wins;
/// failing that, a fuzzy match over the template basenames with tie detection on
/// the top score. Mirrors [`classify`] without the working-directory confinement.
fn classify_template(name: &str, templates: &[PathBuf]) -> Resolution {
    let target = if name.ends_with(".json") {
        name.to_string()
    } else {
        format!("{name}.json")
    };
    let exact: Vec<PathBuf> = templates
        .iter()
        .filter(|t| t.file_name().is_some_and(|n| n.to_string_lossy() == target))
        .cloned()
        .collect();
    match exact.len() {
        1 => return Resolution::One(exact.into_iter().next().unwrap()),
        n if n > 1 => return Resolution::Many(exact),
        _ => {}
    }

    let names: Vec<String> = templates
        .iter()
        .map(|t| {
            t.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    match fuzzy_find(name, &names) {
        Some(hits) => {
            let top = hits[0].1;
            let tied: Vec<PathBuf> = hits
                .iter()
                .take_while(|(_, score)| *score == top)
                .filter_map(|&(fname, _)| {
                    templates
                        .iter()
                        .find(|t| {
                            t.file_name().map(|n| n.to_string_lossy()).as_deref()
                                == Some(fname.as_str())
                        })
                        .cloned()
                })
                .collect();
            match tied.len() {
                1 => Resolution::One(tied.into_iter().next().unwrap()),
                0 => Resolution::None,
                _ => Resolution::Many(tied),
            }
        }
        None => Resolution::None,
    }
}

/// Which template a `create` should seed from.
enum TemplateChoice {
    /// Seed from this specific template file.
    Template(PathBuf),

    /// No specific template — use the project default (`convention.json`, then
    /// the built-in).
    Default,
}

/// Chooses which template `create` seeds from.
///
/// With `use_template`, the name is fuzzy-resolved against the project templates
/// (exact basename first): a unique match is used, while no match or a tie
/// errors listing the candidates. Without it, a single template is used and
/// none or several yield the default.
fn select_create_template(
    apic_dir: &Path,
    use_template: Option<&str>,
) -> Result<TemplateChoice, CliError> {
    let templates = apic_core::template::list_templates(apic_dir);
    let root = apic_dir.parent().unwrap_or(apic_dir);

    match use_template {
        Some(name) => match classify_template(name, &templates) {
            Resolution::One(path) => Ok(TemplateChoice::Template(path)),
            Resolution::None => Err(no_template_error(name, &templates, root)),
            Resolution::Many(candidates) => Err(ambiguous_template_error(name, &candidates, root)),
        },
        None => match <[PathBuf; 1]>::try_from(templates) {
            Ok([only]) => Ok(TemplateChoice::Template(only)),
            Err(_) => Ok(TemplateChoice::Default),
        },
    }
}

/// Builds the "no template matches" error (kind `not_found`), listing what is available.
fn no_template_error(name: &str, templates: &[PathBuf], root: &Path) -> CliError {
    let mut msg = format!("no template matching '{}'", sanitize(name));
    if templates.is_empty() {
        msg.push_str(", no templates in .apic/template/");
    } else {
        msg.push_str(", available:\n");
        for t in templates {
            msg.push_str(&format!("  {}\n", rel_display(t, root)));
        }
    }
    CliError::new(ErrorKind::NotFound, msg)
}

/// Builds the error (kind `ambiguous`) for a template `name` that matches several `candidates`.
fn ambiguous_template_error(name: &str, candidates: &[PathBuf], root: &Path) -> CliError {
    let labels: Vec<String> = candidates.iter().map(|c| rel_display(c, root)).collect();
    let mut msg = format!("'{}' matches {} templates:\n", sanitize(name), labels.len());
    for label in &labels {
        msg.push_str(&format!("  {label}\n"));
    }
    msg.push_str(&format!("Specify one, e.g. --use-template {}", labels[0]));
    CliError::new(ErrorKind::Ambiguous, msg)
}

/// Renders `path` relative to `root` for display, control characters stripped.
fn rel_display(path: &Path, root: &Path) -> String {
    sanitize(&apic_core::file::relative_slash(path, root))
}

/// `path` for JSON output with forward slashes: relative to the working
/// directory, else to the project root (templates), else the whole path.
fn display_path(path: &Path) -> String {
    let roots = [
        read_config_file().and_then(|c| c.get_root_dir()).ok(),
        find_apic_dir().and_then(|d| d.parent().map(Path::to_path_buf)),
    ];
    roots
        .iter()
        .flatten()
        .find_map(|root| path.strip_prefix(root).ok())
        .map_or_else(|| to_slash(path), to_slash)
}

/// Reports a file `action` on `path`: `{"action", "path"}` in `--json` mode,
/// otherwise the `text` line as before.
fn report_action(action: &str, path: &Path, text: &str) {
    if output::json() {
        output::emit(&json!({"action": action, "path": display_path(path)}));
    } else {
        println!("{text}");
    }
}

/// Reports a declined confirmation; declining is not an error.
fn cancelled() -> Result<(), CliError> {
    println!("cancelled");
    Ok(())
}

/// Resolves `filename` to exactly one contract.
///
/// No match is a `not_found` error. An ambiguous reference is an `ambiguous`
/// error listing every candidate, best match first, so a script fails loudly
/// instead of guessing.
pub(crate) fn resolve_one(filename: &str) -> Result<PathBuf, CliError> {
    let not_found = || {
        CliError::new(
            ErrorKind::NotFound,
            format!("No contract found matching '{}'", sanitize(filename)),
        )
    };
    let Some(files) = list(true)? else {
        return Err(not_found());
    };
    let root = read_config_file().and_then(|c| c.get_root_dir())?;

    match classify(filename, &root, &files) {
        Resolution::One(path) => Ok(path),
        Resolution::None => Err(not_found()),
        Resolution::Many(candidates) => {
            let labels: Vec<String> = candidates.iter().map(|c| rel_display(c, &root)).collect();
            let mut msg = format!(
                "'{}' is ambiguous, {} contracts match:\n",
                sanitize(filename),
                labels.len()
            );
            for label in &labels {
                msg.push_str(&format!("  {label}\n"));
            }
            msg.push_str(&format!("Specify the path, e.g. -f {}", labels[0]));
            Err(CliError::new(ErrorKind::Ambiguous, msg))
        }
    }
}

/// Reads the project template if there is exactly one, otherwise fails listing
/// what is there.
fn read_template_cmd() -> Result<(), CliError> {
    let apic_dir = find_apic_dir().ok_or("Not in an apic project (run `apic init`)")?;
    let templates = list_templates(&apic_dir);
    let root = apic_dir.parent().unwrap_or(&apic_dir);

    match classify_template("", &templates) {
        Resolution::One(path) => {
            let content = read_file(&path).map_err(|err| {
                format!(
                    "Failed to read {}: {err}",
                    home_relative(&sanitize(&to_slash(&path)))
                )
            })?;
            read(&content, None)
        }
        Resolution::None => Err(no_template_error("", &templates, root)),
        Resolution::Many(candidates) => {
            let labels: Vec<String> = candidates.iter().map(|c| rel_display(c, root)).collect();
            let mut msg = format!("'' is ambiguous, {} templates match:\n", labels.len());
            for label in &labels {
                msg.push_str(&format!("  {label}\n"));
            }
            msg.push_str(&format!("Specify the path, e.g. -f {}", labels[0]));
            Err(CliError::new(ErrorKind::Ambiguous, msg))
        }
    }
}

/// Handles `apic read`: resolve to one contract, read it, render it.
fn read_cmd(filename: Option<&str>, status: Option<u16>, template: bool) -> Result<(), CliError> {
    if template {
        return read_template_cmd();
    }

    // The parser requires `-f` unless `--template` is given, so this is safe.
    let filename = filename.expect("a find query is required without --template");
    let path = resolve_one(filename)?;
    let content = read_file(&path).map_err(|err| {
        format!(
            "Failed to read {}: {err}",
            home_relative(&sanitize(&to_slash(&path)))
        )
    })?;
    read(&content, status)
}

/// Parses `content` as a JSON contract, keeps only the responses whose code
/// matches `status` (or all responses when `status` is `None`), and renders
/// the resulting contract as formatted text.
///
/// A parse failure is an `invalid` error. When a `status` filter matches no
/// response, a note is printed so the empty output is not mistaken for a
/// contract without responses.
fn read(content: &str, status: Option<u16>) -> Result<(), CliError> {
    let contract = json_get(content, status)
        .map_err(|err| CliError::new(ErrorKind::Invalid, err.to_string()))?;
    if output::json() {
        let value = serde_json::to_value(&contract).map_err(|err| err.to_string())?;
        output::emit(&value);
        return Ok(());
    }
    render(&contract);
    if let Some(status) = status
        && contract.responses.is_empty()
    {
        println!("\n No response with status {status}");
    }
    Ok(())
}

/// The contracts a `validate` or `check` query names: every contract under
/// the folder for a query ending in `/`, the one contract another query
/// resolves to, or every contract with no query. Anything inside `.apic/`
/// (notably the `template/` dir) is left out: a template may be a partial
/// that is not a valid stand-alone contract. `None` when the project has no
/// contracts at all.
pub(crate) fn query_targets(find: Option<&str>) -> Result<Option<Vec<PathBuf>>, CliError> {
    let Some(files) = list(true)? else {
        return Ok(None);
    };
    let targets: Vec<PathBuf> = match find {
        Some(name) if name.ends_with('/') => {
            let base = read_config_file()
                .and_then(|c| c.get_root_dir())
                .ok()
                .ok_or("Not in an apic project (run `apic init`)")?;
            let dir = confine_to_dir(&base, Path::new(name))?;
            if !dir.is_dir() {
                return Err(CliError::new(
                    ErrorKind::NotFound,
                    format!("No such folder: {}", sanitize(name)),
                ));
            }
            files.into_iter().filter(|f| f.starts_with(&dir)).collect()
        }
        Some(name) => vec![resolve_one(name)?],
        None => files,
    };
    Ok(Some(match find_apic_dir() {
        Some(apic_dir) => targets
            .into_iter()
            .filter(|p| !p.starts_with(&apic_dir))
            .collect(),
        None => targets,
    }))
}

/// Validates contracts under the working directory.
///
/// A `find` query ending in `/` validates every contract under that folder,
/// recursively. Otherwise the reference is resolved like `read`, and with no
/// query every contract is checked. Each file is read (subject to the size
/// cap) and parsed against the contract schema and the template rules. Any
/// failure exits with the `invalid` code so it can gate CI.
fn validate_cmd(template: bool, find: Option<&str>) -> Result<(), CliError> {
    if template {
        return validate_template_cmd();
    }

    let Some(targets) = query_targets(find)? else {
        return report_validation(&[], "No contracts found");
    };
    if targets.is_empty()
        && let Some(name) = find.filter(|n| n.ends_with('/'))
    {
        return report_validation(&[], &format!("No contracts found under {}", sanitize(name)));
    }

    let root = read_config_file().and_then(|c| c.get_root_dir()).ok();

    // Template-conformance rules from the project template, loaded once and
    // reused for all targets; they enforce nothing when the template is absent.
    let rules = apic_core::template::load_rules()?;

    let results: Vec<(String, Option<String>)> = targets
        .iter()
        .map(|path| {
            let shown = root
                .as_ref()
                .and_then(|r| path.strip_prefix(r).ok())
                .unwrap_or(path);
            let result = read_file(path)
                .map_err(|err| err.to_string())
                .and_then(|content| {
                    // Schema validity uses the same primitive as apic_core::validate_dir.
                    apic_core::json::validate(&content).map_err(|err| err.to_string())?;
                    let issues = rules.check(&content)?;
                    if issues.is_empty() {
                        Ok(())
                    } else {
                        Err(issues.join(", "))
                    }
                });
            (to_slash(shown), result.err())
        })
        .collect();

    report_validation(&results, "")
}

/// Validates every project template in `.apic/template/` for `apic validate
/// --template`. An empty template directory (or no project) is not a failure,
/// since `create` would use the built-in default.
fn validate_template_cmd() -> Result<(), CliError> {
    const NONE: &str = "No project template found, create will use the built-in template";
    let Some(apic_dir) = find_apic_dir() else {
        return report_validation(&[], NONE);
    };
    let templates = list_templates(&apic_dir);
    let root = apic_dir.parent().unwrap_or(&apic_dir);
    let results: Vec<(String, Option<String>)> = templates
        .iter()
        .map(|path| {
            let err = match apic_core::template::check_path(path) {
                apic_core::template::TemplateCheck::Valid => None,
                apic_core::template::TemplateCheck::Invalid(reason) => Some(reason),
                // list_templates yields existing files, so a read failure is
                // unexpected; count it as a failure rather than skip it silently.
                apic_core::template::TemplateCheck::Absent => {
                    Some("could not read template".to_string())
                }
            };
            (apic_core::file::relative_slash(path, root), err)
        })
        .collect();
    report_validation(&results, NONE)
}

/// Reports validation `results` (path, and the error when it failed): one
/// JSON document in `--json` mode, otherwise `ok`/`FAIL` lines and a summary,
/// or the `empty` line when there is nothing to report. Any failure is an
/// `invalid` error whose report is already printed.
fn report_validation(results: &[(String, Option<String>)], empty: &str) -> Result<(), CliError> {
    let failed = results.iter().filter(|(_, err)| err.is_some()).count();
    if output::json() {
        let rows: Vec<Value> = results
            .iter()
            .map(|(path, err)| match err {
                None => json!({"path": path, "ok": true}),
                Some(err) => json!({"path": path, "ok": false, "error": err}),
            })
            .collect();
        output::emit(&json!({
            "results": rows,
            "passed": results.len() - failed,
            "failed": failed,
        }));
    } else if results.is_empty() {
        println!("{empty}");
    } else {
        for (path, err) in results {
            match err {
                None => println!("ok   {}", sanitize(path)),
                Some(err) => println!("FAIL {}: {}", sanitize(path), home_relative(&sanitize(err))),
            }
        }
        println!("\n{} passed, {} failed", results.len() - failed, failed);
    }
    if failed > 0 {
        Err(CliError::reported(ErrorKind::Invalid))
    } else {
        Ok(())
    }
}

/// Dispatches `apic create`: `--template <name>` authors a template, otherwise a
/// contract is created at `-f <filename>`. `--use-template` selects the seed
/// template for either mode.
fn create_cmd(
    filename: Option<&str>,
    template: Option<&str>,
    use_template: Option<&str>,
    flags: &AuthorFlags,
) -> Result<(), CliError> {
    if let Some(name) = template {
        return create_template_cmd(name, use_template, flags);
    }
    // clap guarantees `-f` is present when `--template` is absent.
    let filename = filename.expect("clap requires -f unless --template is given");
    create_contract_cmd(filename, use_template, flags)
}

/// Authors a new template at `.apic/template/<name>.json`.
///
/// Requires an initialized project. The name is flat (no path separators). Seeds
/// from an existing template (`--use-template`) or the built-in default, applies
/// `flags` and writes the result. Refuses to overwrite an existing template.
fn create_template_cmd(
    name: &str,
    use_template: Option<&str>,
    flags: &AuthorFlags,
) -> Result<(), CliError> {
    let apic_dir =
        apic_core::config::find_apic_dir().ok_or("Not in an apic project (run `apic init`)")?;

    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err(format!(
            "invalid template name '{}': use a flat name without path separators",
            sanitize(name)
        )
        .into());
    }
    let file = if name.ends_with(".json") {
        name.to_string()
    } else {
        format!("{name}.json")
    };
    let dir = apic_core::template::dir(&apic_dir);
    let path = dir.join(&file);
    if path.exists() {
        return Err(format!("template '{}' already exists", sanitize(&file)).into());
    }

    let overlay = match use_template {
        Some(src) => match select_create_template(&apic_dir, Some(src))? {
            TemplateChoice::Template(p) => Some(read_template(&p)?),
            TemplateChoice::Default => None,
        },
        None => None,
    };
    Ok(write_new(&path, overlay.as_deref(), flags)?)
}

/// Creates a new contract at `filename`, seeded from the chosen template.
///
/// Inside an initialized project the `filename` is resolved against the working
/// directory and confined to it; a `..` escape or absolute path elsewhere is
/// rejected. `.json` is appended when the name lacks it. Refuses to overwrite an
/// existing file. The seed template is chosen by [`select_create_template`].
fn create_contract_cmd(
    filename: &str,
    use_template: Option<&str>,
    flags: &AuthorFlags,
) -> Result<(), CliError> {
    let filename = if filename.ends_with(".json") {
        filename.to_string()
    } else {
        format!("{filename}.json")
    };
    let path = match read_config_file().and_then(|conf| conf.get_root_dir()) {
        Ok(root) => confine_to_dir(&root, Path::new(&filename))?,
        Err(_) => PathBuf::from(&filename),
    };

    if path.exists() {
        return Err(format!("{} already exists", path.display()).into());
    }

    let overlay = match apic_core::config::find_apic_dir() {
        Some(apic_dir) => match select_create_template(&apic_dir, use_template)? {
            TemplateChoice::Template(p) => Some(read_template(&p)?),
            TemplateChoice::Default => read_project_template(),
        },
        None => None,
    };
    Ok(write_new(&path, overlay.as_deref(), flags)?)
}

/// Reads the template file at `path` for seeding.
fn read_template(path: &Path) -> Result<String, String> {
    read_file(path).map_err(|err| format!("Failed to read {}: {err}", path.display()))
}

/// Reads the resolved project template if present, seeding it first when
/// missing.
fn read_project_template() -> Option<String> {
    let apic_dir = apic_core::config::find_apic_dir()?;
    apic_core::template::seed_if_missing(&apic_dir).ok()?;
    fs::read_to_string(apic_core::template::resolve_path(&apic_dir)).ok()
}

/// Seeds a model from `overlay`, applies `flags`, validates the result and
/// writes it to the new file `path`, printing `created <path>`.
///
/// The name defaults to the file stem when `--name` is absent and the seed's
/// name is blank or still the built-in placeholder. Nothing is written when any
/// step fails, and an existing file is never replaced.
fn write_new(path: &Path, overlay: Option<&str>, flags: &AuthorFlags) -> Result<(), String> {
    let mut model = seed_model(overlay)?;
    if flags.name.is_none()
        && (model.name.trim().is_empty() || model.name == builtin_name()?)
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        model.name = stem.to_string();
    }
    let contract = finish(&mut model, flags)?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create {}: {}", parent.display(), err))?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| format!("Failed to create {}: {}", path.display(), err))?;
    file.write_all(contract.as_bytes())
        .map_err(|err| format!("Failed to write {}: {}", path.display(), err))?;
    report_action(
        "created",
        path,
        &format!("created {}", home_relative(&sanitize(&to_slash(path)))),
    );
    Ok(())
}

/// Applies `flags` to `model` and returns the validated contract text.
fn finish(model: &mut EditModel, flags: &AuthorFlags) -> Result<String, String> {
    apply_flags(model, flags, &mut std::io::stdin().lock())?;
    let contract = model.to_json()?;
    apic_core::json::validate(&contract).map_err(|err| format!("invalid contract: {err}"))?;
    Ok(contract)
}

/// The `name` of the built-in template, a placeholder a new contract replaces.
fn builtin_name() -> Result<String, String> {
    let builtin: Value = serde_json::from_str(apic_core::template::DEFAULT)
        .map_err(|err| format!("builtin template invalid: {err}"))?;
    Ok(builtin
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string())
}

/// Builds a seed contract value: the builtin `contract.json` provides the full
/// structure, but every array is emptied and every body cleared unless the
/// project `overlay` supplies a value at that path.
fn seed_value(overlay: Option<&str>) -> Result<Value, String> {
    let mut base: Value = serde_json::from_str(apic_core::template::DEFAULT)
        .map_err(|err| format!("builtin template invalid: {err}"))?;
    strip_to_seed_defaults(&mut base);

    if let Some(overlay) = overlay {
        let over: Value = serde_json::from_str(overlay)
            .map_err(|err| format!("project template is not valid JSON: {err}"))?;
        overlay_values(&mut base, &over);
    }
    Ok(base)
}

/// Prepares the builtin template as a create seed: keeps scalar default values
/// (name, description, method, url) but empties every array so a new contract
/// starts with no leftover items, and clears every request and response body.
fn strip_to_seed_defaults(v: &mut Value) {
    match v {
        Value::Array(items) => items.clear(),
        Value::Object(map) => {
            for (k, val) in map.iter_mut() {
                // Body payloads: request is a bare body, a response's is `schema`.
                if k == "request" || k == "schema" {
                    *val = Value::Null;
                } else {
                    strip_to_seed_defaults(val);
                }
            }
        }
        _ => {}
    }
}

/// Overlays the project template's values onto the blanked structure. Object
/// keys merge; arrays and scalars from the overlay replace wholesale.
fn overlay_values(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(over_map)) => {
            for (k, ov) in over_map {
                overlay_values(base_map.entry(k.clone()).or_insert(Value::Null), ov);
            }
        }
        (slot, ov) => *slot = ov.clone(),
    }
}

/// Produces the seed [`EditModel`] for `create` from the template text
/// `overlay`, or from the blanked builtin structure when it is absent.
fn seed_model(overlay: Option<&str>) -> Result<EditModel, String> {
    let value = seed_value(overlay)?;
    let text = serde_json::to_string(&value).map_err(|err| format!("seed render failed: {err}"))?;
    let contract = apic_core::json::json_get(&text, None)
        .map_err(|err| format!("seed is not a valid contract: {err}"))?;
    Ok(EditModel::from_contract(contract))
}

/// Handles `apic edit`: resolves `filename` to one contract, applies `flags`,
/// validates the result and writes it, printing `updated <path>`. Nothing is
/// written when any step fails.
fn edit_cmd(filename: &str, flags: &AuthorFlags) -> Result<(), CliError> {
    let path = resolve_one(filename)?;
    let text =
        read_file(&path).map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
    let contract = load_for_edit(&text).map_err(|err| {
        CliError::new(
            ErrorKind::Invalid,
            format!("{} is not a valid contract: {err}", path.display()),
        )
    })?;
    let mut model = EditModel::from_contract(contract);
    let contract = finish(&mut model, flags)?;
    fs::write(&path, contract)
        .map_err(|err| format!("Failed to write {}: {}", path.display(), err))?;
    report_action(
        "updated",
        &path,
        &format!("updated {}", home_relative(&sanitize(&to_slash(&path)))),
    );
    Ok(())
}

/// Opens a contract in the editor, or the project template when `template` is
/// set, seeding the template from the default first if it does not exist.
fn open_cmd(template: bool, filename: Option<&str>, editor: Option<&str>) -> Result<(), CliError> {
    let path = if template {
        let apic_dir =
            apic_core::config::find_apic_dir().ok_or("Not in an apic project (run `apic init`)")?;
        apic_core::template::seed_if_missing(&apic_dir)?;
        apic_core::template::resolve_path(&apic_dir)
    } else {
        // The parser requires `-f` unless `--template` is given, so this is safe.
        let filename = filename.expect("a find query is required without --template");
        resolve_one(filename)?
    };
    open_in_editor(&path, editor).map_err(|err| format!("Failed to open editor: {err}"))?;
    if output::json() {
        output::emit(&json!({"path": display_path(&path)}));
    }
    Ok(())
}

/// Handles `apic remove`: deletes a template (`--template`) or a contract
/// (`--find`), after confirmation on an interactive terminal unless `yes`.
fn remove_cmd(filename: Option<&str>, template: Option<&str>, yes: bool) -> Result<(), CliError> {
    if let Some(name) = template {
        return remove_template_cmd(name, yes);
    }
    // clap guarantees `--find` is present when `--template` is absent.
    let filename = filename.expect("clap requires --find unless --template is given");
    let path = resolve_one(filename)?;
    let root = read_config_file().and_then(|c| c.get_root_dir())?;
    let shown = rel_display(&path, &root);
    if !yes && !confirm(&format!("Remove {shown}?"))? {
        return cancelled();
    }
    fs::remove_file(&path).map_err(|err| format!("Failed to remove {shown}: {err}"))?;
    report_action("removed", &path, &format!("Removed {shown}"));
    Ok(())
}

/// Removes a project template from `.apic/template/` by (fuzzy) `name`.
///
/// Resolution matches `--use-template` (exact basename, then fuzzy): a unique
/// match is removed, while no match or a tie errors listing the candidates.
/// Confirmation matches contract removal (skipped with `yes` or when
/// stdin/stdout is not a terminal). No template is protected — removing the
/// last one is fine, since `create` reseeds `convention.json` from the built-in.
fn remove_template_cmd(name: &str, yes: bool) -> Result<(), CliError> {
    let apic_dir =
        apic_core::config::find_apic_dir().ok_or("Not in an apic project (run `apic init`)")?;
    let templates = apic_core::template::list_templates(&apic_dir);
    let root = apic_dir.parent().unwrap_or(&apic_dir);

    let path = match classify_template(name, &templates) {
        Resolution::One(path) => path,
        Resolution::None => return Err(no_template_error(name, &templates, root)),
        Resolution::Many(candidates) => {
            return Err(ambiguous_template_error(name, &candidates, root));
        }
    };

    let shown = rel_display(&path, root);
    if !yes && !confirm(&format!("Remove {shown}?"))? {
        return cancelled();
    }
    fs::remove_file(&path).map_err(|err| format!("Failed to remove {shown}: {err}"))?;
    report_action("removed", &path, &format!("Removed {shown}"));
    Ok(())
}

/// Handles `apic convert`: resolve the destination under the working directory,
/// then parse the Postman collection or OpenAPI spec and write contracts.
/// clap guarantees exactly one of `postman` and `openapi` is set.
fn convert_cmd(
    postman: Option<&Path>,
    openapi: Option<&Path>,
    bruno: Option<&Path>,
    destination: Option<&str>,
    force: bool,
) -> Result<(), CliError> {
    let root = read_config_file().and_then(|conf| conf.get_root_dir())?;
    let dest_base = match destination {
        Some(dir) => confine_to_dir(&root, Path::new(dir))?,
        None => root,
    };
    let outcome = match (postman, openapi, bruno) {
        (Some(src), _, _) => apic_core::convert::run(src, &dest_base, force)?,
        (None, Some(src), _) => apic_core::convert::run_openapi(src, &dest_base, force)?,
        (None, None, Some(src)) => {
            let apic_dir = find_apic_dir().ok_or("not inside an apic project")?;
            apic_core::convert::run_bruno(src, &dest_base, &apic_dir, force)?
        }
        (None, None, None) => {
            return Err("pass --postman, --openapi or --bruno".to_string().into());
        }
    };
    for warning in &outcome.warnings {
        eprintln!("warning: {warning}");
    }
    let suffix = match outcome.warnings.len() {
        0 => String::new(),
        1 => " (1 warning)".to_string(),
        n => format!(" ({n} warnings)"),
    };
    if output::json() {
        output::emit(&json!({
            "written": outcome.written,
            "destination": display_path(&outcome.destination),
            "environments": outcome.environments,
        }));
    } else {
        let envs = match outcome.environments {
            0 => String::new(),
            n => format!(" and {n} environment(s)"),
        };
        println!(
            "Converted {} contract(s){envs} into {}{suffix}",
            outcome.written,
            outcome.destination.display()
        );
    }
    Ok(())
}

/// Handles `apic export`: collect the selected contracts, build the Postman
/// collection or OpenAPI document and write it. A contract that does not parse is skipped with a
/// warning, unless it was the single one asked for.
fn export_cmd(
    format: &apic_core::export::Format,
    out: &Path,
    find: Option<&str>,
    env: Option<&str>,
    name: Option<&str>,
    force: bool,
) -> Result<(), CliError> {
    let apic_dir = find_apic_dir().ok_or("Not in an apic project (run `apic init`)")?;
    let project_root = apic_dir.parent().unwrap_or(&apic_dir).to_path_buf();
    let root = read_config_file().and_then(|conf| conf.get_root_dir())?;
    if !force && out.exists() {
        return Err(format!(
            "{} already exists, pass --force to overwrite",
            out.display()
        )
        .into());
    }
    let values = match env {
        Some(env) => apic_core::env::load_shared(&apic_dir, env)?,
        None => apic_core::vars::Vars::new(),
    };

    // A single contract that does not parse is the command's error; in a
    // folder or project run it is skipped with a warning.
    let (items, mut warnings) = match find.filter(|q| !q.ends_with('/')) {
        Some(query) => {
            let path = resolve_one(query)?;
            let contract = crate::send::load_contract(&path)?;
            let rel_path = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
            (
                vec![apic_core::export::ExportItem { rel_path, contract }],
                Vec::new(),
            )
        }
        None => {
            let mut targets = query_targets(find)?.unwrap_or_default();
            targets.sort();
            apic_core::export::load_items(&targets, &root)
        }
    };
    if items.is_empty() {
        return Err(CliError::new(ErrorKind::NotFound, "No contracts to export"));
    }

    let name = name.map(str::to_string).unwrap_or_else(|| {
        project_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "apic".to_string())
    });
    warnings.extend(apic_core::export::write(
        *format, &items, &values, &name, out, &root, &apic_dir,
    )?);

    for warning in &warnings {
        eprintln!("warning: {warning}");
    }
    if output::json() {
        output::emit(&json!({
            "exported": items.len(),
            "output": display_path(out),
        }));
    } else {
        let suffix = match warnings.len() {
            0 => String::new(),
            1 => " (1 warning)".to_string(),
            n => format!(" ({n} warnings)"),
        };
        println!(
            "Exported {} contract(s) to {}{suffix}",
            items.len(),
            out.display()
        );
    }
    Ok(())
}

/// Asks the user `prompt` and returns whether they confirmed (default no).
///
/// Only prompts on an interactive terminal: when stdin or stdout is not a TTY
/// there is no one to answer, so the action proceeds. A leading `y`/`yes`
/// (case-insensitive) confirms; anything else declines. In `--json` mode it
/// never prompts and fails with a `usage` error, so a JSON caller deletes only
/// with `--yes`.
fn confirm(prompt: &str) -> Result<bool, CliError> {
    if output::json() {
        return Err(CliError::new(
            ErrorKind::Usage,
            "Pass --yes to confirm in --json mode",
        ));
    }
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        return Ok(true);
    }

    print!("{prompt} [y/N] ");
    std::io::stdout()
        .flush()
        .map_err(|err| format!("Failed to write prompt: {err}"))?;

    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|err| format!("Failed to read input: {err}"))?;

    let answer = answer.trim().to_lowercase();
    Ok(answer == "y" || answer == "yes")
}

/// Opens `path` in the user's preferred editor and waits for it to close.
///
/// Resolves the editor from the explicit `editor` argument (the `-e`
/// flag), then `$VISUAL`, then `$EDITOR`, falling back to `vi`. The `--editor`
/// flag takes precedence over the environment. Extra arguments in the value
/// (e.g. `code --wait`) are honored.
fn open_in_editor(path: &Path, editor: Option<&str>) -> std::io::Result<()> {
    let user_editor = editor
        .map(String::from)
        .or_else(|| std::env::var("VISUAL").ok())
        .or_else(|| std::env::var("EDITOR").ok())
        .unwrap_or_else(|| String::from("vi"));

    let mut parts = user_editor.split_whitespace();
    let program = parts.next().unwrap_or("vi");

    let status = std::process::Command::new(program)
        .args(parts)
        .arg(path)
        .status()?;

    if !status.success() {
        eprintln!("Editor exited with non-zero status: {}", status);
    }
    Ok(())
}

/// Lists discovered contract files, printed as a tree on a terminal or one
/// path per line when piped.
///
/// If `filter` is given, only files whose path fuzzy-matches it are printed.
/// When `absolute` is true, paths are absolute: the tree shows the working
/// directory as a root label and piped output prints absolute paths.
fn list_cmd(filter: Option<&str>, absolute: bool) -> Result<(), CliError> {
    if output::json() {
        let files = list(absolute)?.unwrap_or_default();
        let root = read_config_file().and_then(|c| c.get_root_dir()).ok();
        let mut hits: Vec<(i32, String)> = files
            .iter()
            .filter_map(|file| {
                let rel = root
                    .as_ref()
                    .and_then(|r| file.strip_prefix(r).ok())
                    .unwrap_or(file);
                let score = match filter {
                    Some(query) => fuzzy_match_path(query, &to_slash(rel))?.0,
                    None => 0,
                };
                Some((score, to_slash(file)))
            })
            .collect();
        if filter.is_some() {
            hits.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        }
        let contracts: Vec<String> = hits.into_iter().map(|(_, path)| path).collect();
        output::emit(&json!({"contracts": contracts}));
        return Ok(());
    }
    if let Some(files) = list(absolute)? {
        // Fuzzy-match the filter against the sanitized, working-dir-
        // relative form so an absolute prefix can't skew scores and
        // the match indices stay aligned with what is printed. File
        // names come from the filesystem and may carry control
        // characters, so they are sanitized before matching.
        struct Row {
            /// Working-dir-relative display path (tree view).
            rel: String,

            /// Match positions in `rel`; unused when piped (the cost
            /// is bounded by the query length).
            indices: Vec<usize>,
            score: i32,

            /// Path in the requested form (flat piped view).
            shown: String,
        }

        let is_tty = std::io::stdout().is_terminal();
        let root = read_config_file().and_then(|c| c.get_root_dir()).ok();
        let mut rows: Vec<Row> = files
            .iter()
            .filter_map(|file| {
                let rel = root
                    .as_ref()
                    .and_then(|r| file.strip_prefix(r).ok())
                    .unwrap_or(file);
                let rel = sanitize(&to_slash(rel));
                let (score, indices) = match &filter {
                    Some(query) => fuzzy_match_path(query, &rel)?,
                    None => (0, Vec::new()),
                };
                let shown = sanitize(&to_slash(file));
                Some(Row {
                    rel,
                    indices,
                    score,
                    shown,
                })
            })
            .collect();

        if rows.is_empty() {
            // A filter that matches nothing prints nothing — also
            // skips the `--absolute` root label.
        } else if is_tty {
            let mut tree_root = tree::Node::default();
            for row in &rows {
                tree_root.insert(Path::new(&row.rel), &row.indices);
            }
            let root_label = if absolute {
                root.as_ref()
                    .map(|r| format!("{}/", sanitize(&to_slash(r))))
            } else {
                None
            };
            print!(
                "{}",
                tree::render(root_label.as_deref(), &tree_root, use_color())
            );
        } else {
            if filter.is_some() {
                rows.sort_by_key(|row| std::cmp::Reverse(row.score));
            }
            for row in rows {
                println!("{}", row.shown);
            }
        }
    }
    Ok(())
}

/// Parses command-line arguments and runs the selected subcommand.
///
/// This is the CLI entry point invoked from `main`, and the only place that
/// prints an error and exits.
pub(crate) fn run() {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => usage_error(err),
    };
    output::set_json(cli.json);
    if needs_project(&cli.command) && find_apic_dir().is_none() {
        fail(CliError::new(
            ErrorKind::NotInitialized,
            "Not initialized yet, run `apic init` first",
        ));
    }
    let result: Result<(), CliError> = match cli.command {
        Commands::Config { set_dir } => update_working_dir(set_dir.as_deref()),
        Commands::Create {
            filename,
            url,
            template,
            use_template,
            flags,
        } => create_cmd(
            filename.as_deref(),
            template.as_deref(),
            use_template.as_deref(),
            &flags.into_flags(url),
        ),
        Commands::Edit { find, url, flags } => edit_cmd(&find, &flags.into_flags(url)),
        Commands::Init { set_dir } => init_cmd(set_dir.as_deref()),
        Commands::List { filter, absolute } => list_cmd(filter.as_deref(), absolute),
        Commands::Read {
            find,
            status,
            template,
        } => read_cmd(find.as_deref(), status, template),
        Commands::Send {
            find,
            env,
            vars,
            include,
            timeout,
            dry_run,
        } => crate::send::send_cmd(&crate::send::SendArgs {
            find,
            env,
            vars,
            include,
            timeout,
            dry_run,
        }),
        Commands::Check {
            find,
            env,
            vars,
            status,
            unsafe_methods,
            timeout,
        } => crate::check::check_cmd(&crate::check::CheckArgs {
            find,
            env,
            vars,
            status,
            unsafe_methods,
            timeout,
        }),
        Commands::Env => crate::send::env_cmd(),
        Commands::Vars { convert, write } => crate::send::vars_cmd(convert, write),
        Commands::Validate { find, template } => validate_cmd(template, find.as_deref()),
        Commands::Open {
            find,
            editor,
            template,
        } => open_cmd(template, find.as_deref(), editor.as_deref()),
        Commands::Remove {
            find,
            template,
            yes,
        } => remove_cmd(find.as_deref(), template.as_deref(), yes),
        Commands::Convert {
            postman,
            openapi,
            bruno,
            destination,
            force,
        } => convert_cmd(
            postman.as_deref(),
            openapi.as_deref(),
            bruno.as_deref(),
            destination.as_deref(),
            force,
        ),
        Commands::Export {
            postman,
            openapi,
            openapi_version,
            find,
            env,
            name,
            force,
        } => {
            use apic_core::export::{Format, openapi::Version};
            let version = match openapi_version.as_deref() {
                Some("3.1") => Version::V3_1,
                _ => Version::V3_0,
            };
            let version_without_openapi = openapi_version.is_some() && openapi.is_none();
            let format = match (postman, openapi) {
                _ if version_without_openapi => Err(CliError::new(
                    ErrorKind::Usage,
                    "--openapi-version needs --openapi",
                )),
                (Some(out), _) => Ok((out, Format::Postman)),
                (None, Some(out)) => Ok((out, Format::OpenApi(version))),
                (None, None) => Err("pass --postman or --openapi".to_string().into()),
            };
            format.and_then(|(out, format)| {
                export_cmd(
                    &format,
                    &out,
                    find.as_deref(),
                    env.as_deref(),
                    name.as_deref(),
                    force,
                )
            })
        }
        Commands::Docs { name } => crate::skill::docs_cmd(name),
        Commands::Skill { install, global } => crate::skill::skill_cmd(install, global),
    };

    if let Err(err) = result {
        fail(err);
    }
}

/// Exits on a clap parse error. Help and version print as clap does and exit
/// 0. Every other parse error is a `usage` error with exit 1, printed as JSON
/// when `--json` is among the arguments.
fn usage_error(err: clap::Error) -> ! {
    use clap::error::ErrorKind as Clap;
    if matches!(err.kind(), Clap::DisplayHelp | Clap::DisplayVersion) {
        err.exit();
    }
    if std::env::args().any(|arg| arg == "--json") {
        output::set_json(true);
        fail(CliError::new(ErrorKind::Usage, err.render().to_string()));
    }
    let _ = err.print();
    std::process::exit(ErrorKind::Usage.exit_code());
}

/// Whether `command` runs only inside an apic project. `init`, `create` of a
/// contract, `validate --template`, `docs` and `skill` also work outside one.
fn needs_project(command: &Commands) -> bool {
    !matches!(
        command,
        Commands::Init { .. }
            | Commands::Create { template: None, .. }
            | Commands::Validate { template: true, .. }
            | Commands::Docs { .. }
            | Commands::Skill { .. }
    )
}

/// Prints `err`, as a JSON error document in `--json` mode or as `Error: ...`
/// on stderr otherwise, and exits with its kind's code. An error whose report
/// was already printed only exits.
fn fail(err: CliError) -> ! {
    if !err.message.is_empty() {
        if output::json() {
            output::emit(&json!({
                "error": {"kind": err.kind.as_str(), "message": err.message}
            }));
        } else {
            eprintln!("Error: {}", home_relative(&err.message));
        }
    }
    std::process::exit(err.kind.exit_code())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn skill_mentions_only_real_subcommands() {
        use clap::CommandFactory;
        let cli = Cli::command();
        let first_word = |rest: &str| {
            rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                .next()
                .unwrap_or("")
                .to_string()
        };
        let mut names = Vec::new();
        for line in crate::skill::SKILL.lines() {
            if let Some(rest) = line.trim_start().strip_prefix("apic ") {
                names.push(first_word(rest));
            }
            for (at, _) in line.match_indices("`apic ") {
                names.push(first_word(&line[at + "`apic ".len()..]));
            }
        }
        names.retain(|name| !name.is_empty());
        assert!(!names.is_empty());
        for name in names {
            assert!(
                cli.find_subcommand(&name).is_some(),
                "SKILL.md mentions `apic {name}`, which is not a subcommand"
            );
        }
    }

    /// Creates a unique, empty temp directory for a single test.
    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("apic_test_cli_{tag}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Fake contract paths under a root that does not exist on disk, so the
    /// exact-path step (which checks `is_file`) never triggers.
    fn fake(root: &str, rels: &[&str]) -> (PathBuf, Vec<PathBuf>) {
        let root = PathBuf::from(root);
        let files = rels.iter().map(|r| root.join(r)).collect();
        (root, files)
    }

    #[test]
    fn classify_exact_path_wins_even_when_basenames_tie() {
        // Real files on disk: exact resolution checks is_file().
        let root = temp_dir("exact");
        fs::create_dir_all(root.join("user")).unwrap();
        fs::create_dir_all(root.join("auth")).unwrap();
        fs::write(root.join("user/user.json"), "{}").unwrap();
        fs::write(root.join("auth/user.json"), "{}").unwrap();
        let files = vec![root.join("user/user.json"), root.join("auth/user.json")];

        // Both with and without the .json extension.
        for query in ["user/user.json", "user/user"] {
            match classify(query, &root, &files) {
                Resolution::One(path) => assert_eq!(path, root.join("user/user.json")),
                other => panic!("expected One for {query}, got {other:?}"),
            }
        }
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn classify_basename_tie_returns_many_with_all_ties() {
        let (root, files) = fake(
            "/apic_no_such_root",
            &["user/user.json", "auth/user.json", "user/profile/user.json"],
        );
        match classify("user", &root, &files) {
            Resolution::Many(paths) => {
                assert_eq!(paths.len(), 3);
                assert!(paths.contains(&root.join("auth/user.json")));
            }
            other => panic!("expected Many, got {other:?}"),
        }
    }

    #[test]
    fn classify_single_basename_match_returns_one() {
        let (root, files) = fake("/apic_no_such_root", &["user/user.json", "auth/login.json"]);
        // Both bare and with explicit .json extension.
        for query in ["user", "user.json"] {
            match classify(query, &root, &files) {
                Resolution::One(path) => assert_eq!(path, root.join("user/user.json")),
                other => panic!("expected One for {query}, got {other:?}"),
            }
        }
    }

    #[test]
    fn classify_query_with_separator_skips_basename_matching() {
        // Two user.json basenames, but the query names a path, so basename
        // tie-detection is skipped and fuzzy resolves it (only the first
        // candidate contains an 'a' path segment).
        let (root, files) = fake("/proj", &["a/user.json", "b/user.json"]);
        match classify("a/user", &root, &files) {
            Resolution::One(path) => assert_eq!(path, root.join("a/user.json")),
            other => panic!("expected One, got {other:?}"),
        }
    }

    #[test]
    fn classify_fuzzy_tie_returns_many_with_top_scorers() {
        // Same structure, same length, same match positions -> equal scores.
        let (root, files) = fake("/proj", &["a/user-a.json", "b/user-b.json"]);
        match classify("usr", &root, &files) {
            Resolution::Many(paths) => assert_eq!(paths.len(), 2),
            other => panic!("expected Many, got {other:?}"),
        }
    }

    #[test]
    fn classify_distinct_fuzzy_winner_returns_one() {
        let (root, files) = fake("/proj", &["a/user.json", "b/zzz.json"]);
        match classify("usr", &root, &files) {
            Resolution::One(path) => assert_eq!(path, root.join("a/user.json")),
            other => panic!("expected One, got {other:?}"),
        }
    }

    #[test]
    fn classify_no_match_returns_none() {
        let (root, files) = fake("/proj", &["a/user.json"]);
        assert!(matches!(classify("qqqq", &root, &files), Resolution::None));
    }

    #[test]
    fn classify_template_exact_basename_with_and_without_ext() {
        let (_root, files) = fake("/tmp/.apic/template", &["convention.json", "graphql.json"]);
        for q in ["convention", "convention.json"] {
            match classify_template(q, &files) {
                Resolution::One(p) => {
                    assert_eq!(p, PathBuf::from("/tmp/.apic/template/convention.json"))
                }
                other => panic!("expected One for {q}, got {other:?}"),
            }
        }
    }

    #[test]
    fn classify_template_fuzzy_unique_match() {
        let (_root, files) = fake("/tmp/.apic/template", &["convention.json", "graphql.json"]);
        match classify_template("graph", &files) {
            Resolution::One(p) => {
                assert_eq!(p, PathBuf::from("/tmp/.apic/template/graphql.json"))
            }
            other => panic!("expected One, got {other:?}"),
        }
    }

    #[test]
    fn classify_template_no_match_is_none() {
        let (_root, files) = fake("/tmp/.apic/template", &["convention.json"]);
        assert!(matches!(
            classify_template("zzz_no_match", &files),
            Resolution::None
        ));
    }

    #[test]
    fn classify_template_fuzzy_tie_is_many() {
        // "usr" is a subsequence of both basenames at identical positions, so the
        // two score equally — the same tie the read fuzzy-tie e2e relies on.
        let (_root, files) = fake("/tmp/.apic/template", &["user-a.json", "user-b.json"]);
        match classify_template("usr", &files) {
            Resolution::Many(c) => assert_eq!(c.len(), 2),
            other => panic!("expected Many, got {other:?}"),
        }
    }
}
