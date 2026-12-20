//! Scaffolding shared by the git wiring tests: a temp repository with a real
//! apic project inside it, and a bounded wait for a background git job.
//!
//! Nothing here asserts application behaviour. It builds the fixture and the
//! wait helper and proves they work, so a failure in a test that uses them is
//! a failure of the thing under test rather than of its scaffolding.

use std::path::{Path, PathBuf};
use std::process::Command;

use eframe::egui;

use crate::app::App;
use crate::app::state::ShellState;
use crate::features::contracts::ui::state::ContractsState;
use crate::features::git::data::cli;
use crate::features::git::data::jobs::RepoPaths;
use crate::features::git::ui::state::{GitEvent, GitState};
use crate::features::project::ui::state::ProjectState;

/// Fresh directory per test, made unique with the process id and a counter,
/// mirroring `apic-core/src/config.rs:309-317`, so parallel test runs never
/// collide.
pub(crate) fn tempdir() -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let id = N.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("apic-gui-app-{}-{}", std::process::id(), id));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// True when `git` is usable on this machine. Every test that needs a real
/// repository returns early when this is false, matching
/// `features::git::data::cli::tests`.
pub(crate) fn git_available() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

fn run_git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .expect("git spawns");
    assert!(status.success(), "git {args:?} failed");
}

/// Builds a temp directory holding a git repository and an apic project, and
/// returns the project root.
///
/// `working_dir` in `.apic/config.toml` names a subdirectory (`contracts`)
/// rather than `.`, the layout that made the original `.apic` scoping bug
/// invisible: with `working_dir` set to `.` the working dir and the repo
/// root are the same path, so a bug that confuses the two never shows up.
pub(crate) fn project_fixture() -> PathBuf {
    let root = tempdir();
    run_git(&root, &["init", "-b", "apic-test"]);
    run_git(&root, &["config", "user.email", "test@example.com"]);
    run_git(&root, &["config", "user.name", "Test User"]);

    let contracts_dir = root.join("contracts");
    std::fs::create_dir_all(&contracts_dir).unwrap();
    std::fs::write(
        contracts_dir.join("sample.json"),
        apic_core::template::DEFAULT,
    )
    .unwrap();

    let apic_dir = root.join(".apic");
    std::fs::create_dir_all(&apic_dir).unwrap();
    std::fs::write(
        apic_dir.join("config.toml"),
        "name = \"apic\"\nversion = \"0.1.0\"\n\n[root]\nworking_dir = \"contracts\"\n",
    )
    .unwrap();

    run_git(&root, &["add", "--all"]);
    run_git(&root, &["commit", "-m", "initial"]);

    // A second branch, differing from `apic-test` in two ways the wiring
    // tests depend on: `sample.json` carries different content, and
    // `other.json` exists only here.
    run_git(&root, &["branch", "apic-second", "apic-test"]);
    run_git(&root, &["checkout", "apic-second"]);
    std::fs::write(
        contracts_dir.join("sample.json"),
        apic_core::template::DEFAULT.replace("\"name\": \"", "\"name\": \"second-"),
    )
    .unwrap();
    std::fs::write(
        contracts_dir.join("other.json"),
        apic_core::template::DEFAULT,
    )
    .unwrap();
    run_git(&root, &["add", "--all"]);
    run_git(&root, &["commit", "-m", "second branch contracts"]);
    run_git(&root, &["checkout", "apic-test"]);

    root
}

/// Builds on `project_fixture`, producing a real, unresolved merge conflict
/// in `contracts/sample.json` and returns the project root. Callers know the
/// conflicted path is `contracts/sample.json`.
///
/// Branches off `apic-test`, changes the same line of `sample.json`
/// differently on each side, then merges the branch back. `git merge` exits
/// non-zero here, that is the successful outcome of a conflicting merge, not
/// a failure, so the exit status is discarded rather than checked. What
/// matters is the file left on disk, with `<<<<<<<`, `=======` and
/// `>>>>>>>` markers, and unmerged in `git status`.
pub(crate) fn conflict_fixture() -> PathBuf {
    let root = project_fixture();
    let path = root.join("contracts").join("sample.json");

    run_git(&root, &["checkout", "-b", "conflict-branch"]);
    std::fs::write(
        &path,
        apic_core::template::DEFAULT.replace("\"name\": \"", "\"name\": \"branch-"),
    )
    .unwrap();
    run_git(&root, &["commit", "-am", "branch change"]);

    run_git(&root, &["checkout", "apic-test"]);
    std::fs::write(
        &path,
        apic_core::template::DEFAULT.replace("\"name\": \"", "\"name\": \"main-"),
    )
    .unwrap();
    run_git(&root, &["commit", "-am", "main change"]);

    let _ = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["merge", "conflict-branch"])
        .status()
        .expect("git spawns");

    root
}

/// Builds `App` with a struct literal rooted at `root`. Never calls
/// `App::new()`: that loads `Settings::load()`, which reads the developer's
/// real `~/.config/apic-gui/config.toml` and can open their last project.
/// Its settings path is a fresh temp file, so no settings write reaches the
/// real config either.
pub(crate) fn app_at(root: PathBuf) -> App {
    App {
        shell: ShellState::default(),
        project: ProjectState {
            project_root: Some(root),
            ..Default::default()
        },
        contracts: ContractsState::default(),
        git: GitState::default(),
        closing: false,
        settings_path: Some(tempdir().join("config.toml")),
        #[cfg(target_os = "linux")]
        system_theme: None,
    }
}

/// Polls `app.poll_git(ctx)` until `app.git.pending` clears, with a short
/// sleep between iterations and a bounded iteration count.
///
/// The bound is the point of this helper: without it, a wiring regression
/// that never completes its job turns a red test into a hung suite, and a
/// hung suite is worse than no suite at all.
pub(crate) fn settle(app: &mut App, ctx: &egui::Context) {
    const MAX_ITERS: u32 = 200;
    for _ in 0..MAX_ITERS {
        app.poll_git(ctx);
        if app.git.pending.is_none() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("git job did not complete within {MAX_ITERS} polls");
}

/// Appends a newline to `path`, a change that dirties the working tree
/// without breaking JSON validity (trailing whitespace is legal JSON).
pub(crate) fn dirty(path: &Path) {
    let mut content = std::fs::read_to_string(path).expect("fixture file reads");
    content.push('\n');
    std::fs::write(path, content).expect("fixture file writes");
}

/// Runs `git -C root <args>` and returns stdout as a string, for
/// assertions that read the repository directly rather than the app's
/// own cache.
pub(crate) fn git_output(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("git spawns");
    assert!(out.status.success(), "git {args:?} failed: {out:?}");
    String::from_utf8(out.stdout).expect("git output is utf8")
}

/// Reads the branch currently checked out in `root` directly from git,
/// never from `GitState`.
pub(crate) fn current_branch(root: &Path) -> String {
    git_output(root, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_string()
}

/// The git half of `app_at`: a fresh `GitState` and the `RepoPaths` for the
/// fixture at `root`. `repo_root` comes from `cli::discover`, the same source
/// `App::reload_project` uses, so a symlinked temp dir compares the same way.
pub(crate) fn git_at(root: &Path) -> (GitState, RepoPaths) {
    let repo_root = cli::discover(root)
        .expect("git runs")
        .expect("the fixture is a repository");
    let paths = RepoPaths {
        repo_root,
        root: root.join("contracts"),
        project_root: Some(root.to_path_buf()),
    };
    (GitState::default(), paths)
}

/// Polls `state` until no job is pending and nothing queued remains to
/// start, collecting every event, with the same bound as `settle`.
pub(crate) fn settle_git(
    state: &mut GitState,
    paths: &RepoPaths,
    ctx: &egui::Context,
) -> Vec<GitEvent> {
    const MAX_ITERS: u32 = 200;
    let mut events = Vec::new();
    for _ in 0..MAX_ITERS {
        events.extend(state.poll(Some(paths), ctx));
        if state.pending.is_none() {
            return events;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("git job did not complete within {MAX_ITERS} polls");
}

/// Serves one HTTP request on 127.0.0.1 with the raw response `reply`.
///
/// # Returns
///
/// The base URL, `http://127.0.0.1:<port>`, and a channel that receives the
/// raw request bytes once the response is written.
pub(crate) fn serve_once(reply: &'static str) -> (String, std::sync::mpsc::Receiver<Vec<u8>>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("listener binds");
    let addr = listener.local_addr().expect("listener has an address");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = stream.read(&mut chunk) {
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if buf.len() >= end + 4 + len {
                    break;
                }
            }
        }
        let _ = stream.write_all(reply.as_bytes());
        let _ = tx.send(buf);
    });
    (format!("http://{addr}"), rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_builds_a_repository_with_a_readable_contract() {
        if !git_available() {
            return;
        }
        let root = project_fixture();

        let status = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["status", "--porcelain=v2"])
            .output()
            .expect("git spawns");
        assert!(status.status.success(), "git status must run cleanly");
        assert!(
            status.stdout.is_empty(),
            "the initial commit should leave nothing pending"
        );

        let contract = root.join("contracts").join("sample.json");
        assert!(contract.is_file(), "the fixture contract must be on disk");
    }
}
