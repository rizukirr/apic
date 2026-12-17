# symlink-confinement: Implementation Plan

**Spec:** docs/specs/2026-12-17-symlink-confinement-design.md
**Goal:** apic no longer reads or writes outside the project, or outside an imported Bruno collection, through a symlink or an import path.
**Architecture:** `apic_core::file` gets `resolve_inside`, which resolves symlinks and confirms the real path lies inside a base folder. The Bruno reader, a `protox` file resolver for gRPC imports, `apic skill --install` and `ensure_gitignore` call it and use the path it returns. The `.gitignore` check also follows git's last match wins rule.

## Global constraints
- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Comments describe what the code does now. No em dash, no en dash and no semicolon in comment prose or docs. One paragraph is one line in docs.
- Commit by path, never `git add -A`. No Co-Authored-By or other attribution line in a commit message.
- Tests that create symlinks are `#[cfg(unix)]`.

### Task 1: resolve_inside and the Bruno import → verify: `cargo test -p apic-core outside` exits 0 with at least 2 tests passing, `git grep -n 'resolve_inside' apic-core/src/bruno/mod.rs` finds at least 1 match, and `cargo test --workspace` exits 0

**Blocked by:** none

**Files:**
- Modify: `apic-core/src/file.rs`
- Modify: `apic-core/src/bruno/mod.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: In `apic-core/src/file.rs`, add above the private `escape_error`:

```rust
/// Resolves the symlinks in `target` and confirms that it leads to a place
/// inside `base`. Returns the real path, for the caller to read or write.
///
/// Unlike [`confine_to_dir`], a symlink to another place inside `base` is
/// followed. The part of `target` that does not exist yet is kept as it is.
///
/// # Errors
///
/// Returns `Err` with a human-readable message if `target` leads outside
/// `base`, or through a symlink whose target does not exist, since a write
/// would create a file there.
pub fn resolve_inside(base: &Path, target: &Path) -> Result<PathBuf, String> {
    let resolve = |path: &Path| {
        path.canonicalize()
            .map_err(|err| format!("Failed to resolve {}: {err}", path.display()))
    };
    let there = target
        .ancestors()
        .find(|path| path.symlink_metadata().is_ok())
        .unwrap_or(target);
    let rest = target.strip_prefix(there).unwrap_or(Path::new(""));
    let mut real = resolve(there)?;
    if !real.starts_with(resolve(base)?)
        || !rest.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(format!(
            "{} leads outside {}",
            target.display(),
            base.display()
        ));
    }
    real.extend(rest);
    Ok(real)
}
```

- [x] Step 2: In the tests of the same file, after `confine_rejects_symlinked_final_component`, add:

```rust
    #[test]
    #[cfg(unix)]
    fn resolve_inside_follows_links_inside_and_refuses_links_outside() {
        use std::os::unix::fs::symlink;
        let base = temp_dir("resolve_inside").canonicalize().unwrap();
        let outside = temp_dir("resolve_inside_out").canonicalize().unwrap();
        fs::create_dir_all(base.join("real")).unwrap();
        fs::write(base.join("real/a.txt"), "a").unwrap();
        fs::write(outside.join("b.txt"), "b").unwrap();
        for (link, to) in [
            ("in", "real".into()),
            ("out", outside.clone()),
            ("out.txt", outside.join("b.txt")),
            ("dangling", outside.join("new.txt")),
        ] {
            let _ = fs::remove_file(base.join(link));
            symlink::<PathBuf, _>(to, base.join(link)).unwrap();
        }
        let resolve = |target: &str| resolve_inside(&base, &base.join(target));

        assert_eq!(resolve("real/a.txt"), Ok(base.join("real/a.txt")));
        assert_eq!(resolve("in/a.txt"), Ok(base.join("real/a.txt")));
        assert_eq!(resolve("real/../in/a.txt"), Ok(base.join("real/a.txt")));
        assert_eq!(resolve("in/new/b.txt"), Ok(base.join("real/new/b.txt")));

        for target in ["out/b.txt", "out/new/b.txt", "out.txt", "..", "new/../../x"] {
            let err = resolve(target).unwrap_err();
            assert!(err.contains("leads outside"), "{target}: {err}");
        }
        assert!(resolve("dangling").is_err());
        assert!(!outside.join("new.txt").exists());
    }
```

- [x] Step 3: In the tests of `apic-core/src/bruno/mod.rs`, after `a_symlinked_folder_is_not_followed`, add this test and run `cargo test -p apic-core outside` to see it fail:

```rust
    #[cfg(unix)]
    #[test]
    fn a_file_linked_from_outside_the_collection_is_not_read() {
        use std::os::unix::fs::symlink;
        let d = temp("outside");
        let root = d.join("collection");
        fs::create_dir_all(root.join("users")).unwrap();
        fs::create_dir_all(root.join("environments")).unwrap();
        fs::write(root.join("bruno.json"), "{}").unwrap();
        fs::write(root.join("ok.bru"), "get {\n  url: http://h/ok\n}\n").unwrap();
        fs::write(
            root.join("users/get.bru"),
            "get {\n  url: http://h/users\n}\n",
        )
        .unwrap();
        fs::write(
            d.join("private.bru"),
            "get {\n  url: http://h/private\n}\n\nheaders {\n  X-Key: private\n}\n\nvars {\n  key: private\n}\n",
        )
        .unwrap();
        symlink("ok.bru", root.join("alias.bru")).unwrap();
        symlink("../private.bru", root.join("steal.bru")).unwrap();
        symlink("../../private.bru", root.join("users/folder.bru")).unwrap();
        symlink("../../private.bru", root.join("environments/dev.bru")).unwrap();

        let c = convert(&root).unwrap();
        let v = by_path(&c);
        let paths: Vec<&str> = v.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["alias.json", "ok.json", "users/get.json"]);
        assert!(v.iter().all(|(_, c)| !c.to_string().contains("private")));
        assert!(c.envs.is_empty());
        for name in ["steal.bru", "users/folder.bru", "environments/dev"] {
            assert!(
                c.warnings
                    .iter()
                    .any(|w| w.contains(name) && w.contains("leads outside")),
                "{name}: {:?}",
                c.warnings
            );
        }

        for name in ["bruno.json", "opencollection.yml"] {
            let _ = fs::remove_file(root.join(name));
            fs::write(d.join(name), "{}").unwrap();
            symlink(d.join(name), root.join(name)).unwrap();
            let err = convert(&root).err().unwrap();
            assert!(err.contains(name) && err.contains("leads outside"), "{err}");
        }
    }
```

- [x] Step 4: In the same file, import `crate::file::resolve_inside` and replace `read` with:

```rust
/// Reads the file at `path` of the collection at `root`, refusing one that
/// leads outside it.
fn read(root: &Path, path: &Path) -> Result<String, String> {
    fs::read_to_string(resolve_inside(root, path)?)
        .map_err(|err| format!("failed to read {}: {err}", path.display()))
}
```

Pass `dir` as the first argument at the three calls in `convert`, and `self.root` at the calls in `dir`, `request` and `envs`.

- [x] Step 5: In `COMMAND.md`, at the end of the paragraph of the `apic convert --bruno` section that ends with `a symlinked folder is skipped with a warning instead of being followed.`, add the sentence `A symlinked file is read only when it leads to a file inside the collection, and is otherwise skipped with a warning.` In `CHANGELOG.md`, in the `apic convert --bruno <dir>` entry under `## [Unreleased]`, add before its last sentence: `Symlinks that lead out of the collection are not followed.`

- [x] Step 6: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [x] Step 7: Commit the four files by path with the message `fix(bruno): do not read files outside the collection`.

### Task 2: gRPC imports stay in the project → verify: `cargo test -p apic-core import` exits 0 with at least 1 test passing, `git grep -n 'resolve_inside' apic-core/src/grpc.rs` finds at least 1 match, and `cargo test --workspace` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-core/src/grpc.rs`
- Modify: `CONTRACT.md`
- Modify: `SENDING.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: In the tests of `apic-core/src/grpc.rs`, after `prepare_refuses_bad_contracts`, add this test and run `cargo test -p apic-core import` to see it fail:

```rust
    #[cfg(unix)]
    #[test]
    fn imports_must_stay_inside_the_project() {
        use std::fs;
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("apic_grpc_import_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let project = dir.join("project");
        fs::create_dir_all(project.join("protos")).unwrap();
        fs::create_dir_all(project.join("shared")).unwrap();
        let message = "syntax = \"proto3\";\npackage t;\nmessage C { string text = 1; }\n";
        for path in ["project/protos/c.proto", "project/shared/c.proto", "c.proto"] {
            fs::write(dir.join(path), message).unwrap();
        }
        symlink("../shared/c.proto", project.join("protos/inside.proto")).unwrap();
        symlink(dir.join("c.proto"), project.join("protos/outside.proto")).unwrap();
        symlink(&dir, project.join("protos/vendor")).unwrap();

        let prepare_with = |import: &str| {
            let main = format!(
                "syntax = \"proto3\";\npackage t;\nimport \"{import}\";\n\
                 import \"google/protobuf/empty.proto\";\n\
                 service S {{ rpc Go(C) returns (google.protobuf.Empty); }}\n"
            );
            fs::write(project.join("protos/main.proto"), main).unwrap();
            let mut contract = contract("grpc://h:1", "t.S", "Go", json!([{"text": "a"}]), 100);
            contract.grpc.as_mut().unwrap().proto = "protos/main.proto".into();
            prepare(&contract, &vars(), &project).err()
        };
        for import in ["c.proto", "inside.proto"] {
            assert_eq!(prepare_with(import), None, "{import}");
        }
        let absolute = dir.join("c.proto").display().to_string();
        for import in [
            "../../c.proto",
            "outside.proto",
            "vendor/c.proto",
            absolute.as_str(),
        ] {
            let err = prepare_with(import).unwrap();
            assert!(
                err.contains(import) && err.contains("leads outside"),
                "{import}: {err}"
            );
        }
        let err = prepare_with("nope.proto").unwrap();
        assert!(err.contains("nope.proto") && err.contains("not found"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
```

- [x] Step 2: In the same file, import `resolve_inside` next to `confine_to_dir`, `PathBuf` next to `Path`, and `protox::file::{ChainFileResolver, File, FileResolver, GoogleFileResolver}`. Add above `prepare`:

```rust
/// Opens a `.proto` and its imports from `dir`, refusing one that leads
/// outside `root`.
struct ProjectProtos {
    root: PathBuf,
    dir: PathBuf,
}

impl FileResolver for ProjectProtos {
    fn open_file(&self, name: &str) -> Result<File, protox::Error> {
        let path =
            resolve_inside(&self.root, &self.dir.join(name)).map_err(protox::Error::new)?;
        File::open(name, &path).map_err(|err| {
            // The parser refuses an import with `..` or an absolute path and
            // does not say which, so name the one that leads outside.
            let source = std::fs::read_to_string(&path).unwrap_or_default();
            source
                .lines()
                .filter(|line| line.trim_start().starts_with("import"))
                .filter_map(|line| line.split(['"', '\'']).nth(1))
                .find_map(|import| resolve_inside(&self.root, &self.dir.join(import)).err())
                .map_or(err, protox::Error::new)
        })
    }
}
```

- [x] Step 3: In `prepare`, replace the `let set = protox::compile(...)...;` statement with:

```rust
    let mut resolver = ChainFileResolver::new();
    resolver.add(ProjectProtos {
        root: project_root.into(),
        dir: dir.into(),
    });
    resolver.add(GoogleFileResolver::new());
    let mut compiler = protox::Compiler::with_file_resolver(resolver);
    compiler
        .include_imports(true)
        .open_file(file)
        .map_err(|e| format!("Cannot compile {}: {e}", grpc.proto))?;
    let set = compiler.file_descriptor_set();
```

and add to its doc comment that an import that leads outside `project_root` is refused.

- [x] Step 4: In `CONTRACT.md`, in the paragraph that starts with ``The `proto` path must stay inside the project``, add after its first sentence: `An import must stay inside the project too, so one that leads outside it through a symlink, \`..\` or an absolute path stops the send.` (plain backticks in the file). In `SENDING.md`, in the paragraph that starts with ``A contract with a `grpc` body does not make an HTTP request``, change `whose imports resolve against its folder` to `whose imports resolve against its folder and must stay inside the project too`. In `CHANGELOG.md`, in the `gRPC contracts.` entry under `## [Unreleased]`, add after the sentence that starts with `` `apic send` loads the proto ``: `The proto and its imports must stay inside the project.`

- [x] Step 5: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [x] Step 6: Commit the four files by path with the message `fix(grpc): refuse imports outside the project`.

### Task 3: skill install stays in the project → verify: `cargo test --bin apic install` exits 0 with at least 2 tests passing, `git grep -n 'resolve_inside' src/skill.rs` finds at least 1 match, and `cargo test --workspace` exits 0

**Blocked by:** Task 1, Task 2

**Files:**
- Modify: `src/skill.rs`
- Modify: `COMMAND.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: In `src/skill.rs`, import `apic_core::file::resolve_inside`, and replace `install` up to and including the `fs::write` block with:

```rust
/// Writes SKILL.md into each of `dirs` under `base`, in order. A missing file
/// is created, a different one overwritten, an equal one left alone. With
/// `confine`, a path that leads outside `base` through a symlink is refused.
/// Stops at the first failure, keeping the files already written.
fn install(base: &Path, dirs: &[&str], confine: bool) -> Result<Vec<Installed>, CliError> {
    let mut done = Vec::new();
    for dir in dirs {
        let path = base.join(dir).join("SKILL.md");
        let file = if confine {
            resolve_inside(base, &path)?
        } else {
            path.clone()
        };
        let folder = file.parent().unwrap_or(base);
        fs::create_dir_all(folder)
            .map_err(|err| format!("Failed to create {}: {err}", folder.display()))?;
        let status = match fs::read_to_string(&file) {
            Ok(text) if text == SKILL => Status::Unchanged,
            Ok(_) => Status::Updated,
            Err(err) if err.kind() == IoKind::NotFound => Status::Created,
            Err(_) => Status::Updated,
        };
        if status != Status::Unchanged {
            fs::write(&file, SKILL)
                .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
        }
```

The `done.push(...)` that follows stays as it is. In `skill_cmd`, call `install(&base, dirs, !global)?`. The home directory belongs to the user, so `--global` follows its links.

- [x] Step 2: In the test `install_reports_created_unchanged_then_updated`, create `base` with `fs::create_dir_all(&base).unwrap();` after the `remove_dir_all`, and pass `true` as the third argument of `install`. After that test, add:

```rust
    #[cfg(unix)]
    #[test]
    fn install_follows_links_inside_the_project_only() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("apic_skill_links_{}", std::process::id()));
        let fresh = || {
            let _ = fs::remove_dir_all(&dir);
            let (base, out) = (dir.join("project"), dir.join("out"));
            fs::create_dir_all(base.join(".agents/skills")).unwrap();
            fs::create_dir_all(base.join(".claude")).unwrap();
            fs::create_dir_all(&out).unwrap();
            fs::write(out.join("SKILL.md"), "mine").unwrap();
            (base, out)
        };
        let refused = |base: &Path| {
            let err = install(base, PROJECT_DIRS, true).unwrap_err();
            assert!(format!("{err:?}").contains("SKILL.md"), "{err:?}");
        };

        let (base, out) = fresh();
        symlink(&out, base.join(".agents/skills/apic")).unwrap();
        refused(&base);
        assert_eq!(fs::read_to_string(out.join("SKILL.md")).unwrap(), "mine");
        install(&base, PROJECT_DIRS, false).unwrap();
        assert_eq!(fs::read_to_string(out.join("SKILL.md")).unwrap(), SKILL);

        let (base, out) = fresh();
        fs::remove_dir_all(base.join(".agents")).unwrap();
        symlink(&out, base.join(".agents")).unwrap();
        refused(&base);
        assert!(!out.join("skills").exists());

        let (base, out) = fresh();
        fs::create_dir(base.join(".agents/skills/apic")).unwrap();
        symlink(
            out.join("new.md"),
            base.join(".agents/skills/apic/SKILL.md"),
        )
        .unwrap();
        refused(&base);
        assert!(!out.join("new.md").exists());

        let (base, _) = fresh();
        symlink("../.agents/skills", base.join(".claude/skills")).unwrap();
        let done = install(&base, PROJECT_DIRS, true).unwrap();
        let statuses: Vec<_> = done.iter().map(|entry| entry.status).collect();
        assert_eq!(statuses, [Status::Created, Status::Unchanged]);
        let _ = fs::remove_dir_all(&dir);
    }
```

If `CliError` does not implement `Debug`, format it the way other tests in the crate read its message.

- [x] Step 3: In the `apic skill` section of `COMMAND.md`, at the end of the paragraph that ends with `are lost on the next install.`, add the sentence `A project install stops when a symlink leads out of the project, and \`--global\` follows the links in your home directory.` (plain backticks in the file). Under `## [Unreleased]`, `### Fixed` in `CHANGELOG.md`, add:

```
- `apic skill --install` no longer writes outside the project through a symlink. Links inside the project still work, and `--global` follows links in the home directory.
```

- [x] Step 4: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [x] Step 5: Commit the three files by path with the message `fix(skill): do not install outside the project`.

### Task 4: the .apic/.gitignore write → verify: `cargo test -p apic-core gitignore` exits 0 with at least 3 tests passing, `git grep -n 'resolve_inside' apic-core/src/env.rs` finds at least 1 match, and `cargo test --workspace` exits 0

**Blocked by:** Task 1, Task 2, Task 3

**Files:**
- Modify: `apic-core/src/env.rs`
- Modify: `SENDING.md`
- Modify: `CHANGELOG.md`

- [x] Step 1: In the tests of `apic-core/src/env.rs`, after `gitignore_is_created_appended_and_left_alone`, add these tests and run `cargo test -p apic-core gitignore` to see them fail:

```rust
    #[test]
    fn gitignore_line_is_added_again_when_git_would_not_apply_it() {
        let apic = temp_apic("ignore_order");
        let path = apic.join(".gitignore");
        for undone in [
            "env/*.local.toml\n!env/dev.local.toml\n",
            "env/*.local.toml\r\n!*.toml\r\n",
            "  env/*.local.toml\n",
        ] {
            fs::write(&path, undone).unwrap();
            for _ in 0..2 {
                ensure_gitignore(&apic).unwrap();
                assert_eq!(
                    fs::read_to_string(&path).unwrap(),
                    format!("{undone}env/*.local.toml\n")
                );
            }
        }
        for kept in [
            "!env/dev.toml\nenv/*.local.toml\ncache/\n",
            "env/*.local.toml  \r\n",
        ] {
            fs::write(&path, kept).unwrap();
            ensure_gitignore(&apic).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), kept);
        }
    }

    #[cfg(unix)]
    #[test]
    fn gitignore_is_never_written_through_a_symlink() {
        use std::os::unix::fs::symlink;
        let dir = temp_apic("ignore_link");
        let (project, out) = (dir.join("project"), dir.join("out"));
        fs::create_dir_all(project.join(".apic")).unwrap();
        fs::create_dir_all(&out).unwrap();
        let (apic, target) = (project.join(".apic"), out.join(".gitignore"));

        // A linked `.gitignore`, first with no target, then with one.
        symlink(&target, apic.join(".gitignore")).unwrap();
        let err = ensure_gitignore(&apic).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
        assert!(!target.exists());
        fs::write(&target, "env/*.local.toml\n").unwrap();
        assert!(ensure_gitignore(&apic).is_err());

        // A linked `.apic`.
        fs::remove_dir_all(&apic).unwrap();
        symlink(&out, &apic).unwrap();
        ensure_gitignore(&apic).unwrap();
        fs::write(&target, "cache/\n").unwrap();
        let err = ensure_gitignore(&apic).unwrap_err();
        assert!(
            err.contains("leads outside") && err.contains(LOCAL_IGNORE_LINE),
            "{err}"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "cache/\n");

        // A `.apic` linked to a folder inside the project.
        fs::remove_file(&apic).unwrap();
        fs::create_dir(project.join("real")).unwrap();
        symlink("real", &apic).unwrap();
        ensure_gitignore(&apic).unwrap();
        assert_eq!(
            fs::read_to_string(project.join("real/.gitignore")).unwrap(),
            "env/*.local.toml\n"
        );
    }
```

- [x] Step 2: In the same file, import `crate::file::resolve_inside` and replace `ensure_gitignore` with:

```rust
/// Whether git reads `ignore` as keeping local env files out. The last line
/// that matches a file wins, so any later negation counts as undoing the line.
fn ignores_local_env(ignore: &str) -> bool {
    ignore
        .lines()
        .rev()
        .map(|line| line.trim_end_matches(' '))
        .find(|line| *line == LOCAL_IGNORE_LINE || line.starts_with('!'))
        == Some(LOCAL_IGNORE_LINE)
}

/// Makes sure `.apic/.gitignore` keeps local env files out of git, creating
/// the file or appending [`LOCAL_IGNORE_LINE`] as needed. Leaves a file that
/// already does so untouched.
///
/// # Errors
///
/// Returns `Err` if the file cannot be read or written, if it is a symlink,
/// which git does not read, or if it needs the line and `apic_dir` leads
/// outside the project.
pub fn ensure_gitignore(apic_dir: &Path) -> Result<(), String> {
    let path = apic_dir.join(".gitignore");
    if path.is_symlink() {
        return Err(format!(
            "{} is a symlink, which git does not read. Replace it with a regular file",
            path.display()
        ));
    }
    let existing = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(format!("Failed to read {}: {}", path.display(), err)),
    };
    if ignores_local_env(&existing) {
        return Ok(());
    }
    let project = apic_dir.parent().unwrap_or(apic_dir);
    let file = resolve_inside(project, &path)
        .map_err(|err| format!("{err}. Add the line {LOCAL_IGNORE_LINE} to it yourself"))?;
    let mut content = existing;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(LOCAL_IGNORE_LINE);
    content.push('\n');
    fs::write(&file, content).map_err(|err| format!("Failed to write {}: {}", path.display(), err))
}
```

- [x] Step 3: In `SENDING.md`, in the paragraph that starts with ``apic keeps the line `env/*.local.toml` in `.apic/.gitignore` ``, add after its second sentence: `It also adds the line again when a later line that starts with \`!\` could undo it. Git does not read a symlinked \`.gitignore\`, so apic stops with an error when it finds one.` (plain backticks in the file). Under `### Fixed` in `CHANGELOG.md`, add:

```
- apic no longer writes `.apic/.gitignore` through a symlink. A symlinked `.gitignore`, which git does not read, is an error.
- apic adds the line `env/*.local.toml` to `.apic/.gitignore` again when a later `!` line could undo it or when the line is indented. Git tracked the local env files in both cases.
```

- [x] Step 4: Run `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check`.
- [x] Step 5: Commit the three files by path with the message `fix(env): never write .gitignore through a symlink`.
