//! End-to-end tests that drive the actual `apic` binary.
//!
//! Each test runs in its own temporary project directory so they can execute
//! in parallel without interfering. The `EDITOR` is set to `true` (a no-op
//! that exits 0) so `open` never blocks on an interactive editor.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

/// A throwaway project directory, removed when the test starts.
fn fresh_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("apic_e2e_{tag}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn apic(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("apic").unwrap();
    cmd.current_dir(dir)
        .env("EDITOR", "true")
        .env_remove("VISUAL");
    cmd
}

/// Initializes a project with a `contracts/` working directory.
fn init_project(tag: &str) -> PathBuf {
    let dir = fresh_dir(tag);
    fs::create_dir_all(dir.join("contracts")).unwrap();
    apic(&dir)
        .args(["init", "--set-dir", "contracts"])
        .assert()
        .success();
    dir
}

#[test]
fn init_creates_config_and_refuses_second_init() {
    let dir = init_project("init");
    assert!(dir.join(".apic/config.toml").exists());
    apic(&dir)
        .arg("init")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Already initialized"));
}

#[test]
fn init_seeds_template_file() {
    let dir = init_project("seed_template");
    let template = dir.join(".apic/template/convention.json");
    assert!(
        template.exists(),
        "init should seed .apic/template/convention.json"
    );
    let content = fs::read_to_string(&template).unwrap();
    assert!(content.contains("endpoint-name"));
}

#[test]
fn commands_outside_a_project_report_not_initialized() {
    let dir = fresh_dir("noproject");
    apic(&dir)
        .arg("validate")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Not initialized"));
}

#[test]
fn create_scaffolds_then_read_renders_it() {
    let dir = init_project("create_read");
    apic(&dir)
        .args(["create", "-f", "auth/login.json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("created"));
    assert!(dir.join("contracts/auth/login.json").exists());

    apic(&dir)
        .args(["read", "-f", "login"])
        .assert()
        .success()
        .stdout(predicate::str::contains("api.example.com"));
}

#[test]
fn graphql_contract_is_authored_read_and_guarded() {
    let dir = init_project("graphql");
    apic(&dir)
        .args([
            "create",
            "-f",
            "gql/get-user",
            "-X",
            "POST",
            "https://api.example.com/graphql",
            "--graphql",
            "query GetUser($id: ID!) { user(id: $id) { id } }",
            "--variables",
            r#"{"id":"{{userId}}"}"#,
            "--operation",
            "GetUser",
            "--response",
            "200:OK",
        ])
        .assert()
        .success();
    apic(&dir)
        .args(["validate", "-f", "get-user"])
        .assert()
        .success();
    apic(&dir)
        .args(["read", "-f", "get-user", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("operationName"));
    apic(&dir)
        .args(["edit", "-f", "get-user", "-d", "{}"])
        .assert()
        .failure();
}

#[test]
fn websocket_contract_is_created_edited_and_guarded() {
    let dir = init_project("ws_author");
    apic(&dir)
        .args([
            "create",
            "-f",
            "sock",
            "ws://localhost:9/s",
            "--ws-message",
            r#"hello={"k":"v"}"#,
            "--ws-message",
            "ping=hi=there",
            "--ws-timeout",
            "300",
        ])
        .assert()
        .success();
    let read = |dir: &PathBuf| -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(dir.join("contracts/sock.json")).unwrap()).unwrap()
    };
    let c = read(&dir);
    assert_eq!(c["method"], "GET");
    assert_eq!(
        c["websocket"],
        serde_json::json!({"messages": [
            {"name":"hello","type":"json","content":{"k":"v"}},
            {"name":"ping","type":"text","content":"hi=there"}], "timeout_ms": 300})
    );

    apic(&dir)
        .args(["edit", "-f", "sock", "--ws-message", "only=[1]"])
        .assert()
        .success();
    let c = read(&dir);
    assert_eq!(c["websocket"]["messages"].as_array().unwrap().len(), 1);
    assert_eq!(c["websocket"]["timeout_ms"], 300);

    apic(&dir)
        .args([
            "edit",
            "-f",
            "sock",
            "--ws-message",
            "a=b",
            "--graphql",
            "{ a }",
        ])
        .assert()
        .failure();
    apic(&dir)
        .args(["edit", "-f", "sock", "--ws-message", "=b"])
        .assert()
        .failure();

    // Editing a POST contract into a WebSocket one switches it to GET.
    apic(&dir)
        .args([
            "create",
            "-f",
            "post",
            "-X",
            "POST",
            "http://localhost:9/p",
            "-d",
            "{}",
        ])
        .assert()
        .success();
    apic(&dir)
        .args([
            "edit",
            "-f",
            "post",
            "ws://localhost:9/p",
            "--ws-message",
            "m=hi",
        ])
        .assert()
        .success();
    let p: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("contracts/post.json")).unwrap())
            .unwrap();
    assert_eq!(p["method"], "GET");
    assert!(p["request"].is_null(), "{p}");
    assert_eq!(p["websocket"]["messages"][0]["content"], "hi");
    // An explicit non-GET method with a WebSocket flag is still refused.
    apic(&dir)
        .args(["edit", "-f", "post", "-X", "POST", "--ws-message", "m=hi"])
        .assert()
        .failure();
}

#[test]
fn grpc_contract_is_created_edited_and_guarded() {
    let dir = init_project("grpc_author");
    apic(&dir)
        .args([
            "create",
            "-f",
            "rpc",
            "http://localhost:9",
            "--grpc-proto",
            "p.proto",
            "--grpc-method",
            "pkg.Svc/Call",
            "--grpc-message",
            r#"{"a":1}"#,
            "--grpc-timeout",
            "300",
        ])
        .assert()
        .success();
    let read = |dir: &PathBuf, f: &str| -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(dir.join(f)).unwrap()).unwrap()
    };
    let c = read(&dir, "contracts/rpc.json");
    assert_eq!(c["method"], "POST");
    assert_eq!(
        c["grpc"],
        serde_json::json!({"proto": "p.proto", "service": "pkg.Svc", "rpc": "Call",
            "messages": [{"a": 1}], "timeout_ms": 300})
    );

    apic(&dir)
        .args([
            "edit",
            "-f",
            "rpc",
            "--grpc-message",
            r#"{"b":2}"#,
            "--grpc-message",
            r#"{"c":3}"#,
        ])
        .assert()
        .success();
    let c = read(&dir, "contracts/rpc.json");
    assert_eq!(
        c["grpc"]["messages"],
        serde_json::json!([{"b": 2}, {"c": 3}])
    );
    assert_eq!(c["grpc"]["service"], "pkg.Svc");

    apic(&dir)
        .args(["edit", "-f", "rpc", "--grpc-method", "nodash"])
        .assert()
        .failure();
    apic(&dir)
        .args(["edit", "-f", "rpc", "--grpc-message", "[1]"])
        .assert()
        .failure();
    apic(&dir)
        .args([
            "edit",
            "-f",
            "rpc",
            "--grpc-message",
            "{}",
            "--ws-message",
            "a=b",
        ])
        .assert()
        .failure();

    // Editing a GET contract into a gRPC one switches it to POST.
    apic(&dir)
        .args(["create", "-f", "plain", "-X", "GET", "http://localhost:9/p"])
        .assert()
        .success();
    apic(&dir)
        .args([
            "edit",
            "-f",
            "plain",
            "--grpc-proto",
            "p.proto",
            "--grpc-method",
            "pkg.Svc/Call",
        ])
        .assert()
        .success();
    let p = read(&dir, "contracts/plain.json");
    assert_eq!(p["method"], "POST");
    assert_eq!(p["grpc"]["rpc"], "Call");
}

#[test]
fn grpc_contract_takes_grpc_status_codes_on_response() {
    let dir = init_project("grpc_response");
    let grpc = [
        "--grpc-proto",
        "p.proto",
        "--grpc-method",
        "pkg.Svc/Call",
        "--grpc-message",
        "{}",
    ];
    apic(&dir)
        .args(["create", "-f", "rpc", "http://localhost:9"])
        .args(grpc)
        .args(["--response", "0:OK"])
        .assert()
        .success();
    apic(&dir)
        .args(["edit", "-f", "rpc", "--response", "5:not found"])
        .assert()
        .success();
    let c: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("contracts/rpc.json")).unwrap()).unwrap();
    let codes: Vec<serde_json::Value> = c["responses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["code"].clone())
        .collect();
    assert_eq!(serde_json::Value::from(codes), serde_json::json!([0, 5]));
    apic(&dir)
        .args(["edit", "-f", "rpc", "--response", "17:x"])
        .assert()
        .failure();
    apic(&dir)
        .args(["create", "-f", "plain", "http://localhost:9/p"])
        .assert()
        .success();
    apic(&dir)
        .args(["edit", "-f", "plain", "--response", "0:OK"])
        .assert()
        .failure()
        .stderr(predicates::str::contains("three digits"));
}

#[test]
fn remove_deletes_a_resolved_contract() {
    let dir = init_project("remove");
    apic(&dir)
        .args(["create", "-f", "auth/login.json"])
        .assert()
        .success();
    assert!(dir.join("contracts/auth/login.json").exists());

    // Non-interactive (no TTY) proceeds without prompting.
    apic(&dir)
        .args(["remove", "-f", "login"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed"));
    assert!(!dir.join("contracts/auth/login.json").exists());
}

#[test]
fn remove_reports_when_nothing_matches() {
    let dir = init_project("remove_missing");
    apic(&dir)
        .args(["remove", "-f", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("No contract found"));
}

#[test]
fn create_refuses_to_overwrite() {
    let dir = init_project("overwrite");
    apic(&dir)
        .args(["create", "-f", "x.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "x.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("already exists"));
}

#[test]
fn create_uses_customized_template() {
    let dir = init_project("custom_template");
    // Overwrite the seeded template with a valid contract that adds a header.
    let custom = r#"{
        "name": "custom",
        "method": "GET",
        "url": "https://api.example.com/x",
        "headers": [ { "name": "device-id", "value": "{device_id}" } ],
        "responses": []
    }"#;
    fs::write(dir.join(".apic/template/convention.json"), custom).unwrap();

    apic(&dir)
        .args(["create", "-f", "foo.json"])
        .assert()
        .success();

    let created = fs::read_to_string(dir.join("contracts/foo.json")).unwrap();
    assert!(
        created.contains("device-id"),
        "create should use the custom template"
    );
}

#[test]
fn create_fails_when_template_malformed() {
    let dir = init_project("malformed_template");
    let broken = "{ not valid json";
    fs::write(dir.join(".apic/template/convention.json"), broken).unwrap();

    apic(&dir)
        .args(["create", "-f", "bar.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is not valid JSON"));

    assert!(!dir.join("contracts/bar.json").exists());
    // The user's broken template must be left untouched on failure.
    let template = fs::read_to_string(dir.join(".apic/template/convention.json")).unwrap();
    assert_eq!(template, broken);
}

#[test]
fn create_rejects_path_traversal() {
    let dir = init_project("traversal");
    apic(&dir)
        .args(["create", "-f", "../../escape.json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("outside the working directory"));
    assert!(!dir.join("escape.json").exists());
}

#[test]
fn read_unknown_contract_reports_not_found() {
    let dir = init_project("read_missing");
    apic(&dir)
        .args(["create", "-f", "a.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["read", "-f", "zzz_no_match_zzz"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("No contract found"));
}

#[test]
fn validate_passes_for_valid_and_fails_for_broken() {
    let dir = init_project("validate");
    apic(&dir)
        .args(["create", "-f", "good.json"])
        .assert()
        .success();

    apic(&dir)
        .arg("validate")
        .assert()
        .success()
        .stdout(predicate::str::contains("ok"))
        .stdout(predicate::str::contains("0 failed"));

    fs::write(dir.join("contracts/broken.json"), "{ not json").unwrap();
    apic(&dir)
        .arg("validate")
        .assert()
        .failure()
        .stdout(predicate::str::contains("FAIL"));
}

#[test]
fn validate_template_reports_ok_fail_and_rejects_filename() {
    let dir = init_project("validate_template");

    apic(&dir)
        .args(["validate", "--template"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ok"));

    fs::write(dir.join(".apic/template/convention.json"), "{ not json").unwrap();
    apic(&dir)
        .args(["validate", "--template"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("FAIL"));

    // `--template` and `--find` are mutually exclusive.
    apic(&dir)
        .args(["validate", "--template", "--find", "foo"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
fn validate_folder_query_checks_every_contract_recursively() {
    let dir = init_project("validate_folder");
    // Two contracts under auth/ (one nested deeper) and one outside it.
    apic(&dir)
        .args(["create", "-f", "auth/login.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "auth/sub/refresh.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "user/user.json"])
        .assert()
        .success();

    // A trailing-slash query validates only the contracts under that folder,
    // at any depth — the user/ contract is not counted.
    apic(&dir)
        .args(["validate", "-f", "auth/"])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth/sub/refresh.json"))
        .stdout(predicate::str::contains("2 passed, 0 failed"));

    apic(&dir)
        .args(["validate", "-f", "nope/"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("No such folder"));
}

#[test]
fn read_resolves_path_extensionless_and_fuzzy_forms() {
    let dir = init_project("resolve");
    apic(&dir)
        .args(["create", "-f", "user/user.json"])
        .assert()
        .success();

    // Every form resolves to the same contract.
    for form in ["user/user.json", "user/user", "user.json", "user"] {
        apic(&dir)
            .args(["read", "-f", form])
            .assert()
            .success()
            .stdout(predicate::str::contains("api.example.com"));
    }
}

#[test]
fn open_resolves_and_succeeds() {
    let dir = init_project("open");
    apic(&dir)
        .args(["create", "-f", "user/user.json"])
        .assert()
        .success();

    for form in ["user/user.json", "user/user", "user"] {
        apic(&dir)
            .args(["open", "--editor", "true", "-f", form])
            .assert()
            .success();
    }
}

#[test]
fn open_missing_contract_fails() {
    let dir = init_project("open_missing");
    apic(&dir)
        .args(["create", "-f", "a.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["open", "--editor", "true", "-f", "zzz_no_match_zzz"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("No contract found"));
}

#[test]
fn list_defaults_to_relative_paths() {
    let dir = init_project("list_rel");
    apic(&dir)
        .args(["create", "-f", "auth/login.json"])
        .assert()
        .success();
    apic(&dir)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("auth/login.json"))
        .stdout(predicate::str::contains(dir.to_string_lossy().to_string()).not());
}

#[test]
fn read_shows_raw_json_body_examples() {
    let dir = init_project("example_view");
    let contract = r#"{
        "name": "login",
        "method": "POST",
        "url": "https://api.example.com/auth/login",
        "headers": [],
        "request": { "username": "rizukirr", "password": "123qweA@" },
        "responses": [
            { "code": 200, "description": "ok",
              "schema": { "status": 200, "message": "welcome" } },
            { "code": 401, "description": "denied" }
        ]
    }"#;
    fs::write(dir.join("contracts/login.json"), contract).unwrap();

    // A body renders as its raw JSON example; a response without one says so.
    apic(&dir)
        .args(["read", "-f", "login"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"password\": \"123qweA@\""))
        .stdout(predicate::str::contains("\"message\": \"welcome\""))
        .stdout(predicate::str::contains("(no example provided)"));
}

#[test]
fn list_filter_fuzzy_matches_contracts() {
    let dir = init_project("list_filter");
    apic(&dir)
        .args(["create", "-f", "user/user.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "auth/login.json"])
        .assert()
        .success();

    apic(&dir)
        .args(["list", "--filter", "user"])
        .assert()
        .success()
        .stdout(predicate::str::contains("user/user.json"))
        .stdout(predicate::str::contains("login").not());

    // A filter matching nothing prints nothing and still exits 0.
    apic(&dir)
        .args(["list", "--filter", "zzz_no_match"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
}

#[test]
fn config_set_dir_rejects_missing_directory() {
    let dir = init_project("setdir");
    apic(&dir)
        .args(["config", "--set-dir", "does-not-exist"])
        .assert()
        .stderr(predicate::str::contains("does not exist"));
}

#[test]
fn version_matches_package_version() {
    let dir = fresh_dir("version");
    apic(&dir)
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn read_ambiguous_basename_errors_when_not_a_tty() {
    let dir = init_project("ambiguous_read");
    apic(&dir)
        .args(["create", "-f", "user/user.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "auth/user.json"])
        .assert()
        .success();

    // Test stdin/stdout are pipes, not TTYs, so the picker must not run:
    // the command exits non-zero and lists every candidate.
    apic(&dir)
        .args(["read", "-f", "user"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is ambiguous"))
        .stderr(predicate::str::contains("user/user.json"))
        .stderr(predicate::str::contains("auth/user.json"))
        .stderr(predicate::str::contains("Specify the path"));

    // A precise path still resolves without any prompt.
    apic(&dir)
        .args(["read", "-f", "auth/user.json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("api.example.com"));
}

#[test]
fn open_ambiguous_basename_errors_when_not_a_tty() {
    let dir = init_project("ambiguous_open");
    apic(&dir)
        .args(["create", "-f", "user/user.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "auth/user.json"])
        .assert()
        .success();

    apic(&dir)
        .args(["open", "--editor", "true", "-f", "user"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is ambiguous"));
}

#[test]
fn validate_ambiguous_basename_errors_when_not_a_tty() {
    let dir = init_project("ambiguous_validate");
    apic(&dir)
        .args(["create", "-f", "user/user.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "auth/user.json"])
        .assert()
        .success();

    apic(&dir)
        .args(["validate", "-f", "user"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is ambiguous"));
}

#[test]
fn read_fuzzy_score_tie_errors_when_not_a_tty() {
    let dir = init_project("fuzzy_tie");
    // Different basenames, identical structure: "usr" is not a basename
    // match for either, and both fuzzy-score identically -> ambiguous.
    apic(&dir)
        .args(["create", "-f", "a/user-a.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "b/user-b.json"])
        .assert()
        .success();

    apic(&dir)
        .args(["read", "-f", "usr"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is ambiguous"))
        .stderr(predicate::str::contains("user-a.json"))
        .stderr(predicate::str::contains("user-b.json"));
}

#[test]
fn list_piped_output_stays_flat_without_tree_chars() {
    let dir = init_project("list_piped_flat");
    apic(&dir)
        .args(["create", "-f", "user/profile/user.json"])
        .assert()
        .success();

    // assert_cmd captures stdout through a pipe (not a TTY), so this pins the
    // scriptable contract: one path per line, no box-drawing characters.
    apic(&dir)
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("user/profile/user.json"))
        .stdout(predicate::str::contains("├──").not())
        .stdout(predicate::str::contains("└──").not());

    // Same for --absolute: flat absolute paths, no tree. The tool emits
    // canonicalized, forward-slashed paths; on Windows that long-name/verbatim
    // form differs from `dir`'s raw string, so assert on the stable project-dir
    // leaf and the contract tail rather than the full temp-dir prefix.
    apic(&dir)
        .args(["list", "--absolute", "true"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            dir.file_name().unwrap().to_string_lossy().to_string(),
        ))
        .stdout(predicate::str::contains("user/profile/user.json"))
        .stdout(predicate::str::contains("├──").not());
}

#[test]
fn list_filter_does_not_match_across_path_components() {
    let dir = init_project("list_filter_component");
    for f in ["user/user.json", "user/upload.json", "auth/user.json"] {
        apic(&dir).args(["create", "-f", f]).assert().success();
    }

    // "user.json" must not match user/upload.json by borrowing "user" from
    // the directory and ".json" from the extension.
    apic(&dir)
        .args(["list", "--filter", "user.json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("user/user.json"))
        .stdout(predicate::str::contains("auth/user.json"))
        .stdout(predicate::str::contains("upload.json").not());
}

#[test]
fn create_template_authors_named_template() {
    let dir = init_project("author_template");
    apic(&dir)
        .args(["create", "--template", "billing"])
        .assert()
        .success();
    assert!(dir.join(".apic/template/billing.json").exists());
}

#[test]
fn create_contract_uses_named_template() {
    let dir = init_project("use_named_template");
    // A second template with a distinctive header; convention.json stays seeded.
    let graphql = r#"{
        "name": "gql",
        "method": "POST",
        "url": "https://api.example.com/graphql",
        "headers": [ { "name": "x-gql", "value": "1" } ],
        "responses": []
    }"#;
    fs::write(dir.join(".apic/template/graphql.json"), graphql).unwrap();

    apic(&dir)
        .args(["create", "-f", "q.json", "--use-template", "graphql"])
        .assert()
        .success();

    let created = fs::read_to_string(dir.join("contracts/q.json")).unwrap();
    assert!(
        created.contains("x-gql"),
        "contract should be seeded from the graphql template"
    );
}

#[test]
fn create_template_seeds_from_existing() {
    let dir = init_project("author_from_existing");
    // Customize convention.json with a distinctive header.
    let custom = r#"{
        "name": "custom",
        "method": "GET",
        "url": "https://api.example.com/x",
        "headers": [ { "name": "device-id", "value": "{device_id}" } ],
        "responses": []
    }"#;
    fs::write(dir.join(".apic/template/convention.json"), custom).unwrap();

    apic(&dir)
        .args([
            "create",
            "--template",
            "billing",
            "--use-template",
            "convention",
        ])
        .assert()
        .success();

    let authored = fs::read_to_string(dir.join(".apic/template/billing.json")).unwrap();
    assert!(
        authored.contains("device-id"),
        "new template should be seeded from convention"
    );
}

#[test]
fn create_template_refuses_overwrite() {
    let dir = init_project("template_overwrite");
    apic(&dir)
        .args(["create", "--template", "dup"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "--template", "dup"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("already exists"));
}

#[test]
fn create_template_rejects_path_traversal() {
    let dir = init_project("template_traversal");
    apic(&dir)
        .args(["create", "--template", "../escape"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid template name"));
    assert!(!dir.join(".apic/escape.json").exists());
}

#[test]
fn create_contract_falls_back_to_convention_when_ambiguous_non_tty() {
    let dir = init_project("fallback_convention");
    // Mark convention.json so we can detect it was the seed.
    let conv = r#"{
        "name": "conv",
        "method": "GET",
        "url": "https://api.example.com/c",
        "headers": [ { "name": "x-conv", "value": "1" } ],
        "responses": []
    }"#;
    fs::write(dir.join(".apic/template/convention.json"), conv).unwrap();
    fs::write(
        dir.join(".apic/template/graphql.json"),
        r#"{ "headers": [ { "name": "x-gql", "value": "1" } ] }"#,
    )
    .unwrap();

    // No --use-template + multiple templates + non-interactive -> convention.json.
    apic(&dir)
        .args(["create", "-f", "q.json"])
        .assert()
        .success();

    let created = fs::read_to_string(dir.join("contracts/q.json")).unwrap();
    assert!(created.contains("x-conv"));
    assert!(!created.contains("x-gql"));
}

#[test]
fn create_unknown_use_template_errors_with_available() {
    let dir = init_project("bad_use_template");
    fs::write(dir.join(".apic/template/graphql.json"), "{}").unwrap();
    apic(&dir)
        .args(["create", "-f", "q.json", "--use-template", "zzz_no_match"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no template matching"))
        .stderr(predicate::str::contains("convention.json"));
}

#[test]
fn remove_template_deletes_named_template() {
    let dir = init_project("remove_template");
    // Author a second template, then remove it by (fuzzy) name.
    apic(&dir)
        .args(["create", "--template", "billing"])
        .assert()
        .success();
    assert!(dir.join(".apic/template/billing.json").exists());

    apic(&dir)
        .args(["remove", "--template", "billing"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed"));
    assert!(!dir.join(".apic/template/billing.json").exists());
}

#[test]
fn remove_template_can_remove_convention_default() {
    let dir = init_project("remove_template_default");
    assert!(dir.join(".apic/template/convention.json").exists());
    apic(&dir)
        .args(["remove", "--template", "convention"])
        .assert()
        .success();
    assert!(!dir.join(".apic/template/convention.json").exists());
}

#[test]
fn remove_unknown_template_errors_with_available() {
    let dir = init_project("remove_template_missing");
    apic(&dir)
        .args(["remove", "--template", "zzz_no_match"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("no template matching"))
        .stderr(predicate::str::contains("convention.json"));
}

#[test]
fn validate_template_checks_all_templates_and_fails_on_any_invalid() {
    let dir = init_project("validate_all_templates");
    // convention.json is valid (seeded); add a malformed second template.
    fs::write(dir.join(".apic/template/broken.json"), "{ not json").unwrap();
    apic(&dir)
        .args(["validate", "--template"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("FAIL"))
        .stdout(predicate::str::contains("broken.json"));
}

#[test]
fn validate_template_passes_when_all_templates_valid() {
    let dir = init_project("validate_all_valid");
    // A second, valid template alongside the seeded convention.json.
    apic(&dir)
        .args(["create", "--template", "mobile"])
        .assert()
        .success();
    apic(&dir)
        .args(["validate", "--template"])
        .assert()
        .success()
        .stdout(predicate::str::contains("convention.json"))
        .stdout(predicate::str::contains("mobile.json"));
}

#[test]
fn validate_template_reports_none_when_dir_empty() {
    let dir = init_project("validate_no_templates");
    fs::remove_file(dir.join(".apic/template/convention.json")).unwrap();
    apic(&dir)
        .args(["validate", "--template"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No project template found"));
}

#[test]
fn create_with_curl_flags_writes_a_readable_contract() {
    let dir = init_project("create_curl");
    fs::write(dir.join("body.json"), r#"{"username":"rizukirr"}"#).unwrap();
    fs::write(dir.join("ok.json"), r#"{"token":"abc"}"#).unwrap();
    apic(&dir)
        .args([
            "create",
            "-f",
            "auth/login",
            "-X",
            "POST",
            "https://api/auth/login?remember=true",
            "-H",
            "Content-Type: application/json",
            "-d",
            "@body.json",
            "--response",
            "200:OK",
            "--response-body",
            "200",
            "@ok.json",
            "--response-header",
            "200",
            "X-Rate: 10",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("created"));
    assert!(dir.join("contracts/auth/login.json").exists());

    apic(&dir)
        .args(["read", "-f", "auth/login"])
        .assert()
        .success()
        .stdout(predicate::str::contains("POST"))
        .stdout(predicate::str::contains("https://api/auth/login"))
        .stdout(predicate::str::contains("remember"))
        .stdout(predicate::str::contains("Content-Type"))
        .stdout(predicate::str::contains("rizukirr"))
        .stdout(predicate::str::contains("\"token\": \"abc\""));

    // `read` does not render response headers, so check the file for those.
    let written = fs::read_to_string(dir.join("contracts/auth/login.json")).unwrap();
    assert!(written.contains("\"name\": \"login\""), "{written}");
    assert!(written.contains("X-Rate"), "{written}");
}

#[test]
fn create_decodes_the_query_and_send_encodes_it_once() {
    let dir = init_project("decode_query");
    apic(&dir)
        .args(["create", "-f", "q.json", "http://h/p?q=a%20b%26c&%24top=5"])
        .assert()
        .success();
    let text = fs::read_to_string(dir.join("contracts/q.json")).unwrap();
    let contract: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(contract["query"][0]["value"], "a b&c");
    let out = apic(&dir)
        .args(["send", "-f", "q", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(json_out(&out)["url"], "http://h/p?q=a%20b%26c&$top=5");
}

#[test]
fn edit_changes_only_the_passed_fields() {
    let dir = init_project("edit_only");
    apic(&dir)
        .args([
            "create",
            "-f",
            "auth/login.json",
            "-H",
            "Accept: */*",
            "-H",
            "DeviceID: 42",
            "-d",
            r#"{"user":"a"}"#,
        ])
        .assert()
        .success();
    let before = fs::read_to_string(dir.join("contracts/auth/login.json")).unwrap();

    apic(&dir)
        .args(["edit", "-f", "login", "-H", "X-Trace: 1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("updated"));

    let after = fs::read_to_string(dir.join("contracts/auth/login.json")).unwrap();
    let before: serde_json::Value = serde_json::from_str(&before).unwrap();
    let mut after: serde_json::Value = serde_json::from_str(&after).unwrap();
    let headers = after["headers"].as_array_mut().unwrap();
    let added = headers.pop().unwrap();
    assert_eq!(added["name"], "X-Trace");
    assert_eq!(added["value"], "1");
    assert_eq!(after, before);

    apic(&dir)
        .args(["edit", "-f", "login", "-H", "DeviceID:"])
        .assert()
        .success();
    let removed = fs::read_to_string(dir.join("contracts/auth/login.json")).unwrap();
    assert!(!removed.contains("DeviceID"));
    assert!(removed.contains("X-Trace"));
    assert!(removed.contains("\"user\": \"a\""));
}

#[test]
fn edit_keeps_unknown_keys_and_numbers_as_written() {
    let dir = init_project("edit_keeps");
    let path = dir.join("contracts/user.json");
    fs::write(
        &path,
        r#"{"name":"user","method":"POST","url":"https://h","owner":"core",
            "headers":[{"name":"A","value":"1","note":"kept"}],
            "request":{"id":12345678901234567890123,"price":1.50},"responses":[]}"#,
    )
    .unwrap();
    apic(&dir)
        .args(["edit", "-f", "user", "--name", "renamed"])
        .assert()
        .success();
    let text = fs::read_to_string(&path).unwrap();
    for kept in [
        r#""name": "renamed""#,
        r#""owner": "core""#,
        r#""note": "kept""#,
        r#""id": 12345678901234567890123"#,
        r#""price": 1.50"#,
    ] {
        assert!(text.contains(kept), "{kept} not in {text}");
    }
}

#[test]
fn edit_keeps_numbers_in_a_grpc_message_flag() {
    let dir = init_project("edit_grpc_number");
    let path = dir.join("contracts/rpc.json");
    fs::write(
        &path,
        r#"{"name":"rpc","method":"POST","url":"http://h","headers":[],
            "grpc":{"proto":"p.proto","service":"s","rpc":"r"},"responses":[]}"#,
    )
    .unwrap();
    apic(&dir)
        .args(["edit", "-f", "rpc", "--grpc-message"])
        .arg(r#"{"id":12345678901234567890123}"#)
        .assert()
        .success();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""id": 12345678901234567890123"#), "{text}");
}

#[test]
fn validate_allows_a_missing_optional_template_header() {
    let dir = init_project("validate_optional_header");
    let contract = |header: &str| {
        format!(
            r#"{{"name":"a","method":"GET","url":"https://h","headers":[{{"name":"{header}","value":"v"}}],"responses":[]}}"#
        )
    };
    let path = dir.join("contracts/a.json");
    fs::write(&path, contract("Content-Type")).unwrap();
    apic(&dir).arg("validate").assert().success();
    fs::write(&path, contract("Authorization")).unwrap();
    apic(&dir)
        .arg("validate")
        .assert()
        .code(3)
        .stdout(predicate::str::contains("missing header `Content-Type`"));
}

/// Runs a failing `edit` and asserts the contract file is byte-for-byte
/// unchanged.
fn assert_edit_fails_unchanged(dir: &Path, rel: &str, args: &[&str], message: &str) {
    let path = dir.join("contracts").join(rel);
    let before = fs::read(&path).unwrap();
    apic(dir)
        .args(["edit", "-f", rel])
        .args(args)
        .assert()
        .failure()
        .stderr(predicate::str::contains(message));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn edit_data_on_a_multipart_body_fails_and_writes_nothing() {
    let dir = init_project("edit_multipart");
    apic(&dir)
        .args([
            "create",
            "-f",
            "upload.json",
            "-F",
            "avatar=@me.png;type=image/png",
        ])
        .assert()
        .success();
    assert_edit_fails_unchanged(&dir, "upload.json", &["-d", "{}"], "apic open");
}

#[test]
fn edit_unknown_response_code_fails_and_writes_nothing() {
    let dir = init_project("edit_unknown_code");
    apic(&dir)
        .args(["create", "-f", "a.json", "--response", "200:OK"])
        .assert()
        .success();
    assert_edit_fails_unchanged(
        &dir,
        "a.json",
        &["--response-body", "500", "{}"],
        "--response 500",
    );
    assert_edit_fails_unchanged(
        &dir,
        "a.json",
        &["--response-header", "404", "X-A: b"],
        "--response 404",
    );
}

#[test]
fn edit_invalid_result_writes_nothing() {
    let dir = init_project("edit_invalid");
    // Two request bodies: the flags apply, but the result cannot validate.
    let broken = r#"{
        "name": "x",
        "method": "POST",
        "url": "https://api.example.com/x",
        "headers": [],
        "request": { "a": 1 },
        "multipart": [ { "name": "f", "filename": "f.png" } ],
        "responses": []
    }"#;
    fs::write(dir.join("contracts/x.json"), broken).unwrap();
    assert_edit_fails_unchanged(&dir, "x.json", &["-H", "A: b"], "one body");
}

#[test]
fn ambiguous_name_lists_candidates() {
    let dir = init_project("ambiguous_edit");
    for f in ["user/user.json", "auth/user.json"] {
        apic(&dir).args(["create", "-f", f]).assert().success();
    }
    apic(&dir)
        .args(["edit", "-f", "user", "-H", "A: b"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("is ambiguous"))
        .stderr(predicate::str::contains("user/user.json"))
        .stderr(predicate::str::contains("auth/user.json"));
}

#[test]
fn remove_yes_deletes_without_asking() {
    let dir = init_project("remove_yes");
    apic(&dir)
        .args(["create", "-f", "a.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["remove", "-y", "-f", "a"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Removed"));
    assert!(!dir.join("contracts/a.json").exists());
}

/// Serves one request on 127.0.0.1 with the raw `reply`, handing back the raw
/// request bytes.
fn serve_once(reply: &'static str) -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .map_or(0, |v| v.trim().parse::<usize>().unwrap());
                let body = &buf[end + 4..];
                let complete = if head.contains("transfer-encoding: chunked") {
                    body.ends_with(b"0\r\n\r\n")
                } else {
                    body.len() >= len
                };
                if complete {
                    break;
                }
            }
        }
        stream.write_all(reply.as_bytes()).unwrap();
        tx.send(buf).unwrap();
    });
    (format!("http://{addr}"), rx)
}

const SEND_OK: &str = "HTTP/1.1 201 Created\r\nX-Test: yes\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";

/// A reply sent before the whole request is read can be lost when the
/// connection closes, so the server waits for the final chunk.
#[test]
fn serve_once_reads_through_the_final_chunk() {
    use std::io::Write;
    let (url, rx) = serve_once(SEND_OK);
    let mut client = std::net::TcpStream::connect(url.trim_start_matches("http://")).unwrap();
    client
        .write_all(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n")
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let _ = client.write_all(b"0\r\n\r\n");
    let request = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(request.ends_with(b"\r\n\r\n0\r\n\r\n"), "{request:?}");
}

fn send_project(tag: &str) -> PathBuf {
    let dir = init_project(tag);
    fs::write(
        dir.join("contracts/get_user.json"),
        r#"{"name":"get user","method":"GET","url":"$base/users/{id}",
            "headers":[{"name":"Authorization","value":"Bearer $token"}],"responses":[]}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join(".apic/env")).unwrap();
    dir
}

#[test]
fn send_fills_env_with_local_override_and_var_flag() {
    let dir = send_project("send_env");
    let (base, rx) = serve_once(SEND_OK);
    fs::write(
        dir.join(".apic/env/dev.toml"),
        format!("base = \"{base}\"\ntoken = \"shared\"\nid = \"1\"\n"),
    )
    .unwrap();
    fs::write(dir.join(".apic/env/dev.local.toml"), "token = \"secret\"\n").unwrap();
    apic(&dir)
        .args([
            "send", "-f", "get_user", "--env", "dev", "--var", "id=5", "-i",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("HTTP 201 Created"))
        .stdout(predicate::str::contains("x-test: yes"))
        .stdout(predicate::str::contains("{\"ok\":true}"))
        .stderr(predicate::str::contains("201"));
    let raw = String::from_utf8(rx.recv().unwrap()).unwrap();
    assert!(raw.starts_with("GET /users/5 HTTP/1.1\r\n"), "{raw}");
    assert!(
        raw.to_ascii_lowercase()
            .contains("authorization: bearer secret\r\n"),
        "{raw}"
    );
    let ignore = fs::read_to_string(dir.join(".apic/.gitignore")).unwrap();
    assert!(ignore.lines().any(|l| l == "env/*.local.toml"));
}

#[test]
fn send_refuses_unfilled_path_param_and_warns_on_undefined() {
    let dir = send_project("send_refuse");
    fs::write(
        dir.join(".apic/env/dev.toml"),
        "base = \"http://127.0.0.1:9\"\n",
    )
    .unwrap();
    apic(&dir)
        .args(["send", "-f", "get_user", "--env", "dev"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--var id="))
        .stderr(predicate::str::contains("$token"));
}

#[test]
fn send_unknown_env_lists_available() {
    let dir = send_project("send_unknown_env");
    fs::write(dir.join(".apic/env/dev.toml"), "").unwrap();
    apic(&dir)
        .args(["send", "-f", "get_user", "--env", "prod"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("dev"));
}

#[test]
fn env_lists_names_with_local_flag_and_no_values() {
    let dir = init_project("env_list");
    fs::create_dir_all(dir.join(".apic/env")).unwrap();
    fs::write(dir.join(".apic/env/dev.toml"), "token = \"shh\"\n").unwrap();
    fs::write(dir.join(".apic/env/dev.local.toml"), "token = \"shh2\"\n").unwrap();
    fs::write(dir.join(".apic/env/prod.toml"), "").unwrap();
    apic(&dir)
        .args(["env"])
        .assert()
        .success()
        .stdout(predicate::str::contains("dev (+local)"))
        .stdout(predicate::str::contains("prod"))
        .stdout(predicate::str::contains("shh").not());
}

#[test]
fn vars_convert_is_dry_until_write() {
    let dir = init_project("vars_convert");
    let file = dir.join("contracts/a.json");
    let original = r#"{"name":"a","method":"GET","url":"{{baseUrl}}/x","headers":[{"name":"A","value":"Bearer {{tok}}"}],"responses":[]}"#;
    fs::write(&file, original).unwrap();
    apic(&dir)
        .args(["vars", "--convert"])
        .assert()
        .success()
        .stdout(predicate::str::contains("a.json"));
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    apic(&dir)
        .args(["vars", "--convert", "--write"])
        .assert()
        .success();
    let converted = fs::read_to_string(&file).unwrap();
    assert!(converted.contains("\"$baseUrl/x\""), "{converted}");
    assert!(converted.contains("Bearer $tok"), "{converted}");
}

#[test]
fn vars_convert_keeps_a_dollar_before_a_variable() {
    let dir = init_project("vars_convert_dollar");
    let file = dir.join("contracts/a.json");
    fs::write(
        &file,
        r#"{"name":"a","method":"POST","url":"http://h/x","headers":[],"request":{"price":"${{amount}}"},"responses":[]}"#,
    )
    .unwrap();
    apic(&dir)
        .args(["vars", "--convert", "--write"])
        .assert()
        .success();
    let converted = fs::read_to_string(&file).unwrap();
    assert!(converted.contains(r#""price":"$$$amount""#), "{converted}");
}

/// Parses stdout as exactly one JSON document.
fn json_out(out: &std::process::Output) -> serde_json::Value {
    serde_json::from_slice(&out.stdout).expect("stdout is one JSON document")
}

#[test]
fn unknown_flag_is_a_usage_error_with_exit_1() {
    let dir = fresh_dir("json_usage");
    apic(&dir).args(["list", "--nope"]).assert().code(1);
    let out = apic(&dir)
        .args(["list", "--nope", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json_out(&out)["error"]["kind"], "usage");
}

#[test]
fn outside_a_project_is_not_initialized_with_exit_1() {
    let dir = fresh_dir("json_noproject");
    apic(&dir).arg("list").assert().code(1);
    let out = apic(&dir).args(["list", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json_out(&out)["error"]["kind"], "not_initialized");
}

#[test]
fn read_with_no_match_is_not_found_with_exit_2() {
    let dir = init_project("json_read_missing");
    let out = apic(&dir)
        .args(["read", "-f", "zzz_no_match_zzz", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(json_out(&out)["error"]["kind"], "not_found");
}

#[test]
fn ambiguous_query_exits_2() {
    let dir = init_project("json_ambiguous");
    for f in ["user/user.json", "auth/user.json"] {
        apic(&dir).args(["create", "-f", f]).assert().success();
    }
    apic(&dir).args(["read", "-f", "user"]).assert().code(2);
    let out = apic(&dir)
        .args(["read", "-f", "user", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(json_out(&out)["error"]["kind"], "ambiguous");
}

#[test]
fn validate_failure_exits_3_with_results() {
    let dir = init_project("json_validate_fail");
    apic(&dir)
        .args(["create", "-f", "good.json"])
        .assert()
        .success();
    fs::write(dir.join("contracts/broken.json"), "{ not json").unwrap();
    apic(&dir).arg("validate").assert().code(3);
    let out = apic(&dir).args(["validate", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    let doc = json_out(&out);
    assert_eq!(doc["failed"], 1);
    assert_eq!(doc["passed"], 1);
    let broken = doc["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == "broken.json")
        .expect("broken.json is reported");
    assert_eq!(broken["ok"], false);
    assert!(broken["error"].is_string());
}

#[test]
fn send_to_a_closed_port_is_network_with_exit_4() {
    let dir = init_project("json_send_closed");
    fs::write(
        dir.join("contracts/down.json"),
        r#"{"name":"down","method":"GET","url":"http://127.0.0.1:1/","headers":[],"responses":[]}"#,
    )
    .unwrap();
    apic(&dir)
        .args(["send", "-f", "down", "--timeout", "5"])
        .assert()
        .code(4);
    let out = apic(&dir)
        .args(["send", "-f", "down", "--timeout", "5", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4));
    assert_eq!(json_out(&out)["error"]["kind"], "network");
}

#[test]
fn send_an_unsendable_url_or_header_exits_1() {
    let dir = init_project("send_unsendable");
    let get = |url: &str, headers: &str, extra: &str| {
        format!(
            r#"{{"name":"bad","method":"GET","url":"{url}","headers":[{headers}],{extra}"responses":[]}}"#
        )
    };
    let ws = r#""websocket":{"messages":[],"timeout_ms":50},"#;
    for contract in [
        get("http://127.0.0.1:1/$v", "", ""),
        get("http://127.0.0.1:99999/", "", ""),
        get("http://:80/", "", ""),
        get("http://127.0.0.1:1/", r#"{"name":"X Y","value":"1"}"#, ""),
        get("ws://$v/", "", ws),
        get("ws://127.0.0.1:1/", r#"{"name":"X Y","value":"1"}"#, ws),
    ] {
        fs::write(dir.join("contracts/bad.json"), &contract).unwrap();
        for dry_run in [false, true] {
            let mut cmd = apic(&dir);
            cmd.args(["send", "-f", "bad", "--json", "--var", "v=se cret"]);
            if dry_run {
                cmd.arg("--dry-run");
            }
            let out = cmd.output().unwrap();
            assert_eq!(out.status.code(), Some(1), "{contract}");
            let error = &json_out(&out)["error"];
            assert_eq!(error["kind"], "error", "{contract}");
            assert!(!error.to_string().contains("se cret"), "{error}");
        }
    }
}

#[test]
fn send_an_unsendable_grpc_url_exits_1() {
    for (tag, url) in [("space", "grpc://$tok"), ("port", "grpc://127.0.0.1:99999")] {
        let dir = grpc_project(
            &format!("grpc_unsendable_{tag}"),
            url,
            "Say",
            r#"[{"text":"hi"}]"#,
            "null",
        );
        for extra in [&[][..], &["--dry-run"][..]] {
            apic(&dir)
                .args(["send", "-f", "g", "--var", "tok=se cret"])
                .args(extra)
                .assert()
                .code(1)
                .stderr(predicate::str::contains("se cret").not());
        }
    }
}

#[test]
fn remove_in_json_mode_needs_yes() {
    let dir = init_project("json_remove_no_yes");
    apic(&dir)
        .args(["create", "-f", "a.json"])
        .assert()
        .success();
    let out = apic(&dir)
        .args(["remove", "-f", "a", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json_out(&out)["error"]["kind"], "usage");
    assert!(dir.join("contracts/a.json").exists());
}

#[test]
fn help_exits_0_with_text() {
    let dir = fresh_dir("json_help");
    apic(&dir)
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
    apic(&dir)
        .args(["--help", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn list_json_prints_contract_paths() {
    let dir = init_project("json_list");
    apic(&dir)
        .args(["create", "-f", "auth/login.json"])
        .assert()
        .success();
    apic(&dir)
        .args(["create", "-f", "user.json"])
        .assert()
        .success();
    let out = apic(&dir).args(["list", "--json"]).output().unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    let paths: Vec<&str> = doc["contracts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap())
        .collect();
    assert!(
        paths.iter().any(|p| p.ends_with("auth/login.json")),
        "{paths:?}"
    );
    assert!(paths.iter().any(|p| p.ends_with("user.json")), "{paths:?}");

    // The flag is global: before the subcommand gives the same document.
    let before = apic(&dir).args(["--json", "list"]).output().unwrap();
    assert_eq!(json_out(&before), doc);

    let out = apic(&dir)
        .args(["list", "--filter", "zzz_no_match_zzz", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(json_out(&out)["contracts"], serde_json::json!([]));
}

#[test]
fn read_json_prints_the_stored_contract_filtered_by_status() {
    let dir = init_project("json_read");
    apic(&dir)
        .args([
            "create",
            "-f",
            "a.json",
            "--response",
            "200:OK",
            "--response",
            "404:Missing",
        ])
        .assert()
        .success();
    let out = apic(&dir)
        .args(["read", "-f", "a", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["name"], "a");
    assert!(doc["responses"].as_array().unwrap().len() >= 2);

    let out = apic(&dir)
        .args(["read", "-f", "a", "--status", "404", "--json"])
        .output()
        .unwrap();
    let responses = json_out(&out)["responses"].clone();
    let codes: Vec<u64> = responses
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["code"].as_u64().unwrap())
        .collect();
    assert!(!codes.is_empty());
    assert!(codes.iter().all(|c| *c == 404), "{codes:?}");
}

#[test]
fn validate_json_reports_every_contract() {
    let dir = init_project("json_validate_ok");
    apic(&dir)
        .args(["create", "-f", "good.json"])
        .assert()
        .success();
    let out = apic(&dir).args(["validate", "--json"]).output().unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["failed"], 0);
    assert_eq!(doc["results"][0]["path"], "good.json");
    assert_eq!(doc["results"][0]["ok"], true);

    let out = apic(&dir)
        .args(["validate", "--template", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(json_out(&out)["failed"], 0);
}

#[test]
fn config_and_init_json() {
    let dir = fresh_dir("json_init");
    let out = apic(&dir).args(["init", "--json"]).output().unwrap();
    assert!(out.status.success());
    assert_eq!(json_out(&out)["status"], "initialized");

    let out = apic(&dir).args(["config", "--json"]).output().unwrap();
    assert!(out.status.success());
    assert!(json_out(&out)["working_dir"].is_string());
}

#[test]
fn env_json_lists_environments_without_values() {
    let dir = init_project("json_env");
    fs::create_dir_all(dir.join(".apic/env")).unwrap();
    fs::write(dir.join(".apic/env/staging.toml"), "token = \"secret\"\n").unwrap();
    let out = apic(&dir).args(["env", "--json"]).output().unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["environments"][0]["name"], "staging");
    assert_eq!(doc["environments"][0]["has_local"], false);
    assert!(!String::from_utf8_lossy(&out.stdout).contains("secret"));
}

#[test]
fn vars_convert_json_reports_files() {
    let dir = init_project("json_vars");
    fs::write(
        dir.join("contracts/a.json"),
        r#"{"name":"a","method":"GET","url":"{{baseUrl}}/x","headers":[],"responses":[]}"#,
    )
    .unwrap();
    let out = apic(&dir)
        .args(["vars", "--convert", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["written"], false);
    assert!(doc["total"].as_u64().unwrap() >= 1);
    assert!(
        doc["files"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("a.json")
    );
}

#[test]
fn create_edit_remove_json_report_actions() {
    let dir = init_project("json_actions");
    let out = apic(&dir)
        .args(["create", "-f", "a.json", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["action"], "created");
    assert_eq!(doc["path"], "a.json");

    let out = apic(&dir)
        .args(["edit", "-f", "a", "-H", "X-Trace: 1", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(json_out(&out)["action"], "updated");

    let out = apic(&dir)
        .args(["remove", "-f", "a", "--yes", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(json_out(&out)["action"], "removed");
    assert!(!dir.join("contracts/a.json").exists());
}

#[test]
fn create_template_json_reports_a_project_relative_path() {
    let dir = init_project("json_create_template");
    let out = apic(&dir)
        .args(["create", "--template", "extra", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(json_out(&out)["path"], ".apic/template/extra.json");
}

#[test]
fn open_json_reports_the_path() {
    let dir = init_project("json_open");
    apic(&dir)
        .args(["create", "-f", "a.json"])
        .assert()
        .success();
    let out = apic(&dir)
        .args(["open", "-f", "a", "--editor", "true", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(json_out(&out)["path"], "a.json");
}

#[test]
fn convert_json_reports_written_count() {
    let dir = init_project("json_convert");
    let fixture = format!(
        "{}/tests/fixtures/convert/petstore-v2.1.0.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let out = apic(&dir)
        .args(["convert", "--postman", &fixture, "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert!(doc["written"].as_u64().unwrap() >= 1);
    assert!(doc["destination"].is_string());
}

/// A project with one GET contract pointed at `url`.
fn json_send_project(tag: &str, url: &str) -> PathBuf {
    let dir = init_project(tag);
    fs::write(
        dir.join("contracts/ping.json"),
        format!(
            r#"{{"name":"ping","method":"GET","url":"{url}/ping","headers":[],"responses":[]}}"#
        ),
    )
    .unwrap();
    dir
}

#[test]
fn send_json_embeds_a_json_body() {
    let (url, _rx) = serve_once(SEND_OK);
    let dir = json_send_project("json_send_json", &url);
    let out = apic(&dir)
        .args(["send", "-f", "ping", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["status"], 201);
    assert_eq!(doc["body_encoding"], "json");
    assert_eq!(doc["body"]["ok"], true);
    assert!(doc["headers"].as_array().unwrap().iter().any(|h| {
        h["name"].as_str().unwrap().eq_ignore_ascii_case("x-test") && h["value"] == "yes"
    }));
    assert!(doc["elapsed_ms"].is_u64());
}

#[test]
fn send_json_keeps_a_text_body_as_a_string() {
    let (url, _rx) =
        serve_once("HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello");
    let dir = json_send_project("json_send_text", &url);
    let out = apic(&dir)
        .args(["send", "-f", "ping", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["body_encoding"], "text");
    assert_eq!(doc["body"], "hello");
}

/// Serves one request on 127.0.0.1 with the raw `reply` bytes, for bodies
/// that are not valid UTF-8.
fn serve_once_bytes(reply: &'static [u8]) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        stream.write_all(reply).unwrap();
    });
    format!("http://{addr}")
}

#[test]
fn send_json_encodes_a_binary_body_as_base64() {
    let url = serve_once_bytes(
        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n\xff\xfe",
    );
    let dir = json_send_project("json_send_binary", &url);
    let out = apic(&dir)
        .args(["send", "-f", "ping", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc = json_out(&out);
    assert_eq!(doc["body_encoding"], "base64");
    assert_eq!(doc["body"], "//4=");
}

#[test]
fn send_json_exits_0_on_a_404() {
    let (url, _rx) =
        serve_once("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let dir = json_send_project("json_send_404", &url);
    let out = apic(&dir)
        .args(["send", "-f", "ping", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_out(&out)["status"], 404);
}

#[test]
fn template_queries_use_not_found_and_ambiguous() {
    let dir = init_project("json_template_kinds");
    let out = apic(&dir)
        .args(["remove", "--template", "zzz_no_match_zzz", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(json_out(&out)["error"]["kind"], "not_found");

    apic(&dir)
        .args([
            "create",
            "-f",
            "a.json",
            "--use-template",
            "zzz_no_match_zzz",
        ])
        .assert()
        .code(2);

    let template = dir.join(".apic/template/convention.json");
    fs::copy(&template, dir.join(".apic/template/svc-one.json")).unwrap();
    fs::copy(&template, dir.join(".apic/template/svc-two.json")).unwrap();
    let out = apic(&dir)
        .args(["remove", "--template", "svc", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(json_out(&out)["error"]["kind"], "ambiguous");
    assert!(dir.join(".apic/template/svc-one.json").exists());
}

/// A raw HTTP/1.1 reply with `status` (e.g. `200 OK`) and a JSON `body`.
fn http_reply(status: &str, body: &str) -> &'static str {
    Box::leak(
        format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_boxed_str(),
    )
}

/// A project with one contract at `contracts/<rel>`.
fn check_project(tag: &str, rel: &str, method: &str, url: &str, responses: &str) -> PathBuf {
    let dir = init_project(tag);
    let path = dir.join("contracts").join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!(
            r#"{{"name":"c","method":"{method}","url":"{url}","headers":[],"responses":{responses}}}"#
        ),
    )
    .unwrap();
    dir
}

const CHECK_200: &str = r#"[{"code":200,"description":"ok","schema":{"id":1,"name":"x"}}]"#;

#[test]
fn check_passes_when_the_live_body_matches() {
    let (url, _rx) = serve_once(http_reply("200 OK", r#"{"id":7,"name":"a","extra":true}"#));
    let dir = check_project(
        "check_pass",
        "ping.json",
        "GET",
        &format!("{url}/ping"),
        CHECK_200,
    );
    let out = apic(&dir)
        .args(["check", "-f", "ping", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let doc = json_out(&out);
    assert_eq!(doc["results"][0]["result"], "pass");
    assert_eq!(doc["passed"], 1);
}

#[test]
fn check_prints_a_text_summary() {
    let (url, _rx) = serve_once(http_reply("200 OK", r#"{"id":7,"name":"a"}"#));
    let dir = check_project(
        "check_text",
        "ping.json",
        "GET",
        &format!("{url}/ping"),
        CHECK_200,
    );
    apic(&dir)
        .args(["check", "-f", "ping"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1 passed, 0 mismatched, 0 skipped, 0 failed",
        ));
}

#[test]
fn check_wrong_type_is_a_mismatch_with_exit_5() {
    let (url, _rx) = serve_once(http_reply("200 OK", r#"{"id":"7","name":"a"}"#));
    let dir = check_project(
        "check_type",
        "ping.json",
        "GET",
        &format!("{url}/ping"),
        CHECK_200,
    );
    let out = apic(&dir)
        .args(["check", "-f", "ping", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(5));
    let doc = json_out(&out);
    assert_eq!(doc["results"][0]["result"], "mismatch");
    let paths: Vec<&str> = doc["results"][0]["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"$.id"), "{paths:?}");
}

#[test]
fn check_undocumented_status_is_a_mismatch() {
    let (url, _rx) = serve_once(http_reply("500 Internal Server Error", "{}"));
    let dir = check_project(
        "check_500",
        "ping.json",
        "GET",
        &format!("{url}/ping"),
        CHECK_200,
    );
    apic(&dir).args(["check", "-f", "ping"]).assert().code(5);
}

#[test]
fn check_status_flag_requires_that_status() {
    let (url, _rx) = serve_once(http_reply("200 OK", r#"{"id":7,"name":"a"}"#));
    let dir = check_project(
        "check_status",
        "ping.json",
        "GET",
        &format!("{url}/ping"),
        CHECK_200,
    );
    apic(&dir)
        .args(["check", "-f", "ping", "--status", "404"])
        .assert()
        .code(5);
}

#[test]
fn check_folder_run_skips_unsafe_methods_unless_asked() {
    let created = r#"[{"code":201,"description":"created","schema":{"ok":true}}]"#;
    let dir = check_project(
        "check_unsafe",
        "api/create.json",
        "POST",
        "http://127.0.0.1:1/items",
        created,
    );
    let out = apic(&dir)
        .args(["check", "-f", "api/", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let doc = json_out(&out);
    assert_eq!(doc["skipped"], 1);
    assert_eq!(doc["results"][0]["result"], "skipped");

    let (url, rx) = serve_once(SEND_OK);
    fs::write(
        dir.join("contracts/api/create.json"),
        format!(
            r#"{{"name":"c","method":"POST","url":"{url}/items","headers":[],"responses":{created}}}"#
        ),
    )
    .unwrap();
    let out = apic(&dir)
        .args(["check", "-f", "api/", "--unsafe", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_out(&out)["passed"], 1);
    let request = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(request.starts_with(b"POST "));
}

#[test]
fn check_connection_failure_exits_4() {
    let dir = check_project(
        "check_down",
        "down.json",
        "GET",
        "http://127.0.0.1:1/",
        CHECK_200,
    );
    let out = apic(&dir)
        .args(["check", "-f", "down", "--timeout", "5", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(4));
    assert_eq!(json_out(&out)["error"]["kind"], "network");
}

/// A project with a POST login contract using `$base`, `$token` and `$email`,
/// and a `dev` environment that defines them, the token being a secret.
fn dry_run_project(tag: &str) -> PathBuf {
    let dir = init_project(tag);
    fs::write(
        dir.join("contracts/login.json"),
        r#"{"name":"login","method":"POST","url":"$base/login",
            "headers":[{"name":"Authorization","value":"Bearer $token"}],
            "request":{"email":"$email"},"responses":[]}"#,
    )
    .unwrap();
    fs::create_dir_all(dir.join(".apic/env")).unwrap();
    fs::write(
        dir.join(".apic/env/dev.toml"),
        "base = \"http://127.0.0.1:1\"\nemail = \"a@b.c\"\n",
    )
    .unwrap();
    fs::write(
        dir.join(".apic/env/dev.local.toml"),
        "token = \"s3cret-token\"\n",
    )
    .unwrap();
    dir
}

#[test]
fn a_contract_that_is_not_utf8_exits_3() {
    let dir = init_project("not_utf8");
    fs::write(dir.join("contracts/bad.json"), b"{\"name\":\"\xff\xfe\"}").unwrap();
    let commands: [&[&str]; 5] = [
        &["send", "-f", "bad"],
        &["check", "-f", "bad"],
        &["read", "-f", "bad"],
        &["edit", "-f", "bad", "http://h/"],
        &["export", "--postman", "out.json", "-f", "bad"],
    ];
    for args in commands {
        let out = apic(&dir).args(args).arg("--json").output().unwrap();
        assert_eq!(out.status.code(), Some(3), "{args:?}");
        assert_eq!(json_out(&out)["error"]["kind"], "invalid", "{args:?}");
    }

    let out = apic(&dir).args(["check", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    let doc = json_out(&out);
    assert_eq!(doc["results"][0]["result"], "error");
    assert_eq!(doc["results"][0]["error"]["kind"], "invalid");
}

#[test]
fn check_never_sends_an_invalid_contract() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("grpc://{}", listener.local_addr().unwrap());
    let dir = grpc_project("check_invalid", &url, "Say", r#"[{"text":"hi"}]"#, "null");
    let path = dir.join("contracts/g.json");
    let marked_get = fs::read_to_string(&path).unwrap().replace("POST", "GET");
    fs::write(&path, marked_get).unwrap();

    let run = ["check", "--var", "tok=t", "--timeout", "2", "--json"];
    let out = apic(&dir).args(run).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    let doc = json_out(&out);
    assert_eq!(doc["failed"], 1);
    assert_eq!(doc["results"][0]["path"], "g.json");
    assert_eq!(doc["results"][0]["error"]["kind"], "invalid");

    let out = apic(&dir).args(run).args(["-f", "g"]).output().unwrap();
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(json_out(&out)["error"]["kind"], "invalid");

    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn check_prints_paths_that_dash_f_accepts() {
    let dir = check_project(
        "check_paths",
        "api/ping.json",
        "POST",
        "http://127.0.0.1:1/",
        CHECK_200,
    );
    let out = apic(&dir).args(["check", "--json"]).output().unwrap();
    assert_eq!(json_out(&out)["results"][0]["path"], "api/ping.json");
    apic(&dir)
        .arg("check")
        .assert()
        .success()
        .stdout(predicate::str::contains("skipped   api/ping.json   POST"));
    apic(&dir)
        .args(["read", "-f", "api/ping.json"])
        .assert()
        .success();
}

#[test]
fn check_head_compares_status_and_headers_only() {
    let documented = r#"[{"code":200,"description":"ok","schema":{"id":1},
        "headers":[{"name":"X-Total","value":"1","required":true}]}]"#;
    for (reply, code) in [
        (
            "HTTP/1.1 200 OK\r\nX-Total: 5\r\nContent-Length: 11\r\nConnection: close\r\n\r\n",
            0,
        ),
        (
            "HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n",
            5,
        ),
    ] {
        let (url, _rx) = serve_once(reply);
        let dir = check_project("check_head", "ping.json", "HEAD", &url, documented);
        let out = apic(&dir)
            .args(["check", "-f", "ping", "--json"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        if code == 5 {
            let found = &json_out(&out)["results"][0]["differences"];
            assert_eq!(found.as_array().unwrap().len(), 1);
            assert_eq!(found[0]["path"], "headers.X-Total");
        }
    }
}

#[test]
fn check_passes_a_documented_text_body() {
    let (url, _rx) = serve_once(
        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong",
    );
    let documented = r#"[{"code":200,"description":"ok","schema":"OK"}]"#;
    let dir = check_project("check_text_body", "ping.json", "GET", &url, documented);
    apic(&dir).args(["check", "-f", "ping"]).assert().success();
}

#[test]
fn send_dry_run_json_sends_nothing_and_redacts() {
    let dir = dry_run_project("dry_json");
    let out = apic(&dir)
        .args(["send", "-f", "login", "--env", "dev", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stdout.contains("s3cret-token"), "{stdout}");
    assert!(!stderr.contains("s3cret-token"), "{stderr}");
    let doc = json_out(&out);
    assert_eq!(doc["dry_run"], true);
    assert_eq!(doc["method"], "POST");
    assert_eq!(doc["target"], "http://127.0.0.1:1");
    assert_eq!(doc["url"], "$base/login");
    assert_eq!(doc["headers"][0]["value"], "Bearer $token");
    assert_eq!(doc["body"]["email"], "$email");
    assert_eq!(doc["undefined"], serde_json::json!([]));
}

#[test]
fn send_dry_run_shows_a_text_body_without_quotes() {
    let dir = init_project("dry_text_body");
    fs::write(
        dir.join("contracts/xml.json"),
        r#"{"name":"xml","method":"POST","url":"http://127.0.0.1:1/x",
            "headers":[{"name":"Content-Type","value":"application/xml"}],
            "request":"<a>$id</a>","responses":[]}"#,
    )
    .unwrap();
    let out = apic(&dir)
        .args(["send", "-f", "xml", "--var", "id=7", "--dry-run"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.lines().any(|l| l == "<a>$id</a>"), "{stdout}");
    let out = apic(&dir)
        .args(["send", "-f", "xml", "--var", "id=7", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_out(&out)["body"], "<a>$id</a>");
}

#[test]
fn send_dry_run_text_shows_target_method_and_headers() {
    let dir = dry_run_project("dry_text");
    apic(&dir)
        .args(["send", "-f", "login", "--env", "dev", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Target: http://127.0.0.1:1"))
        .stdout(predicate::str::contains("POST $base/login"))
        .stdout(predicate::str::contains("Authorization: Bearer $token"))
        .stdout(predicate::str::contains("s3cret-token").not());
}

#[test]
fn send_dry_run_warns_about_undefined_variables() {
    let dir = init_project("dry_undefined");
    fs::write(
        dir.join("contracts/ping.json"),
        r#"{"name":"ping","method":"GET","url":"http://127.0.0.1:1/p?x=$nope","headers":[],"responses":[]}"#,
    )
    .unwrap();
    apic(&dir)
        .args(["send", "-f", "ping", "--dry-run"])
        .assert()
        .success()
        .stderr(predicate::str::contains("Warning: $nope is not defined"));
}

#[test]
fn send_dry_run_with_include_is_a_usage_error() {
    let dir = dry_run_project("dry_include");
    apic(&dir)
        .args(["send", "-f", "login", "--env", "dev", "--dry-run", "-i"])
        .assert()
        .code(1);
}

#[test]
fn send_dry_run_refuses_an_unfilled_path_param() {
    let dir = init_project("dry_refuse");
    fs::write(
        dir.join("contracts/user.json"),
        r#"{"name":"user","method":"GET","url":"http://127.0.0.1:1/u/{id}","headers":[],"responses":[]}"#,
    )
    .unwrap();
    let out = apic(&dir)
        .args(["send", "-f", "user", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json_out(&out)["error"]["kind"], "error");
}

#[test]
fn send_undefined_braced_variable_in_the_url_warns_and_sends() {
    let dir = init_project("undefined_braced");
    let (base, rx) = serve_once(SEND_OK);
    fs::write(
        dir.join("contracts/user.json"),
        format!(
            r#"{{"name":"user","method":"GET","url":"{base}/u/${{id}}","headers":[],"responses":[]}}"#
        ),
    )
    .unwrap();
    let out = apic(&dir)
        .args(["send", "-f", "user", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_out(&out)["undefined"], serde_json::json!(["id"]));
    apic(&dir)
        .args(["send", "-f", "user"])
        .assert()
        .success()
        .stderr(predicate::str::contains("$id is not defined"));
    let raw = String::from_utf8(rx.recv().unwrap()).unwrap();
    assert!(raw.starts_with("GET /u/${id} "), "{raw}");
}

const SKILL_MD: &str = include_str!("../skills/apic/SKILL.md");

#[test]
fn docs_print_the_embedded_files() {
    let dir = fresh_dir("docs_print");
    for (name, text) in [
        ("command", include_str!("../COMMAND.md")),
        ("sending", include_str!("../SENDING.md")),
        ("contract", include_str!("../CONTRACT.md")),
    ] {
        let out = apic(&dir).args(["docs", name]).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(String::from_utf8(out.stdout).unwrap(), text);

        let out = apic(&dir).args(["docs", name, "--json"]).output().unwrap();
        assert_eq!(out.status.code(), Some(0));
        let doc = json_out(&out);
        assert_eq!(doc["name"], name);
        assert_eq!(doc["content"], text);
    }
}

#[test]
fn docs_needs_a_known_name() {
    let dir = fresh_dir("docs_unknown");
    apic(&dir).args(["docs", "nope"]).assert().code(1);
    apic(&dir).arg("docs").assert().code(1);
}

#[test]
fn skill_prints_the_embedded_skill() {
    let dir = fresh_dir("skill_print");
    let out = apic(&dir).arg("skill").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8(out.stdout).unwrap(), SKILL_MD);

    let out = apic(&dir).args(["skill", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_out(&out)["content"], SKILL_MD);
}

#[test]
fn skill_install_writes_the_project_folders() {
    let dir = init_project("skill_install");
    let out = apic(&dir.join("contracts"))
        .args(["skill", "--install", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let doc = json_out(&out);
    let installed = doc["installed"].as_array().unwrap();
    assert!(!installed.is_empty());
    for entry in installed {
        assert_eq!(entry["status"], "created");
    }
    for rel in [
        ".agents/skills/apic/SKILL.md",
        ".claude/skills/apic/SKILL.md",
    ] {
        assert_eq!(fs::read_to_string(dir.join(rel)).unwrap(), SKILL_MD);
    }

    apic(&dir)
        .args(["skill", "--install"])
        .assert()
        .success()
        .stdout(predicate::str::contains("unchanged"));
}

#[test]
fn skill_install_global_writes_the_home_folders() {
    let dir = fresh_dir("skill_install_global");
    let home = dir.join("home");
    fs::create_dir_all(&home).unwrap();
    apic(&dir)
        .args(["skill", "--install", "--global"])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .assert()
        .success();
    for rel in [
        ".agents/skills/apic/SKILL.md",
        ".claude/skills/apic/SKILL.md",
        ".gemini/config/skills/apic/SKILL.md",
        ".hermes/skills/apic/SKILL.md",
    ] {
        assert_eq!(fs::read_to_string(home.join(rel)).unwrap(), SKILL_MD);
    }
}

#[test]
fn skill_global_needs_install() {
    let dir = fresh_dir("skill_global_alone");
    apic(&dir).args(["skill", "--global"]).assert().code(1);
}

/// A project holding `ws.json`, a WebSocket contract for `url`.
fn ws_project(tag: &str, url: &str) -> PathBuf {
    let dir = init_project(tag);
    let contract = format!(
        r#"{{ "name": "w", "description": "", "method": "GET", "url": "{url}",
        "query": [], "headers": [{{"name":"Authorization","value":"Bearer {{{{token}}}}"}}],
        "websocket": {{ "messages": [
            {{"name":"hello","type":"json","content":{{"k":"v"}}}},
            {{"name":"ping","type":"text","content":"hi"}}], "timeout_ms": 300 }},
        "responses": [] }}"#
    );
    fs::write(dir.join("contracts/ws.json"), contract).unwrap();
    dir
}

/// An echo server for one connection, returning its `ws://` URL.
fn echo_server() -> (String, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut ws = tungstenite::accept(stream).unwrap();
        while let Ok(m) = ws.read() {
            if m.is_text() {
                ws.send(m).unwrap();
            } else if m.is_close() {
                break;
            }
        }
    });
    (url, handle)
}

#[test]
fn send_websocket_refusal_before_connecting_exits_1() {
    let dir = ws_project("ws_unfilled", "ws://localhost:9/rooms/{room}");
    apic(&dir)
        .args(["send", "-f", "ws", "--var", "token=t"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("{room}"));

    let dir = ws_project("ws_bad_scheme", "http://localhost:9/s");
    apic(&dir)
        .args(["send", "-f", "ws", "--var", "token=t"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("ws://"));
}

#[test]
fn send_websocket_prints_and_emits_both_directions() {
    let (url, h) = echo_server();
    let dir = ws_project("ws_send", &url);
    apic(&dir)
        .args(["send", "-f", "ws", "--var", "token=t"])
        .assert()
        .success()
        .stdout(predicate::str::contains("101"))
        .stdout(predicate::str::contains("> hello: {\"k\":\"v\"}"))
        .stdout(predicate::str::contains("< hi"));
    h.join().ok();

    let (url, h) = echo_server();
    let dir = ws_project("ws_send_json", &url);
    let out = apic(&dir)
        .args(["send", "-f", "ws", "--var", "token=t", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let doc: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(doc["status"], 101);
    let dirs: Vec<&str> = doc["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["direction"].as_str().unwrap())
        .collect();
    assert!(
        dirs.contains(&"sent") && dirs.contains(&"received"),
        "{dirs:?}"
    );
    h.join().ok();
}

#[test]
fn send_websocket_dry_run_redacts_and_read_shows_section() {
    let dir = ws_project("ws_dry", "ws://127.0.0.1:9");
    apic(&dir)
        .args(["send", "-f", "ws", "--var", "token=sekret", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("messages"))
        .stdout(predicate::str::contains("> hello: "))
        .stdout(predicate::str::contains("Bearer $token"))
        .stdout(predicate::str::contains("sekret").not());
    apic(&dir)
        .args([
            "send",
            "-f",
            "ws",
            "--var",
            "token=sekret",
            "--dry-run",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"websocket\""))
        .stdout(predicate::str::contains("sekret").not());
    apic(&dir)
        .args(["read", "-f", "ws"])
        .assert()
        .success()
        .stdout(predicate::str::contains("WEBSOCKET"))
        .stdout(predicate::str::contains("timeout: 300 ms"));
}

#[test]
fn check_skips_websocket_contracts() {
    let dir = ws_project("ws_check", "ws://127.0.0.1:9");
    for extra in [&[][..], &["--unsafe"][..]] {
        apic(&dir)
            .arg("check")
            .args(extra)
            .assert()
            .success()
            .stdout(predicate::str::contains(
                "websocket contracts are not checked",
            ));
    }
}

/// A project holding `g.json`, a gRPC contract for `url` calling `rpc` with
/// `messages`, and a copy of the echo proto.
fn grpc_project(tag: &str, url: &str, rpc: &str, messages: &str, schema: &str) -> PathBuf {
    let dir = init_project(tag);
    fs::create_dir_all(dir.join("protos")).unwrap();
    fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/grpc/echo.proto"
        ),
        dir.join("protos/echo.proto"),
    )
    .unwrap();
    let contract = format!(
        r#"{{ "name": "g", "description": "", "method": "POST", "url": "{url}",
        "query": [], "headers": [{{"name":"x-token","value":"{{{{tok}}}}"}}],
        "grpc": {{ "proto": "protos/echo.proto", "service": "echo.v1.Echo",
            "rpc": "{rpc}", "messages": {messages} }},
        "responses": [{{"code": 0, "description": "ok", "schema": {schema}}}] }}"#
    );
    fs::write(dir.join("contracts/g.json"), contract).unwrap();
    dir
}

fn grpc_serve() -> String {
    apic_core::grpc::testing::serve(std::path::Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/grpc/echo.proto"
    )))
}

#[test]
fn send_grpc_prints_status_and_reply() {
    let url = grpc_serve();
    let dir = grpc_project("grpc_send", &url, "Say", r#"[{"text":"hi"}]"#, "null");
    apic(&dir)
        .args(["send", "-f", "g", "--var", "tok=t"])
        .assert()
        .success()
        .stdout(predicate::str::contains("0 OK"))
        .stdout(predicate::str::contains("\"text\": \"hi\""));
    let out = apic(&dir)
        .args(["send", "-f", "g", "--var", "tok=t", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let doc: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(doc["status"], 0);
    assert_eq!(doc["messages"][0]["text"], "hi");
    assert!(doc["metadata"].is_array());

    let dir = grpc_project("grpc_fail", &url, "Say", r#"[{"text":"fail"}]"#, "null");
    apic(&dir)
        .args(["send", "-f", "g", "--var", "tok=t"])
        .assert()
        .success()
        .stdout(predicate::str::contains("3 INVALID_ARGUMENT"));
}

#[test]
fn send_grpc_refusal_exits_1_and_unreachable_exits_4() {
    let dir = grpc_project(
        "grpc_unfilled",
        "grpc://127.0.0.1:9/{room}",
        "Say",
        r#"[{"text":"hi"}]"#,
        "null",
    );
    apic(&dir)
        .args(["send", "-f", "g", "--var", "tok=t"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("{room}"));

    let dir = grpc_project(
        "grpc_down",
        "grpc://127.0.0.1:1",
        "Say",
        r#"[{"text":"hi"}]"#,
        "null",
    );
    apic(&dir)
        .args(["send", "-f", "g", "--var", "tok=t", "--timeout", "2"])
        .assert()
        .code(4);
}

#[test]
fn send_grpc_dry_run_redacts_and_read_shows_section() {
    let dir = grpc_project(
        "grpc_dry",
        "grpc://127.0.0.1:9",
        "Say",
        r#"[{"text":"{{tok}}"}]"#,
        "null",
    );
    apic(&dir)
        .args(["send", "-f", "g", "--var", "tok=sekret", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("POST /echo.v1.Echo/Say"))
        .stdout(predicate::str::contains("x-token: $tok"))
        .stdout(predicate::str::contains("sekret").not());
    apic(&dir)
        .args([
            "send",
            "-f",
            "g",
            "--var",
            "tok=sekret",
            "--dry-run",
            "--json",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"grpc\""))
        .stdout(predicate::str::contains("sekret").not());
    apic(&dir)
        .args(["read", "-f", "g"])
        .assert()
        .success()
        .stdout(predicate::str::contains("GRPC"))
        .stdout(predicate::str::contains("echo.v1.Echo/Say"))
        .stdout(predicate::str::contains("timeout: 5000 ms"));
}

#[test]
fn check_grpc_unary_matches_mismatches_and_skips() {
    let url = grpc_serve();
    let dir = grpc_project(
        "grpc_check_ok",
        &url,
        "Say",
        r#"[{"text":"hi"}]"#,
        r#"{"text":"hi","n":0}"#,
    );
    apic(&dir)
        .args(["check", "--unsafe", "--var", "tok=t"])
        .assert()
        .success();
    apic(&dir)
        .args(["check", "--var", "tok=t", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("unsafe method"));

    let dir = grpc_project(
        "grpc_check_bad",
        &url,
        "Say",
        r#"[{"text":"hi"}]"#,
        r#"{"text":5}"#,
    );
    apic(&dir)
        .args(["check", "--unsafe", "--var", "tok=t"])
        .assert()
        .code(5);

    let dir = grpc_project(
        "grpc_check_stream",
        &url,
        "Repeat",
        r#"[{"text":"a","n":2}]"#,
        "null",
    );
    apic(&dir)
        .args(["check", "--unsafe", "--var", "tok=t"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "streaming gRPC calls are not checked",
        ));
}

#[test]
fn an_oversized_timeout_flag_is_a_usage_error() {
    let dir = json_send_project("oversized_timeout_flag", "http://127.0.0.1:1");
    for cmd in ["send", "check"] {
        let out = apic(&dir)
            .args([
                cmd,
                "-f",
                "ping",
                "--timeout",
                "18446744073709551615",
                "--json",
            ])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{cmd}");
        assert_eq!(json_out(&out)["error"]["kind"], "usage", "{cmd}");
    }
    apic(&dir)
        .args(["send", "-f", "ping", "--timeout", "4294967295"])
        .assert()
        .code(4);
}

#[test]
fn an_oversized_timeout_in_a_contract_exits_1() {
    let ws = ws_project("oversized_timeout_ws", "ws://127.0.0.1:1");
    let path = ws.join("contracts/ws.json");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""timeout_ms": 300"#));
    fs::write(
        &path,
        text.replace(
            r#""timeout_ms": 300"#,
            r#""timeout_ms": 18446744073709551615"#,
        ),
    )
    .unwrap();
    let grpc = grpc_project(
        "oversized_timeout_grpc",
        "grpc://127.0.0.1:1",
        "Say",
        "[{}]",
        "{}",
    );
    let path = grpc.join("contracts/g.json");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#""rpc": "Say","#));
    fs::write(
        &path,
        text.replace(
            r#""rpc": "Say","#,
            r#""rpc": "Say", "timeout_ms": 18446744073709551615,"#,
        ),
    )
    .unwrap();
    for (dir, name) in [(&ws, "w"), (&grpc, "g")] {
        for extra in [&[][..], &["--dry-run"][..]] {
            apic(dir)
                .args(["send", "-f", name])
                .args(extra)
                .assert()
                .code(1)
                .stderr(predicates::str::contains("timeout_ms"));
        }
    }
}
