# gui-render-perf: Implementation Plan

**Spec:** docs/specs/2026-12-17-gui-render-perf-design.md
**Goal:** Large read-only JSON renders fast, the git field diff is computed once per job, and pending git jobs or file dialogs stop forcing a repaint every frame.
**Architecture:** A cached `JsonDoc` (pretty text plus one highlighted job per line) feeds a read-only view that paints only clip-visible lines above 500 lines. `DiffData` gains `field_changes`, built on the job thread. The busy `request_repaint` in two poll loops is deleted, since each job already notifies on completion.

## Global constraints
- No new dependency.
- `cargo test -p apic-gui`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all --check` pass.
- Highlighting stays in `apic-gui/src/ui/syntax_highlighting.rs`, the widget in `apic-gui/src/ui/base/input.rs`.
- The editable JSON editor (`editing` true) behaves as before.

### Task 1: cached JSON doc and virtualized read-only view → verify: `cargo test -p apic-gui` exits 0 and `cargo clippy --workspace --all-targets -- -D warnings` exits 0

**Blocked by:** none

**Files:**
- Modify: `apic-gui/src/ui/syntax_highlighting.rs`
- Modify: `apic-gui/src/ui/base/input.rs:229-304`

- [x] Step 1: In `syntax_highlighting.rs`, add `use std::sync::Arc;` and, after `highlight_json_cached`, add:

```rust
/// Read-only JSON, pretty-printed and split into one highlighted job per
/// line, built once per distinct text, font and theme by [`json_doc_cached`].
pub(crate) struct JsonDoc {
    /// The pretty-printed text, or `(no example)` for blank input.
    pub(crate) text: String,

    /// One job per line of `text`, without the newline.
    pub(crate) lines: Vec<LayoutJob>,

    /// The longest line of `text`, in chars.
    pub(crate) max_chars: usize,
}

/// Builds the [`JsonDoc`] for `raw`.
pub(crate) fn json_doc(raw: &str, font_id: FontId, p: &Palette) -> JsonDoc {
    let text = if raw.trim().is_empty() {
        "(no example)".to_string()
    } else {
        apic_core::json::pretty_json(raw)
    };
    let lines = split_lines(&highlight_json(&text, font_id, p));
    let max_chars = text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
    JsonDoc {
        text,
        lines,
        max_chars,
    }
}

/// Splits `job` at its newlines into one job per line, keeping each
/// section's format. A trailing newline does not start an extra line.
fn split_lines(job: &LayoutJob) -> Vec<LayoutJob> {
    let mut lines = vec![LayoutJob::default()];
    for section in &job.sections {
        for (n, piece) in job.text[section.byte_range.clone()].split('\n').enumerate() {
            if n > 0 {
                lines.push(LayoutJob::default());
            }
            if !piece.is_empty() {
                let line = lines.last_mut().expect("starts with one line");
                line.append(piece, 0.0, section.format.clone());
            }
        }
    }
    if job.text.ends_with('\n') {
        lines.pop();
    }
    lines
}

#[derive(Default)]
struct JsonDocBuilder;

impl ComputerMut<(&str, &FontId, egui::Theme), Arc<JsonDoc>> for JsonDocBuilder {
    fn compute(&mut self, (text, font_id, theme): (&str, &FontId, egui::Theme)) -> Arc<JsonDoc> {
        Arc::new(json_doc(text, font_id.clone(), super::theme::palette_for(theme)))
    }
}

type JsonDocCache = FrameCache<Arc<JsonDoc>, JsonDocBuilder>;

/// Memoized [`json_doc`], keyed by `(text, font, theme)` like
/// [`highlight_json_cached`], so a large reply is formatted and highlighted
/// once rather than on every frame.
pub(crate) fn json_doc_cached(ctx: &egui::Context, text: &str, font_id: &FontId) -> Arc<JsonDoc> {
    let theme = ctx.theme();
    ctx.memory_mut(|mem| {
        mem.caches
            .cache::<JsonDocCache>()
            .get((text, font_id, theme))
            .clone()
    })
}
```

- [x] Step 2: Add these tests to the `tests` module of `syntax_highlighting.rs`:

```rust
    #[test]
    fn json_doc_is_built_once_per_text() {
        let ctx = egui::Context::default();
        let font = FontId::monospace(12.0);
        let a = json_doc_cached(&ctx, r#"{"a": [1, 2]}"#, &font);
        let b = json_doc_cached(&ctx, r#"{"a": [1, 2]}"#, &font);
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn json_doc_lines_match_the_pretty_text() {
        for raw in [r#"{"a": [1, 2], "b": {"c": "x\ny"}}"#, "", "not json", "[]"] {
            let doc = json_doc(raw, FontId::monospace(12.0), &PALETTE);
            let lines: Vec<&str> = doc.lines.iter().map(|j| j.text.as_str()).collect();
            assert_eq!(lines, doc.text.lines().collect::<Vec<_>>(), "for {raw:?}");
            let longest = doc.text.lines().map(|l| l.chars().count()).max().unwrap_or(0);
            assert_eq!(doc.max_chars, longest);
        }
    }
```

- [x] Step 3: In `input.rs`, replace `json_editor` (from its doc comment through its closing brace) with the code below, and import `button`, `ButtonKind` from `crate::ui::base` alongside the existing `Text, Tone, url_layout_job` import if they are not already in scope:

```rust
/// Read-only JSON longer than this many lines paints only the lines on
/// screen instead of a selectable text box.
const VIRTUAL_LINES: usize = 500;

/// A line-numbered JSON editor. `editing` picks editable vs read-only. A dim
/// gutter of logical line numbers sits left of the syntax-highlighted text;
/// soft-wrap is off so numbers stay 1:1 and long lines scroll horizontally.
/// This is the single JSON block used everywhere. Renders as a plain
/// vertical block that grows to its content height; the enclosing pane owns
/// the scroll, so this widget has no scroll area of its own.
///
/// The read-only view pretty-prints and highlights once per distinct text,
/// shows a placeholder when empty, and above [`VIRTUAL_LINES`] lines paints
/// only the lines inside the clip rect, with a Copy button in place of text
/// selection.
pub(crate) fn json_editor(ui: &mut egui::Ui, buf: &mut String, editing: bool) {
    if editing {
        json_text_edit(ui, buf, true);
        return;
    }
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let doc = crate::ui::syntax_highlighting::json_doc_cached(ui.ctx(), buf, &font_id);
    if doc.lines.len() <= VIRTUAL_LINES {
        let mut text = doc.text.clone();
        json_text_edit(ui, &mut text, false);
        return;
    }
    if button(ui, "Copy", ButtonKind::Secondary).clicked() {
        ui.ctx().copy_text(doc.text.clone());
    }
    let p = crate::ui::theme::palette(ui.ctx());
    let count = doc.lines.len();
    let digits = count.to_string().len();
    let (row_h, char_w) =
        ui.fonts_mut(|f| (f.row_height(&font_id), f.glyph_width(&font_id, '0')));
    // vibekit: the floor only matters in the fontless test harness, where the
    // row height is 0. Real fonts are far above 1.0.
    let row_h = row_h.max(1.0);
    let text_x = digits as f32 * char_w + SPACE_SMALL;
    let width = text_x + doc.max_chars as f32 * char_w;
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(width.max(ui.available_width()), row_h * count as f32),
        egui::Sense::hover(),
    );
    let clip = ui.clip_rect();
    let muted = Tone::Muted.color(p);
    for i in visible_lines(rect.top(), row_h, count, clip.top(), clip.bottom()) {
        let y = rect.top() + i as f32 * row_h;
        let (number, line) = ui.fonts_mut(|f| {
            (
                f.layout_no_wrap(format!("{:>digits$}", i + 1), font_id.clone(), muted),
                f.layout_job(doc.lines[i].clone()),
            )
        });
        ui.painter().galley(egui::pos2(rect.left(), y), number, muted);
        ui.painter()
            .galley(egui::pos2(rect.left() + text_x, y), line, p.on_surface);
    }
}

/// The lines of a `count`-line block whose top is at `top`, each `row_h`
/// tall, that intersect the vertical span from `clip_top` to `clip_bottom`.
fn visible_lines(
    top: f32,
    row_h: f32,
    count: usize,
    clip_top: f32,
    clip_bottom: f32,
) -> std::ops::Range<usize> {
    let first = ((clip_top - top) / row_h).floor().max(0.0) as usize;
    let last = ((clip_bottom - top) / row_h).ceil().max(0.0) as usize;
    first.min(count)..last.min(count)
}

/// The gutter plus `TextEdit` JSON box, editable when `editing`.
fn json_text_edit(ui: &mut egui::Ui, text: &mut String, editing: bool) {
    let p = crate::ui::theme::palette(ui.ctx());
    let line_count = text.lines().count().max(1);
    let mut layouter = json_layouter;
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(0, 4))
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let gutter: String = (1..=line_count).map(|n| format!("{n}\n")).collect();
                ui.add(egui::Label::new(
                    Text::new(gutter).muted().mono().rich_in(p),
                ));
                ui.add_space(SPACE_SMALL);
                ui.add(
                    egui::TextEdit::multiline(text)
                        .code_editor()
                        .frame(egui::Frame::NONE)
                        .interactive(editing)
                        .lock_focus(editing)
                        .layouter(&mut layouter)
                        .desired_width(f32::INFINITY),
                );
            });
        });
}
```

- [x] Step 4: In the `tests` module of `input.rs`, add a 100 000 element array to `json_editor_renders_edit_and_preview` and a `visible_lines` test:

```rust
    #[test]
    fn json_editor_renders_edit_and_preview() {
        let mut big = format!("[{}]", vec!["1"; 100_000].join(","));
        for preference in crate::ui::theme::BOTH_THEMES {
            crate::ui::theme::run_in_theme(preference, |ui| {
                let mut good = "{\n  \"a\": 1\n}".to_string();
                let mut empty = String::new();
                json_editor(ui, &mut good, true);
                json_editor(ui, &mut good, false);
                json_editor(ui, &mut empty, false);
                json_editor(ui, &mut big, false);
            });
        }
    }

    #[test]
    fn visible_lines_stays_inside_the_clip() {
        assert_eq!(visible_lines(0.0, 10.0, 100_000, 500.0, 800.0), 50..80);
        assert_eq!(visible_lines(1000.0, 10.0, 5, 0.0, 100.0), 0..0);
        assert_eq!(visible_lines(0.0, 10.0, 5, 20.0, 900.0), 2..5);
        assert_eq!(visible_lines(0.0, 10.0, 5, -50.0, 15.0), 0..2);
    }
```

- [x] Step 5: Run `cargo fmt --all`, then `cargo test -p apic-gui`, then `cargo clippy --workspace --all-targets -- -D warnings`.
- [x] Step 6: Commit `perf(gui): format and highlight read-only JSON once and paint only visible lines`.

### Task 2: field changes computed on the git job thread → verify: `cargo test -p apic-gui` exits 0, `cargo clippy --workspace --all-targets -- -D warnings` exits 0, and `grep -rn semantic_changes apic-gui/src/features/git/ui` finds no match

**Blocked by:** none

**Files:**
- Modify: `apic-gui/src/features/git/data/jobs.rs:11-36,110-163`
- Modify: `apic-gui/src/features/git/ui/view/mod.rs:322-375`

- [x] Step 1: In `jobs.rs`, change the import to `use crate::features::git::domain::diff::{DiffRow, FieldChange, parse_unified, semantic_changes};`, add this field to the end of `DiffData`:

```rust
    /// The field-level changes between `old_blob` and `new_blob`, computed
    /// here on the job thread so the view never parses a contract on a
    /// frame. `None` when there is no field-level view.
    pub(crate) field_changes: Option<Vec<FieldChange>>,
```

and add after the struct:

```rust
impl DiffData {
    /// Builds a `DiffData`, parsing `raw` into rows and comparing the blobs
    /// field by field.
    pub(crate) fn new(raw: String, old_blob: Option<String>, new_blob: Option<String>) -> Self {
        let rows = parse_unified(&raw);
        let field_changes = semantic_changes(old_blob.as_deref(), new_blob.as_deref());
        Self {
            raw,
            rows,
            old_blob,
            new_blob,
            field_changes,
        }
    }
}
```

- [x] Step 2: Replace both `Ok(DiffData { ... })` literals in `jobs.rs` (the working-tree diff job and `commit_diff_job`) with `Ok(DiffData::new(raw, old_blob, new_blob))`, deleting the now unused `let rows = parse_unified(&raw);` line in the first.
- [x] Step 3: In `view/mod.rs` `diff_body`, replace the `semantic_changes` call with `let field_changes = data.field_changes.as_deref();`, and the final match with:

```rust
    match field_changes.filter(|_| !*show_line_diff) {
        Some(changes) => semantic_diff_view(ui, changes),
        None => inline_diff_view(ui, &data.rows),
    }
```

- [x] Step 4: In the `view/mod.rs` test helper `diff_data`, return `DiffData::new(raw.to_string(), old_blob.map(str::to_string), new_blob.map(str::to_string))`.
- [x] Step 5: Run `cargo fmt --all`, then `cargo test -p apic-gui`, then `cargo clippy --workspace --all-targets -- -D warnings`.
- [x] Step 6: Commit `perf(gui): compute git field changes on the job thread`.

### Task 3: no busy repaint while a git job or file dialog is pending → verify: `cargo test -p apic-gui` exits 0, `cargo clippy --workspace --all-targets -- -D warnings` exits 0, and `grep -n "Empty) => ctx.request_repaint\|ctx.request_repaint();$" apic-gui/src/features/git/ui/state.rs apic-gui/src/features/project/ui/state.rs` finds no match

**Blocked by:** Task 2

**Files:**
- Modify: `apic-gui/src/features/git/ui/state.rs:650`
- Modify: `apic-gui/src/features/project/ui/state.rs:216-219`

- [ ] Step 1: In `features/git/ui/state.rs` `poll`, replace `Err(TryRecvError::Empty) => ctx.request_repaint(),` with:

```rust
                // The job's notifier repaints when it finishes, so an empty
                // channel needs no repaint of its own.
                Err(TryRecvError::Empty) => {}
```

- [ ] Step 2: In `features/project/ui/state.rs` `poll`, replace the `Err(std::sync::mpsc::TryRecvError::Empty)` arm body with `Vec::new()` alone, with the comment `// The dialog thread repaints when it returns.` above the arm.
- [ ] Step 3: Run `cargo fmt --all`, then `cargo test -p apic-gui`, then `cargo clippy --workspace --all-targets -- -D warnings`.
- [ ] Step 4: Commit `perf(gui): stop repainting every frame while a git job or file dialog runs`.
