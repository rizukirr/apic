---
title: gui-render-perf
date: 2026-12-17
status: approved
---

# gui-render-perf: Design

## Problem

The read-only JSON view (`json_editor` with `editing` false, used for live reply bodies and response examples) pretty-prints the text with `apic_core::json::pretty_json` on every frame, builds a line-number gutter string on every frame, and lays out and paints the whole galley even when only a screenful is visible. A 2 MB reply makes the GUI stutter.

The git diff pane calls `domain_diff::semantic_changes` inside `diff_body` on every frame, which parses both contract revisions each time.

`GitState::poll` and `ProjectState::poll` call `ctx.request_repaint()` on every frame while a job or file dialog is pending, so the app spins at full frame rate. Every git job and every file dialog already calls a notifier that repaints when it finishes.

## Goals

1. Read-only JSON is pretty-printed and highlighted once per distinct `(text, font, theme)`. Criterion: a unit test calls the cached builder twice with the same input and gets the same `Arc` (pointer equal).
2. Read-only JSON over 500 lines paints only the lines that intersect the clip rect. Criterion: a unit test of the visible-range helper returns a range bounded by the clip rect for a 100 000 line document, and `json_editor(ui, &mut big, false)` with a 100 000 line body runs in the egui test harness.
3. Read-only JSON of 500 lines or fewer keeps the selectable `TextEdit` view with the gutter.
4. Large read-only JSON has a Copy button that puts the pretty-printed text on the clipboard.
5. The per-line highlighted jobs concatenate back to exactly the pretty-printed text minus newlines, line for line. Criterion: unit test.
6. `DiffData` carries `field_changes: Option<Vec<FieldChange>>`, computed on the job thread, and `diff_body` no longer calls `semantic_changes`. Criterion: `grep semantic_changes apic-gui/src/features/git/ui` finds no call, and existing diff view tests pass.
7. `GitState::poll` and `ProjectState::poll` no longer call `request_repaint` when the channel is empty. Criterion: grep, plus existing state tests pass.

## Non-goals

- The editable JSON editor (`editing` true) is unchanged.
- The send poll's `request_repaint_after(100ms)` and the log filter debounce repaint are unchanged.
- The per-frame `line_diff` inside a multi-line field change is unchanged.

## Constraints

- No new dependency.
- `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --check` pass.
- Follow the existing GUI layering: highlighting stays in `ui/syntax_highlighting.rs`, the widget in `ui/base/input.rs`.

Run limits: at most 3 verify rounds, at most $0 on paid runs

## Approach

Pushback outcome: virtualize only above 500 lines so small replies keep text selection.

A `JsonDoc { text: String, lines: Vec<LayoutJob>, max_chars: usize }` is built by a new `FrameCache` computer in `syntax_highlighting.rs`: it pretty-prints (or uses the `(no example)` placeholder for blank input), runs `highlight_json`, then splits the job's sections at newlines into one `LayoutJob` per line. The cache returns `Arc<JsonDoc>`.

`json_editor` with `editing` false fetches the doc. At 500 lines or fewer it shows the current gutter plus `TextEdit` using `doc.text`. Above that it shows a Copy button, then allocates a rect of `line_count * row_height` tall and `gutter + max_chars * char_width` wide, computes the visible line range from the clip rect, and paints the gutter number and the line galley for each visible line only.

`DiffData` gains `field_changes`, set by a `DiffData::new(raw, old_blob, new_blob)` constructor used by both jobs and the view tests. `diff_body` reads it.

The two `request_repaint` calls in the `TryRecvError::Empty` arms are deleted.

## Alternatives considered

- `ScrollArea::show_rows` inside the widget, as `inline_diff_view` does. Rejected: `json_editor` sits inside a pane that owns the scroll, and a nested scroll area changes the layout of every response pane.
- Caching only, no virtualization. Smallest, but the full galley still tessellates every frame, so goal 2 is unmet.

## Testing

Unit tests in `syntax_highlighting.rs` for goals 1 and 5, a pure visible-range helper test for goal 2, the existing `json_editor_renders_edit_and_preview` extended with a 100 000 line preview, and the existing git view and state tests for goals 6 and 7.

## Open questions

N/A: every question was settled by the decision log.
