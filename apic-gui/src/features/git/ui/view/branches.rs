//! The git sidebar's branch controls: the branch dropdown row and the create,
//! delete and discard dialogs.

use eframe::egui;

use super::{busy_note, confirm_buttons};
use crate::features::git::domain::status::{Branches, DiscardTarget, discard_target};
use crate::features::git::ui::state::{BranchOpKind, GitAction, GitState};
use crate::ui::base::{
    ButtonKind, Text, Tone, bordered_input, divider, dropdown, icon_submenu, menu_choice,
    menu_item, menu_item_enabled, submenu,
};
use crate::ui::components::{detail_box, dialog};
use crate::ui::theme::*;

/// Whether the menu may offer deleting `name`: not the current branch, which
/// git refuses to delete.
fn can_delete(name: &str, current: Option<&str>) -> bool {
    Some(name) != current
}

/// The menu and popup title for a branch operation.
fn op_label(kind: BranchOpKind) -> &'static str {
    match kind {
        BranchOpKind::Pull => "Pull",
        BranchOpKind::Merge => "Merge",
    }
}

/// The app-bar branch dropdown: every local branch (click the name to switch,
/// ⋮ for pull, merge and delete), then "+ New branch". Also requests the branch
/// list once, since this is drawn whether or not any git panel is open.
pub(crate) fn branch_menu(ui: &mut egui::Ui, state: &mut GitState) -> Option<GitAction> {
    let mut action = None;
    if !state.branches_loaded && state.pending.is_none() {
        state.branches_loaded = true;
        action = Some(GitAction::RefreshBranches);
    }
    let current = state.branches.current.clone();
    let branches = state.branches.clone();
    let mut open_new = false;
    let busy = state.busy();
    let title = format!(
        "{} {}",
        egui_phosphor::regular::GIT_BRANCH,
        current.as_deref().unwrap_or("(detached)")
    );
    let tone = if current.is_some() {
        Tone::Default
    } else {
        Tone::Warning
    };
    dropdown(ui, Text::new(title).tone(tone), |ui| {
        // Every name gets the widest name's width, so the ⋮ buttons that
        // follow line up in one column.
        let font = egui::TextStyle::Button.resolve(ui.style());
        let name_width = branches
            .all
            .iter()
            .map(|name| {
                ui.fonts_mut(|f| {
                    f.layout_no_wrap(name.clone(), font.clone(), egui::Color32::PLACEHOLDER)
                        .size()
                        .x
                })
            })
            .fold(0.0, f32::max)
            + ui.spacing().button_padding.x * 2.0;
        for name in &branches.all {
            ui.horizontal(|ui| {
                let selected = Some(name.as_str()) == current.as_deref();
                let mut row = ui
                    .add_enabled_ui(busy.is_none(), |ui| {
                        menu_choice(ui, selected, name, name_width)
                    })
                    .inner;
                if let Some(hint) = busy {
                    row = row.on_disabled_hover_text(hint);
                }
                if row.clicked() {
                    if let Some(a) = branch_select_action(name, current.as_deref()) {
                        action = Some(a);
                    }
                    ui.close();
                }
                icon_submenu(ui, egui_phosphor::regular::DOTS_THREE_VERTICAL, |ui| {
                    for kind in [BranchOpKind::Pull, BranchOpKind::Merge] {
                        submenu(ui, true, op_label(kind), |ui| {
                            let sources = branch_op_sources(kind, name, &branches);
                            if sources.is_empty() {
                                menu_item_enabled(ui, false, "no branches", None);
                            }
                            for source in sources {
                                if menu_item(ui, &source) {
                                    action = Some(GitAction::RequestBranchOp {
                                        kind,
                                        target: name.clone(),
                                        source,
                                    });
                                }
                            }
                        });
                    }
                    let deletable = can_delete(name, current.as_deref());
                    if menu_item_enabled(ui, deletable, "Delete", None) {
                        action = Some(GitAction::RequestBranchDelete { name: name.clone() });
                    }
                });
            });
        }
        divider(ui);
        if menu_item(ui, format!("{} New branch", egui_phosphor::regular::PLUS)) {
            open_new = true;
        }
    });
    if open_new {
        state.new_branch = Some(String::new());
    }
    action
}

/// What picking a branch from the dropdown should do: switch to it, or
/// nothing when it is already the current branch. Reselecting the current
/// branch is the ordinary case once the dropdown always shows it, and must
/// not spawn a redundant checkout.
pub(super) fn branch_select_action(name: &str, current: Option<&str>) -> Option<GitAction> {
    if Some(name) == current {
        None
    } else {
        Some(GitAction::SwitchBranch {
            name: name.to_string(),
        })
    }
}

/// The create-branch dialog, drawn in the shared popup layout.
pub(super) fn create_branch_dialog(ctx: &egui::Context, state: &mut GitState) -> Option<GitAction> {
    let busy = state.busy();
    let buf = state.new_branch.as_mut()?;
    let mut enter = false;
    let outcome = dialog(
        ctx,
        "create_branch_modal",
        "New branch",
        |ui| {
            Text::new("branch name").muted().show(ui);
            ui.add_space(SPACE_SMALL);
            let resp = bordered_input(ui, buf, f32::INFINITY, "");
            enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            busy_note(ui, busy);
        },
        &confirm_buttons("Create", ButtonKind::Primary, busy),
    );
    if (enter && busy.is_none()) || outcome.clicked == Some(1) {
        let name = state.new_branch.take().unwrap_or_default();
        let name = name.trim().to_string();
        if name.is_empty() {
            None
        } else {
            Some(GitAction::CreateBranch { name })
        }
    } else if outcome.clicked == Some(0) || outcome.closed {
        state.new_branch = None;
        None
    } else {
        None
    }
}

/// Delete confirmation for the right-clicked branch. The target is fixed:
/// the dialog names it and offers no picker.
pub(super) fn delete_branch_dialog(ctx: &egui::Context, state: &mut GitState) -> Option<GitAction> {
    let busy = state.busy();
    let name = state.pending_branch_delete.clone()?;
    let outcome = dialog(
        ctx,
        "delete_branch_modal",
        "Delete branch",
        |ui| {
            Text::new("Delete branch").muted().show(ui);
            ui.add_space(SPACE_SMALL);
            detail_box(ui, |ui| {
                Text::new(&name).strong().show(ui);
            });
            busy_note(ui, busy);
        },
        &confirm_buttons("Delete", ButtonKind::Danger, busy),
    );
    if outcome.clicked == Some(1) {
        Some(GitAction::ConfirmBranchDelete)
    } else if outcome.clicked == Some(0) || outcome.closed {
        state.pending_branch_delete = None;
        None
    } else {
        None
    }
}

/// The branches a pull or merge into `target` may bring in: remote branches
/// for a pull, every other local branch then every remote branch for a merge.
pub(super) fn branch_op_sources(
    kind: BranchOpKind,
    target: &str,
    branches: &Branches,
) -> Vec<String> {
    match kind {
        BranchOpKind::Pull => branches.remotes.clone(),
        BranchOpKind::Merge => branches
            .all
            .iter()
            .filter(|name| name.as_str() != target)
            .chain(branches.remotes.iter())
            .cloned()
            .collect(),
    }
}

/// The pull or merge confirmation: names the source and the target branch,
/// both picked in the branch menu.
pub(super) fn branch_op_dialog(ctx: &egui::Context, state: &mut GitState) -> Option<GitAction> {
    let busy = state.busy();
    let op = state.pending_branch_op.clone()?;
    let title = op_label(op.kind);
    let outcome = dialog(
        ctx,
        "branch_op_modal",
        title,
        |ui| {
            Text::new("from").muted().show(ui);
            ui.add_space(SPACE_SMALL);
            detail_box(ui, |ui| {
                Text::new(&op.source).strong().show(ui);
            });
            ui.add_space(SPACE_SMALL);
            Text::new("into branch").muted().show(ui);
            ui.add_space(SPACE_SMALL);
            detail_box(ui, |ui| {
                Text::new(&op.target).strong().show(ui);
            });
            busy_note(ui, busy);
        },
        &confirm_buttons(title, ButtonKind::Primary, busy),
    );
    if outcome.clicked == Some(1) {
        Some(GitAction::ConfirmBranchOp)
    } else if outcome.clicked == Some(0) || outcome.closed {
        state.pending_branch_op = None;
        None
    } else {
        None
    }
}

/// Discard confirmation modal, shown when a discard is pending, drawn in the
/// shared popup layout.
pub(super) fn discard_dialog(ctx: &egui::Context, state: &mut GitState) -> Option<GitAction> {
    let busy = state.busy();
    let path = state.pending_discard.clone()?;
    let target = discard_target(&state.status, &path);
    let outcome = dialog(
        ctx,
        "discard_modal",
        "Discard changes",
        |ui| {
            match target {
                DiscardTarget::File => {
                    Text::new("Discard changes to").muted().show(ui);
                    ui.add_space(SPACE_SMALL);
                    detail_box(ui, |ui| {
                        Text::new(&path).strong().show(ui);
                    });
                }
                DiscardTarget::Folder(count) => {
                    Text::new("Discard changes in").muted().show(ui);
                    ui.add_space(SPACE_SMALL);
                    detail_box(ui, |ui| {
                        Text::new(&path).strong().show(ui);
                        Text::new(format!(
                            "{count} tracked file{} will be reverted",
                            if count == 1 { "" } else { "s" }
                        ))
                        .muted()
                        .show(ui);
                    });
                }
            }
            busy_note(ui, busy);
        },
        &confirm_buttons("Discard", ButtonKind::Danger, busy),
    );
    if outcome.clicked == Some(1) {
        Some(GitAction::ConfirmDiscard)
    } else if outcome.clicked == Some(0) || outcome.closed {
        state.pending_discard = None;
        None
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_the_current_branch_returns_no_action() {
        assert!(branch_select_action("main", Some("main")).is_none());
    }

    #[test]
    fn selecting_a_different_branch_returns_a_switch() {
        match branch_select_action("feature", Some("main")) {
            Some(GitAction::SwitchBranch { name }) => assert_eq!(name, "feature"),
            _ => panic!("expected a switch action"),
        }
    }

    #[test]
    fn delete_is_offered_off_the_current_branch_only() {
        assert!(can_delete("feature", Some("main")));
        assert!(!can_delete("main", Some("main")));
        assert!(can_delete("main", None));
    }

    #[test]
    fn pull_sources_are_remote_branches() {
        let b = Branches {
            current: Some("main".into()),
            all: vec!["main".into(), "feature".into()],
            remotes: vec!["origin/main".into()],
        };
        assert_eq!(
            branch_op_sources(BranchOpKind::Pull, "main", &b),
            ["origin/main"]
        );
    }

    #[test]
    fn merge_sources_are_other_locals_then_remotes() {
        let b = Branches {
            current: Some("main".into()),
            all: vec!["main".into(), "feature".into()],
            remotes: vec!["origin/main".into()],
        };
        assert_eq!(
            branch_op_sources(BranchOpKind::Merge, "main", &b),
            ["feature", "origin/main"]
        );
    }
}
