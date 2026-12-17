# gui-keep-edits: Implementation Plan

**Spec:** docs/specs/2026-12-17-gui-keep-edits-design.md
**Goal:** The GUI never writes a repair buffer over the wrong file, highlights the open file after a rescan, asks before a create drops edits, and keeps edits across a branch switch, pull or merge.
**Architecture:** `Repair` holds a path, and `ContractsState::reload` rederives `selected` and `selected_template` from paths. Two new `Guarded` variants hold a create behind the unsaved-changes popup. `reconcile` defers to `refresh_after_git_write` when edits are unsaved or a repair is open.

## Global constraints
- No new dependency.
- `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass.

### Task 1: track the repair file and the selection by path → verify: `cargo test -p apic-gui` exits 0 and `grep -rn "rep.index\|repair.index" apic-gui/src` finds no match

**Blocked by:** none

**Files:**
- Modify: `apic-gui/src/features/contracts/ui/state.rs`
- Modify: `apic-gui/src/features/contracts/ui/view/central.rs`
- Modify: `apic-gui/src/app/mod.rs`

- [x] Step 0: `load` and `load_template` set `self.repair = None` on success, so a create or a template open while repairing shows what was opened.
- [x] Step 1: In `Repair`, replace `index: usize` with `path: PathBuf` (doc: the file being repaired). In `enter_repair`, set `path: entry.path.clone()`.
- [x] Step 2: In `promote_repair`, read `(rep.path.clone(), rep.buffer.clone())` from `self.repair` with no entries lookup. In `refresh_after_git_write`, `let repairing = self.repair.as_ref().map(|rep| rep.path.clone());` and drop the `has_unsaved_edits` branch's `self.selected = ...` line, since `reload` now does it.
- [x] Step 3: At the end of `reload`, before `events`:

```rust
        let open = self.repair.as_ref().map(|rep| &rep.path).or(self.path.as_ref());
        self.selected = open.and_then(|p| self.entries.iter().position(|e| &e.path == p));
        if self.selected_template.is_some() {
            self.selected_template = self
                .path
                .as_ref()
                .and_then(|p| self.templates.iter().position(|(_, t)| t == p));
        }
```

- [x] Step 4: In `central.rs`, the promote check becomes `rep.error.is_empty() && entries.iter().any(|e| e.path == rep.path)`. In `app/mod.rs`, `repairing_before` and `repairing_after` map to `rep.path.clone()`, and `open_conflict_in_changes` takes `rep.path.clone()` straight from the repair.
- [x] Step 5: Update test `load_enters_repair_for_an_invalid_contract` to assert `repair.path == state.entries[i].path`. Add two tests in `state.rs`, using the existing `project()` and `entry()` helpers:
  - `promote_repair_writes_the_repaired_file_after_a_rescan`: write `zz.json` holding `{ not json` under the contracts root, `reload`, `Load` `entry(&state, "zz.json")` (the repair editor opens). Write `aa.json` holding `apic_core::template::DEFAULT` under the contracts root and call `state.reload(&paths)`, so `aa.json` sorts first and shifts every position. Set the repair `buffer` to `format!("{} ", apic_core::template::DEFAULT)` (valid JSON that differs from `sample.json`), `handle(PromoteRepair)`. Assert `zz.json` on disk equals that buffer and `sample.json` on disk still equals `apic_core::template::DEFAULT`.
  - `opening_a_template_or_new_request_leaves_the_repair_editor`: with `zz.json` in repair, write `.apic/template/base.json` holding `{}`, `reload`, `LoadTemplate` its index: assert `state.repair.is_none()` and `state.model.is_some()`.
  - `reload_keeps_the_open_contract_selected`: `Load` `sample.json`, set `state.new_request = Some("aa/".into())` (a folder, so nothing new opens) and `handle(CreateRequest)`, then assert `state.entries[state.selected.unwrap()].path` equals `state.path.unwrap()`. Then set `state.repair = None`, write `ab.json` holding `apic_core::template::DEFAULT` under the contracts root, call `state.reload(&paths)` and assert the same equality.
- [x] Step 6: Run `cargo test -p apic-gui`
- [x] Step 7: Commit

### Task 2: keep edits across a branch switch, pull or merge → verify: `cargo test -p apic-gui` exits 0

**Blocked by:** Task 1

**Files:**
- Modify: `apic-gui/src/features/contracts/ui/state.rs`

- [x] Step 1: At the start of `reconcile`:

```rust
        if self.has_unsaved_edits() || self.repair.is_some() {
            return self.refresh_after_git_write(paths);
        }
```

  and update its doc comment to say edits and the repair editor follow `refresh_after_git_write`.
- [x] Step 2: Add test `reconcile_keeps_unsaved_edits`: load `sample.json`, `ToggleEdit`, change `model.name`, overwrite the file on disk with the default template text plus a changed name, call `reconcile`, assert `editing` is true and `model.name` is the edited name.
- [x] Step 3: Run `cargo test -p apic-gui`
- [x] Step 4: Commit

### Task 3: ask before a create drops edits → verify: `cargo test -p apic-gui` exits 0, and clippy and fmt from the global constraints exit 0

**Blocked by:** Task 2

**Files:**
- Modify: `apic-gui/src/features/contracts/ui/state.rs`
- Modify: `apic-gui/src/features/contracts/ui/view/dialogs.rs`
- Modify: `apic-gui/src/app/mod.rs`

- [x] Step 1: Add `Guarded::CreateRequest` (create what the new-request dialog holds) and `Guarded::CreateTemplate` (create what the new-template dialog holds). The exhaustive matches on `Guarded` are `run_guarded` in `state.rs` and `continue_guarded` in `app/mod.rs`.
- [x] Step 2: Move the bodies of the `CreateRequest` and `CreateTemplate` arms of `handle` into `run_guarded` arms for the new variants. The `handle` arms become:

```rust
            ContractsAction::CreateRequest => {
                let folder = self.new_request.as_deref().is_some_and(|s| s.ends_with('/'));
                if folder {
                    self.run_guarded(Guarded::CreateRequest, &mut events);
                } else {
                    self.guarded(Guarded::CreateRequest, &mut events);
                }
            }
            ContractsAction::CreateTemplate => {
                self.guarded(Guarded::CreateTemplate, &mut events);
            }
```

  `run_guarded` needs `paths`, so give `run_guarded` and `guarded` a `paths: Option<&ContractsPaths>` parameter and pass it from every caller.
- [x] Step 3: In `continue_guarded`, add both variants to the arm that returns.
- [x] Step 4: In `dialogs.rs`, `new_request_dialog` and `new_template_dialog` return `None` while `state.pending_discard.is_some()`.
- [x] Step 5: Add tests in `state.rs`: `creating_a_request_with_unsaved_edits_asks_first` (edit, `new_request = Some("aa")`, `CreateRequest`: `pending_discard == Some(Guarded::CreateRequest)`, no `aa.json`, `new_request` still set, then `DiscardAndContinue`: `aa.json` exists and is open), `creating_a_template_with_unsaved_edits_asks_first` (same with `new_template` and `KeepEditing`: nothing created, `new_template` still set), and `creating_a_folder_with_unsaved_edits_does_not_ask`.
- [x] Step 6: Run `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --check`
- [x] Step 7: Commit

### Task 4: prove the create dialogs hide behind the unsaved popup → verify: `cargo test -p apic-gui create_dialogs_hide_behind_the_unsaved_popup` exits 0 and reports at least 1 passed test

**Blocked by:** Task 3

**Files:**
- Modify: `apic-gui/src/features/contracts/ui/view/dialogs.rs`

- [ ] Step 1: In the `tests` module of `dialogs.rs`, add `create_dialogs_hide_behind_the_unsaved_popup`. For each of two states, one with `new_request: Some("aa".into())` and one with `new_template: Some("aa".into())`, both with `pending_discard: Some(Guarded::CreateRequest)` (or `CreateTemplate`) and `..Default::default()`: make a fresh `egui::Context::default()`, run two frames with `ctx.run(egui::RawInput::default(), |ctx| { dialogs(ctx, &mut state); })`, then assert `ctx.memory(|m| m.area_rect(egui::Id::new("unsaved_modal"))).is_some()` and `ctx.memory(|m| m.area_rect(egui::Id::new("new_request_modal"))).is_none()` (or `"new_template_modal"`). If `area_rect` does not record a modal's area under the id given to `egui::Modal::new`, first check how `apic-gui/src/ui/components/dialog.rs` test `dialog_reports_the_clicked_button` finds its modal and use the same lookup.
- [ ] Step 2: Run `cargo test -p apic-gui create_dialogs_hide_behind_the_unsaved_popup`
- [ ] Step 3: Commit
