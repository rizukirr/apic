---
title: gui-keep-edits
date: 2026-12-17
status: approved
---

# gui-keep-edits: Design

## Problem

`Repair` holds `index`, a position in `entries`. Any rescan that inserts or removes an entry before it (creating or deleting a request) shifts the list, so the repair editor names another file and `promote_repair` writes the repair buffer over that other file.

`selected` is also a position. `reload` rescans `entries` without updating it, so after a create, delete or git refresh the sidebar highlights the wrong row.

`CreateRequest` and `CreateTemplate` load the new file with `load` or `load_template`, which reset `editing` and drop unsaved edits without asking.

Switching branch, pulling and merging all end with `GitEvent::BranchSwitched`, which calls `ContractsState::reconcile`. It reloads the open contract from disk unconditionally, so edits made while the git job ran are dropped. It also ignores the repair editor.

## Goals

1. `Repair` carries `path: PathBuf` and no index. Criterion: a unit test opens the repair editor on an invalid file, creates a request that sorts before it, promotes the repair, and the invalid file holds the buffer while the new request is unchanged.
2. After `reload`, `selected` is the position of the open contract or repair file in the new `entries`, and `selected_template` the position of the open template in the new `templates`. Criterion: a unit test loads a contract, creates a request that sorts before it, and `entries[selected]` is the still open contract's path.
3. Creating a request file or a template with unsaved edits opens the unsaved-changes popup and creates nothing. Save or Discard then creates it, Keep editing returns to the filled create dialog. Creating a folder is not guarded. Criterion: unit tests for request and template.
4. While the unsaved-changes popup is up, the create dialogs are not drawn. Criterion: a `dialogs.rs` test runs `dialogs` for two frames on a plain `egui::Context` with `new_request` and `pending_discard` both set, and `area_rect` finds `unsaved_modal` but not `new_request_modal`, and the same for `new_template` and `new_template_modal`.
5. `reconcile` keeps a model with unsaved edits and follows the repair file by path. Criterion: a unit test edits a contract, rewrites it on disk, calls `reconcile`, and the edited model is kept with `editing` true.

## Non-goals

- `Guarded::Load(usize)` and `Guarded::LoadTemplate(usize)` stay positions.
- `reconcile` without unsaved edits behaves as it does now.

## Constraints

- No new dependency.
- `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

`Repair.index` becomes `Repair.path`. `enter_repair`, `promote_repair`, `refresh_after_git_write` and `App::handle_contracts` / `open_conflict_in_changes` read the path.

`reload` ends by recomputing `selected` from the repair path or else `self.path`, and `selected_template` (only when one is set) from `self.path` among templates.

`Guarded` gains `CreateRequest` and `CreateTemplate`. The `CreateRequest` action keeps `new_request` in place and calls `guarded(Guarded::CreateRequest)` unless the input is a folder. `run_guarded` takes the buffer and creates. `CreateTemplate` likewise. `new_request_dialog` and `new_template_dialog` return early while `pending_discard` is set. `App::continue_guarded` lists the two variants with the contracts-owned ones.

`reconcile` returns `refresh_after_git_write(paths)` when the model has unsaved edits or the repair editor is open.

## Alternatives considered

- Guard at `OpenNewRequest`. Asks before the user typed anything and asks for folders too, so it was not taken.
- Make `reconcile` always call `refresh_after_git_write`. That keeps a stale template after a checkout that changed or removed it.

## Testing

Unit tests in `features/contracts/ui/state.rs` for goals 1, 2, 3 and 5. Existing app tests cover reconcile without edits.

## Open questions

N/A: every question was settled by the decision log.
