---
title: symlink-confinement
date: 2026-12-17
status: approved
---

# symlink-confinement: Design

## Problem

A cloned project or a downloaded collection can carry symlinks, and four places follow them out of the folder they came in.

The `proto` path of a gRPC contract is confined to the project, but the `import` lines in that file are not. An import through a symlink, through `..` or with an absolute path reads any file the user can read.

`apic skill --install` creates folders and overwrites `SKILL.md` through whatever `.agents`, `.claude` or `SKILL.md` links to.

`apic init`, `apic send`, `apic check` and the GUI's Send write `.apic/.gitignore` through a symlink, so the target outside the project gets a line appended. Git does not read a symlinked `.gitignore` at all, so the local env files are not ignored either. The same function accepts the line `env/*.local.toml` when a later `!` line undoes it, or when it is indented, and git then tracks the secrets the line is there to protect.

The Bruno import skips symlinked folders but reads symlinked files, so a file outside the collection ends up in a contract or an environment.

## Goals

1. A gRPC import that resolves outside the project, through a symlink, `..` or an absolute path, fails the call with a message that names the import and says it is outside. An import that resolves inside the project still works, including `..` and a symlink to another file in the project, and so do the built-in `google/protobuf` imports. "Still works" means as at the base commit, where the proto parser refuses every import with a `..` component or an absolute path, wherever it leads. One of those that stays inside the project keeps failing as it did. Criterion: a `grpc.rs` test for each case.
2. `apic skill --install` refuses to write when the target resolves outside the project, or through a symlink whose target does not exist. It exits 1 and leaves the outside file as it was. A link to another folder in the project still works. `--global` follows links as before. Criterion: tests in `skill.rs` for each case.
3. apic never writes `.apic/.gitignore` through a symlink. A symlinked `.gitignore` is an error that says git does not read it. When `.apic` itself resolves outside the project, a `.gitignore` there that already protects the env files is accepted and a missing line is an error that names it. Criterion: tests in `env.rs` for each case, with the outside file unchanged.
4. `.apic/.gitignore` counts as protecting the env files only when git would read it so: the line `env/*.local.toml` starts at the first column and no `!` line follows it. Otherwise the line is added at the end, once. Criterion: an `env.rs` test over a later negation, an earlier negation, an indented line and a second run that changes nothing.
5. The Bruno import reads no file that resolves outside the collection folder. A request, `folder.bru` or environment file like that is left out with a warning that names it, and a root file like that fails the import. A link to another file in the collection is read as before. The same holds for the YAML format. Criterion: tests in `bruno/mod.rs`.

## Non-goals

- Symlinks in other places, such as `.apic/env`, `.apic/template` and the files a multipart body uploads.
- The `proto` path itself, which already refuses every symlink below the project root.
- A `.gitignore` inside `.apic/env`, which git would rank above `.apic/.gitignore`.
- Races, where a link changes between the check and the write.

## Constraints

- No new dependency.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: no simpler framing, the requirement is already minimal.

`apic_core::file` gets one function, `resolve_inside(base, target)`. It resolves the symlinks of the part of `target` that exists, keeps the part that does not, and returns the real path when it lies inside the real `base`. A link whose target is missing is an error, since a write would create the file there. All four places call it and then use the path it returns.

The gRPC side compiles with a small `protox` file resolver that asks `resolve_inside` before it opens an import, chained with the resolver for the built-in `google/protobuf` files.

The ignore rule becomes last match wins: read the lines from the end and take the first one that is either the apic line or a negation. A negation apic cannot judge counts as undoing the line, and the cost of a wrong guess is one repeated line.

## Alternatives considered

- Use `confine_to_dir`, which refuses every symlink below the base. No new function, and it would break links that stay in the project, such as `.claude/skills` pointing at `.agents/skills`.
- Skip every symlinked `.bru` file, as folders are skipped. Two lines, and a collection that links one shared request would lose it, while `folder.bru` and the environments would stay open.
- Replace a symlinked `.gitignore` with a real file. It deletes something the user put there, and an error says what to do.

## Testing

Unit tests next to the code, unix only where they create symlinks. One end-to-end pass of the built binary over each case.

## Open questions

N/A: every question was settled in the decision log.
