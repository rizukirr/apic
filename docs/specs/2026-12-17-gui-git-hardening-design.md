---
title: gui-git-hardening
date: 2026-12-17
status: approved
---

# gui-git-hardening: Design

## Problem

`cli.rs` hands repo paths to git as pathspecs. Git reads `[`, `*`, `?` and a leading `:` in a pathspec as a pattern, so staging `a[1].json` also stages `a1.json`, and discarding the folder `d[1]` can revert `d1`. Discard has no undo.

`cli::log` passes the picked branch name where git still accepts options. A branch named `--output=x` makes the log write the file `x` and list another branch.

The conflict resolver keeps its parsed file until another path is opened. When the same file conflicts again, it shows the first conflict and Resolve writes that old text over the new one. The cached diff has the same fault: a status that finds the selected file conflicted does not reread it, and clicking the file again uses the cache.

While a background git job runs, every other git click is dropped without a word. Commit and Unstage do nothing, and the discard, delete, pull, merge and create popups close as if they had worked.

## Goals

1. Stage, unstage, discard and the working-tree and commit diffs treat a path as that exact file or folder. Criterion: a `cli.rs` test in a real repository, with `a[1].json` beside `a1.json` and `d[1]/f` beside `d1/f`, all modified, where staging, unstaging, discarding and diffing the bracketed path leaves the other one untouched and out of the diff.
2. `cli::log` never reads the revision as an option. Criterion: a `cli.rs` test creates `refs/heads/--output=pwned` with `update-ref`, the log of that name lists its commits, and no file `pwned` appears.
3. The resolver shows the conflict that is in the working file. Criterion: `state.rs` tests where (a) the same path conflicts again with other text, without leaving the conflicted state between the two statuses, and a refresh rereads the diff, (b) selecting a conflicted file rereads its diff even when one is cached, and (c) a status where the path is no longer conflicted clears `resolve`. A view test shows that a new text for the same path replaces the parsed file and its choices, and that the same text keeps the choices.
4. While a git job runs, no action that changes the repository starts, and nothing the user typed or confirmed is lost. Criterion: a `state.rs` test sends every mutating action with `pending` set, and the popups, the typed branch name, the ticks and the repository are unchanged.
5. While a git job runs, Commit, Unstage, the branch names, Resolve and the confirming button of the discard, delete, create, pull, merge, amend and revert popups are disabled, and say "Waiting for git": the popups in their body, the others on hover. Criterion: view tests find the note in each popup while busy and not when idle, and a click on Commit, Resolve, Unstage and a branch name while busy returns no action, while the same click when idle returns one.
6. A refresh asked for while a job runs happens after it. Criterion: a `state.rs` test.

## Non-goals

- Queueing a commit, discard or any other change to run later. It could run against another branch.
- The log's typed Paths filter stays a git pathspec, so `*.json` keeps working there.
- End-of-options for commands other than log.
- Detecting that a conflicted file changed on disk when no status has been read since.

## Constraints

- No new dependency.
- `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: the smaller framing. Opening a menu or popup stays possible while busy, only the control that changes the repository is blocked, as the revert popup already does.

`cli.rs` gets `run_literal`, which runs git with `--literal-pathspecs` ahead of the command. Stage, unstage, discard and both diff functions use it. `log` puts `--end-of-options` right before the revision.

`ResolveState` keeps the text it was parsed from. The resolver parses again when the path or the text differs. `set_status` drops a `resolve` whose path is no longer conflicted, and when the selected path is conflicted it selects the working-file side and marks the diff owed. `Select` uses the cache only for a file that is not conflicted.

`GitState::busy()` returns the hint text while a job is pending. `handle` returns at once for a mutating action while busy, before any state changes. The views disable the controls in goal 5 from the same function. `start_status` marks a refresh owed while busy, the way `start_diff` does.

## Alternatives considered

- `GIT_LITERAL_PATHSPECS` for every command. Shorter, but it breaks globs in the log's typed path.
- An error line in place of disabled controls. One place to write, but the next finished job clears the line, and the popup still closes.

## Testing

Unit tests against real temp repositories in `cli.rs` and `state.rs`, and headless egui tests in `view/mod.rs` with the existing click helpers.

## Open questions

N/A: every question was settled in the decision log.
