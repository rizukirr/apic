# gui-git-hardening: Implementation Plan

**Spec:** docs/specs/2026-12-17-gui-git-hardening-design.md
**Goal:** The GUI's git actions touch only the path and branch the user picked, never resolve a conflict with old text, and say why a git button cannot be used while a job runs.
**Architecture:** `cli.rs` runs path commands with `--literal-pathspecs` and puts `--end-of-options` before the log's revision. `ResolveState` remembers its source text, and a status with the selected file conflicted rereads the diff. `GitState::busy` feeds one guard in `handle` and every disabled control.

## Global constraints
- No new dependency.
- `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose.

### Task 1: literal paths and a safe log revision → verify: `cargo test -p apic-gui features::git::data::cli` exits 0 with at least 2 tests whose names start with `literal_` or `log_reads_` passing

**Blocked by:** none

**Files:**
- Modify: `apic-gui/src/features/git/data/cli.rs`

- [ ] Step 1: Add the tests below to the `tests` module of `cli.rs` and see them fail.

```rust
    /// A repository where `a[1].json` and `d[1]/f` sit beside the files
    /// their names match as patterns, all committed and then modified.
    fn bracket_repo() -> PathBuf {
        let dir = tempdir();
        init_repo(&dir);
        for folder in ["d[1]", "d1"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let files = ["a[1].json", "a1.json", "d[1]/f", "d1/f"];
        for file in files {
            fs::write(dir.join(file), "one\n").unwrap();
        }
        assert!(run(&dir, &["add", "-A"]).is_ok());
        assert!(commit(&dir, "files", false).is_ok());
        for file in files {
            fs::write(dir.join(file), "two\n").unwrap();
        }
        dir
    }

    /// The paths with a staged change.
    fn staged(dir: &Path) -> Vec<String> {
        status(dir, &[])
            .unwrap()
            .inside
            .iter()
            .filter(|f| f.has_staged_change())
            .map(|f| f.path.clone())
            .collect()
    }

    #[test]
    fn literal_paths_stage_unstage_and_discard_only_themselves() {
        if git_missing() {
            return;
        }
        let dir = bracket_repo();
        stage(&dir, "a[1].json").unwrap();
        assert_eq!(staged(&dir), ["a[1].json"]);
        unstage(&dir, "a[1].json").unwrap();
        assert!(staged(&dir).is_empty());

        stage_paths(&dir, &["d[1]/f".to_string()]).unwrap();
        assert_eq!(staged(&dir), ["d[1]/f"]);
        stage(&dir, "d1/f").unwrap();
        unstage_paths(&dir, &["d[1]/f".to_string()]).unwrap();
        assert_eq!(staged(&dir), ["d1/f"]);
        unstage(&dir, "d1").unwrap();

        discard(&dir, "d[1]").unwrap();
        discard(&dir, "a[1].json").unwrap();
        let read = |file: &str| fs::read_to_string(dir.join(file)).unwrap();
        assert_eq!(read("d[1]/f"), "one\n");
        assert_eq!(read("a[1].json"), "one\n");
        assert_eq!(read("d1/f"), "two\n");
        assert_eq!(read("a1.json"), "two\n");
    }

    #[test]
    fn literal_paths_diff_only_themselves() {
        if git_missing() {
            return;
        }
        let dir = bracket_repo();
        let diff = diff_text(&dir, "a[1].json", false).unwrap();
        assert!(diff.contains("a[1].json"), "{diff}");
        assert!(!diff.contains("a1.json"), "{diff}");
        let diff = commit_diff_text(&dir, "HEAD", "a[1].json").unwrap();
        assert!(diff.contains("a[1].json"), "{diff}");
        assert!(!diff.contains("a1.json"), "{diff}");
    }

    /// Git itself refuses to create such a branch, but plumbing can.
    #[test]
    fn log_reads_a_dash_branch_as_a_revision() {
        if git_missing() {
            return;
        }
        let dir = tempdir();
        init_repo(&dir);
        assert!(run(&dir, &["update-ref", "refs/heads/--output=pwned", "HEAD"]).is_ok());
        let commits = log(
            &dir,
            "--output=pwned",
            &LogFilter::default(),
            "",
            0,
            10,
        )
        .unwrap();
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, "initial");
        assert!(!dir.join("pwned").exists());
    }
```

- [ ] Step 2: Add below `run`:

```rust
/// Runs git with every pathspec in `args` taken literally, so a path holding
/// `[`, `*`, `?` or a leading `:` names that one file or folder, never a
/// pattern that matches others.
fn run_literal(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    run(root, &[&["--literal-pathspecs"], args].concat())
}
```

- [ ] Step 3: Call `run_literal` in place of `run` in `diff_text`, `stage`, `unstage`, `stage_paths`, `unstage_paths`, `discard` and `commit_diff_text`.
- [ ] Step 4: In `log`, push `"--end-of-options".to_string()` right before `rev.to_string()`, and add to its doc comment: `` `--end-of-options` keeps a branch whose name starts with a dash from being read as an option. ``
- [ ] Step 5: Run `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [ ] Step 6: Commit

### Task 2: the resolver follows the conflict in the file → verify: `cargo test -p apic-gui conflict_reread` exits 0 with at least 1 test passing, and `cargo test -p apic-gui` exits 0

**Blocked by:** none

**Files:**
- Modify: `apic-gui/src/features/git/ui/state.rs`
- Modify: `apic-gui/src/features/git/ui/view/resolver.rs`
- Modify: `apic-gui/src/features/git/ui/view/mod.rs`

- [ ] Step 1: In `ResolveState`, add the field below after `path`, set it in `parse` with `text: text.to_string()`, and change the struct's doc sentence "Rebuilt from scratch whenever the selected path changes, so it never carries choices belonging to a different file" to "Rebuilt from scratch whenever the path or its text changes, so it never carries choices belonging to a different file or an earlier conflict".

```rust
    /// The working file text `file` was parsed from, markers included.
    pub(crate) text: String,
```

- [ ] Step 2: In `conflict_resolver`, replace the `matches_path` check, and say in its doc comment that it parses when the path or the text differs from what was last parsed:

```rust
    let current = state
        .resolve
        .as_ref()
        .is_some_and(|r| r.path == path && Some(r.text.as_str()) == new_blob);
    if !current {
        state.resolve = new_blob.and_then(|text| ResolveState::parse(path, text));
    }
```

- [ ] Step 3: In `set_status`, after `self.ticks.retain(...)` and before `self.status = status;`, add the block below. Extend the doc comment: it also drops a resolution whose file is no longer conflicted, and marks the diff owed when the selected file is conflicted, since its markers may be new.

```rust
        let conflicted = |path: &str| status.find(path).is_some_and(|f| f.conflicted);
        if self.resolve.as_ref().is_some_and(|r| !conflicted(&r.path)) {
            self.resolve = None;
        }
        if let Some((path, staged)) = &mut self.selected
            && conflicted(path)
        {
            // Only the working file carries the markers.
            *staged = false;
            self.needs_diff = true;
        }
```

- [ ] Step 4: In the `GitAction::Select` arm of `handle`, never use the cache for a conflicted file:

```rust
                let conflicted = self.status.find(&path).is_some_and(|f| f.conflicted);
                let cached = !conflicted
                    && matches!(&self.diff, Some((key, _)) if *key == (path.clone(), staged));
```

- [ ] Step 5: Add tests to `state.rs`. `conflict_fixture` leaves `contracts/sample.json` conflicted.

```rust
    /// The text of the diff's working side, for a conflict the markers.
    fn shown_text(git: &GitState) -> String {
        let (_, data) = git.diff.as_ref().expect("a diff is loaded");
        data.new_blob.clone().expect("the working side is loaded")
    }

    /// Opens `contracts/sample.json` of a `conflict_fixture` in the resolver's
    /// state, with its diff loaded and parsed.
    fn open_conflict(git: &mut GitState, paths: &RepoPaths, ctx: &egui::Context) {
        git.handle(GitAction::Refresh, Some(paths), ctx);
        settle_git(git, paths, ctx);
        let path = "contracts/sample.json".to_string();
        let select = GitAction::Select {
            path: path.clone(),
            staged: false,
        };
        git.handle(select, Some(paths), ctx);
        settle_git(git, paths, ctx);
        git.resolve = ResolveState::parse(&path, &shown_text(git));
        assert!(git.resolve.is_some(), "the fixture's markers parse");
    }

    #[test]
    fn conflict_reread_after_a_refresh_shows_the_new_markers() {
        if !git_available() {
            return;
        }
        let root = conflict_fixture();
        let (mut git, paths) = git_at(&root);
        let ctx = egui::Context::default();
        open_conflict(&mut git, &paths, &ctx);

        let text = "<<<<<<< HEAD\nnew ours\n=======\nnew theirs\n>>>>>>> other\n";
        std::fs::write(root.join("contracts").join("sample.json"), text).unwrap();
        git.handle(GitAction::Refresh, Some(&paths), &ctx);
        settle_git(&mut git, &paths, &ctx);
        assert_eq!(shown_text(&git), text);
    }

    #[test]
    fn conflict_reread_on_select_ignores_the_cached_diff() {
        if !git_available() {
            return;
        }
        let root = conflict_fixture();
        let (mut git, paths) = git_at(&root);
        let ctx = egui::Context::default();
        open_conflict(&mut git, &paths, &ctx);

        let text = "<<<<<<< HEAD\nnew ours\n=======\nnew theirs\n>>>>>>> other\n";
        std::fs::write(root.join("contracts").join("sample.json"), text).unwrap();
        let select = GitAction::Select {
            path: "contracts/sample.json".into(),
            staged: false,
        };
        git.handle(select, Some(&paths), &ctx);
        settle_git(&mut git, &paths, &ctx);
        assert_eq!(shown_text(&git), text);
    }

    #[test]
    fn conflict_reread_drops_a_resolution_once_the_file_is_not_conflicted() {
        let mut git = GitState {
            resolve: ResolveState::parse("a.json", "<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n"),
            ..GitState::default()
        };
        git.set_status(status_of(&[("a.json", true)]));
        assert!(git.resolve.is_some());
        git.set_status(status_of(&[("a.json", false)]));
        assert!(git.resolve.is_none());
    }

    #[test]
    fn conflict_reread_moves_a_staged_selection_to_the_working_file() {
        let mut git = GitState {
            selected: Some(("a.json".into(), true)),
            ..GitState::default()
        };
        git.set_status(status_of(&[("a.json", true)]));
        assert_eq!(git.selected, Some(("a.json".to_string(), false)));
        assert!(git.needs_diff);
    }
```

- [ ] Step 6: Add a test to `view/mod.rs` beside the other resolver tests, using the existing `conflict_state` and `CONFLICT_TEXT`:

```rust
    #[test]
    fn conflict_reread_replaces_the_parsed_file_only_when_its_text_changed() {
        let path = "contracts/sample.json";
        let mut state = conflict_state(path, CONFLICT_TEXT);
        let preference = BOTH_THEMES[0];
        run_in_theme(preference, |ui| {
            central_body(ui, &mut state);
        });
        state.resolve.as_mut().expect("markers must parse").choices[0] = Some(Choice::Ours);

        state.diff = conflict_state(path, CONFLICT_TEXT).diff;
        run_in_theme(preference, |ui| {
            central_body(ui, &mut state);
        });
        let resolve = state.resolve.as_ref().expect("markers must parse");
        assert_eq!(resolve.choices, vec![Some(Choice::Ours), None]);

        let text = "<<<<<<< HEAD\nnew ours\n=======\nnew theirs\n>>>>>>> other\n";
        state.diff = conflict_state(path, text).diff;
        run_in_theme(preference, |ui| {
            central_body(ui, &mut state);
        });
        let resolve = state.resolve.as_ref().expect("markers must parse");
        assert_eq!(resolve.choices, vec![None]);
        assert_eq!(resolve.text, text);
    }
```

- [ ] Step 7: Run `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [ ] Step 8: Commit

### Task 3: git buttons wait for the running job → verify: `cargo test -p apic-gui while_busy` exits 0 with at least 1 test passing, and `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` exit 0

**Blocked by:** Task 2

**Files:**
- Modify: `apic-gui/src/features/git/ui/state.rs`
- Modify: `apic-gui/src/features/git/ui/view/mod.rs`
- Modify: `apic-gui/src/features/git/ui/view/branches.rs`
- Modify: `apic-gui/src/features/git/ui/view/files.rs`
- Modify: `apic-gui/src/features/git/ui/view/log.rs`
- Modify: `apic-gui/src/features/git/ui/view/resolver.rs`
- Modify: `GUI.md`

- [ ] Step 1: In `state.rs`, add after the `GitAction` enum:

```rust
impl GitAction {
    /// Whether this action changes the repository, as opposed to reading it
    /// or opening a popup. Such an action is refused while a job runs.
    fn changes_repository(&self) -> bool {
        matches!(
            self,
            GitAction::Unstage { .. }
                | GitAction::ConfirmDiscard
                | GitAction::Commit
                | GitAction::ConfirmAmend
                | GitAction::SwitchBranch { .. }
                | GitAction::CreateBranch { .. }
                | GitAction::ConfirmBranchDelete
                | GitAction::ConfirmBranchOp
                | GitAction::ResolveConflict { .. }
                | GitAction::ConfirmRevert
        )
    }
}
```

  Add to `impl GitState`:

```rust
    /// Why an action that changes the repository is refused right now, as
    /// the hint its disabled button shows, or `None` when no job is running.
    pub(crate) fn busy(&self) -> Option<&'static str> {
        self.pending.is_some().then_some("Waiting for git")
    }
```

  At the top of `handle`, before its `match`:

```rust
        // Refused before any state changes, so a popup stays open and
        // nothing typed or ticked is lost. Never queued: by the time the job
        // ends, another repository or branch may be current.
        if self.busy().is_some() && action.changes_repository() {
            return;
        }
```

  Remove the `if self.pending.is_some() { return; }` check and the two comment lines above the `ConfirmRevert` arm, which the guard covers. In `start_status`, set `self.needs_refresh = true;` before the early `return` taken while a job is pending, and say so in its doc comment: while a job is pending it marks the refresh owed, and `poll` starts it later.
- [ ] Step 2: In `view/mod.rs`, add the two helpers and use them in `amend_pushed_dialog` here, in `create_branch_dialog`, `delete_branch_dialog`, `branch_op_dialog` and `discard_dialog` in `branches.rs`, and in `revert_dialog` in `log.rs` (imported with `use super::{busy_note, confirm_buttons};`). Each dialog reads `let busy = state.busy();` first, calls `busy_note(ui, busy)` last in its body, and passes `&confirm_buttons(<label>, <kind>, busy)` with the label and kind it uses today. Remove the revert popup's own note and buttons, and drop imports that become unused.

```rust
/// The footer of a popup that changes the repository: Cancel, then `label`,
/// which is disabled while a git job runs.
fn confirm_buttons<'a>(
    label: &'a str,
    kind: ButtonKind,
    busy: Option<&str>,
) -> [DialogButton<'a>; 2] {
    [
        DialogButton::new("Cancel", ButtonKind::Secondary),
        DialogButton {
            enabled: busy.is_none(),
            ..DialogButton::new(label, kind)
        },
    ]
}

/// The last line of such a popup's body while a git job runs, saying why its
/// confirming button is disabled.
fn busy_note(ui: &mut egui::Ui, busy: Option<&str>) {
    if let Some(hint) = busy {
        ui.add_space(SPACE_SMALL);
        Text::new(hint).muted().show(ui);
    }
}
```

  In `create_branch_dialog`, Enter must not close the popup while busy: the condition becomes `(enter && busy.is_none()) || outcome.clicked == Some(1)`.
- [ ] Step 3: In `commit_body`, disable Commit while busy and explain it on hover:

```rust
                    let busy = state.busy();
                    let enabled = busy.is_none()
                        && !state.commit_message.trim().is_empty()
                        && (state.any_ticked() || state.amend);
                    let response = ui
                        .add_enabled_ui(enabled, |ui| {
                            if text_button(ui, "Commit", Tone::Primary) {
                                action = Some(GitAction::Commit);
                            }
                        })
                        .response;
                    if let Some(hint) = busy {
                        response.on_disabled_hover_text(hint);
                    }
```

- [ ] Step 4: In `branch_menu`, read `let busy = state.busy();` before the dropdown and draw each branch name as:

```rust
                let mut row = ui
                    .add_enabled_ui(busy.is_none(), |ui| {
                        menu_choice(ui, selected, name, name_width)
                    })
                    .inner;
                if let Some(hint) = busy {
                    row = row.on_disabled_hover_text(hint);
                }
```

- [ ] Step 5: In `files.rs`, give `file_row`, `folder_row`, `FileTree::show` and `menu_items_ui` a `busy: Option<&'static str>` parameter, documented as why Unstage is disabled while a git job runs. In `FileTree::show` place it before `action`, in `menu_items_ui` before `out`, in the other two last. `menu_items_ui` draws each item as below. Discard stays enabled because it only opens its popup. `changes_body` passes `state.busy()` for all three call sites, and `commit_files` in `log.rs` passes `None`.

```rust
        let blocked = busy.filter(|_| matches!(action, GitAction::Unstage { .. }));
        if menu_item_enabled(ui, blocked.is_none(), label, blocked) {
            *out = Some(action);
        }
```

- [ ] Step 6: In `resolver.rs`, read `let busy = state.busy();` before `state.resolve.as_mut()`, pass it to `resolve_view` as a last parameter `busy: Option<&str>`, enable Resolve only when `all_chosen && busy.is_none()`, and add the hover hint to that `add_enabled_ui` response the way Step 3 does.
- [ ] Step 7: Add tests to `state.rs`:

```rust
    #[test]
    fn while_busy_changing_actions_do_nothing_and_lose_nothing() {
        let ctx = egui::Context::default();
        let paths = RepoPaths {
            repo_root: tempdir(),
            root: tempdir(),
            project_root: None,
        };
        let (_tx, rx) = std::sync::mpsc::channel();
        let commit = Commit {
            hash: "a".repeat(40),
            parents: vec![],
            author: "Ann".into(),
            date: String::new(),
            refs: vec![],
            subject: "first".into(),
        };
        let op = BranchOp {
            kind: BranchOpKind::Merge,
            target: "main".into(),
            source: "feature".into(),
        };
        let mut git = GitState {
            pending: Some(rx),
            commit_message: "message".into(),
            amend: true,
            confirm_amend: true,
            pending_discard: Some("a.json".into()),
            pending_branch_delete: Some("feature".into()),
            pending_branch_op: Some(op.clone()),
            log: LogState {
                pending_revert: Some(commit.clone()),
                ..LogState::default()
            },
            ..GitState::default()
        };
        git.set_status(status_of(&[("a.json", false)]));
        for action in [
            GitAction::Unstage {
                path: "a.json".into(),
            },
            GitAction::ConfirmDiscard,
            GitAction::Commit,
            GitAction::ConfirmAmend,
            GitAction::SwitchBranch {
                name: "feature".into(),
            },
            GitAction::CreateBranch { name: "new".into() },
            GitAction::ConfirmBranchDelete,
            GitAction::ConfirmBranchOp,
            GitAction::ResolveConflict {
                path: "a.json".into(),
                text: "text".into(),
            },
            GitAction::ConfirmRevert,
        ] {
            git.handle(action, Some(&paths), &ctx);
        }
        assert!(git.job_repo.is_none(), "no job was started");
        assert!(git.ticks.is_empty());
        assert!(git.confirm_amend);
        assert_eq!(git.commit_message, "message");
        assert_eq!(git.pending_discard.as_deref(), Some("a.json"));
        assert_eq!(git.pending_branch_delete.as_deref(), Some("feature"));
        assert_eq!(git.pending_branch_op, Some(op));
        assert_eq!(git.log.pending_revert, Some(commit));
        assert!(!paths.repo_root.join("a.json").exists());
    }

    #[test]
    fn while_busy_a_refresh_is_owed_and_runs_after_the_job() {
        if !git_available() {
            return;
        }
        let root = project_fixture();
        dirty(&root.join("contracts").join("sample.json"));
        let (mut git, paths) = git_at(&root);
        let ctx = egui::Context::default();
        git.handle(GitAction::RefreshBranches, Some(&paths), &ctx);
        assert!(git.busy().is_some(), "the branch listing holds the slot");
        git.handle(GitAction::Refresh, Some(&paths), &ctx);
        settle_git(&mut git, &paths, &ctx);
        assert!(git.status.find("contracts/sample.json").is_some());
    }
```

- [ ] Step 8: Add tests to `view/mod.rs`, which already has `labelled_nodes`, `node` and `conflict_state`. Build the `GitState` values with the fields shown in the neighbouring tests. `busy_state` gives a sender that must stay alive, or the job counts as disconnected.

```rust
    /// One headless 800x600 frame of `draw` fed `events`.
    fn frame(
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        draw: &mut dyn FnMut(&mut egui::Ui),
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        labelled_nodes(ctx.run_ui(input, |ui| draw(ui)))
    }

    /// Settles `draw`, clicks the widget labelled `label` with `button`, then
    /// runs two idle frames and returns the last one's nodes.
    fn click_label(
        ctx: &egui::Context,
        label: &str,
        button: egui::PointerButton,
        draw: &mut dyn FnMut(&mut egui::Ui),
    ) -> Vec<(String, egui::Rect)> {
        frame(ctx, vec![], draw);
        let nodes = frame(ctx, vec![], draw);
        let pos = node(&nodes, label).center();
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(ctx, vec![egui::Event::PointerMoved(pos)], draw);
        frame(ctx, vec![press(true)], draw);
        frame(ctx, vec![press(false)], draw);
        frame(ctx, vec![], draw);
        frame(ctx, vec![], draw)
    }

    /// A context that reports its widgets and shows hover text at once.
    fn test_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        ctx.all_styles_mut(|s| {
            s.interaction.tooltip_delay = 0.0;
            s.interaction.show_tooltips_only_when_still = false;
        });
        ctx
    }
```

  Then these tests, each looping over `busy` in `[false, true]`, setting `state.pending` to the receiver of a channel whose sender is held for the whole iteration when `busy`, and asserting `action.is_some() == !busy` after the click:
  - `while_busy_commit_is_disabled_and_says_why`: `commit_message: "m"`, `amend: true`, draw `commit_body`, click `Commit`. Also assert that a node `Waiting for git` is present in the last frame exactly when busy, since the pointer still rests on the button.
  - `while_busy_unstage_is_disabled`: status with one `file("a.json", false)`, draw `changes_body` with `Some(Path::new("/repo"))`, right-click `a.json` with `PointerButton::Secondary`, then click `Unstage`.
  - `while_busy_branch_names_are_disabled`: branches `main` (current) and `feature`, `branches_loaded: true`, draw `branch_menu`, click the title node (label starts with `egui_phosphor::regular::GIT_BRANCH`), then `feature`.
  - `while_busy_resolve_is_disabled`: `conflict_state("notes.txt", CONFLICT_TEXT)`, draw `central_body` one frame so `resolve` is parsed, fill `choices` with `Some(Choice::Ours)`, click `Resolve`.
  - `while_busy_popups_wait_with_a_note`: for each of the discard, delete, create (`new_branch: Some("feature".into())`), pull, merge and amend (`confirm_amend: true`) popups, opened in its own `GitState`, draw `dialogs`, click its confirming button by label (`Discard`, `Delete`, `Create`, `Pull`, `Merge`, `Amend`). A popup title can start with the same word, so take the last node whose label equals the button label exactly, through a small local helper, and click its centre. Assert the note `Waiting for git` is present exactly when busy, and while busy that the popup is still open. `log_view_revert_popup_waits_while_a_job_runs` already covers the revert note.
  - `while_busy_enter_keeps_the_create_branch_popup`: `new_branch: Some("feature".into())`, busy, draw `dialogs`, click the text field (its node value is `feature`), send an Enter key press, assert no action and `new_branch` still `Some("feature")`.
- [ ] Step 9: In `GUI.md`, add to the end of the line 42 paragraph of the Git section: `One git command runs at a time. While one runs, Commit, Unstage, Resolve, the branch names and the confirming buttons of the git popups are disabled and say "Waiting for git".`
- [ ] Step 10: Run `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`
- [ ] Step 11: Commit
