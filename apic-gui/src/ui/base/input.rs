//! Text input primitives, including the line-numbered JSON editor.

use eframe::egui::{self, TextBuffer};
use egui::Stroke;

use crate::ui::base::{ButtonKind, Size, Text, Tone, button, url_layout_job};

use crate::ui::theme::SPACE_SMALL;

/// A single-line bordered text input. A non-finite `width` (`f32::INFINITY`)
/// fills the available space; otherwise the box is exactly `width` wide.
pub(crate) fn bordered_input(
    ui: &mut egui::Ui,
    buf: &mut String,
    width: f32,
    hint: &str,
) -> egui::Response {
    bordered_input_colored(ui, buf, width, hint, false)
}

/// `bordered_input` with an explicit error state: when `error` is set the
/// border and text turn red to flag an invalid value.
pub(crate) fn bordered_input_colored(
    ui: &mut egui::Ui,
    buf: &mut String,
    width: f32,
    hint: &str,
    error: bool,
) -> egui::Response {
    let p = crate::ui::theme::palette(ui.ctx());
    egui::Frame::new()
        .stroke(Stroke::new(
            1.0,
            if error { p.error } else { p.outline_variant },
        ))
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            let fill = !width.is_finite();
            if fill {
                ui.set_min_width(ui.available_width());
            }
            ui.add(
                egui::TextEdit::singleline(buf)
                    .frame(egui::Frame::NONE)
                    .hint_text(hint)
                    .text_color(if error { p.error } else { p.on_surface })
                    .desired_width(if fill { f32::INFINITY } else { width }),
            )
        })
        .inner
}

/// An editable table cell that fills its column. With `egui_extras` the column
/// owns the width, so the cell just stretches to it.
pub(crate) fn tcell_edit(ui: &mut egui::Ui, buf: &mut String, hint: &str) -> egui::Response {
    InlineInput::new(buf).hint(hint).show(ui)
}

/// `tcell_edit` whose variable references are coloured like the URL bar, by
/// `defined`. `monospace` picks the monospace font (header values) over the
/// body font (query values).
pub(crate) fn tcell_edit_vars(
    ui: &mut egui::Ui,
    buf: &mut String,
    hint: &str,
    monospace: bool,
    defined: &dyn Fn(&str) -> bool,
) -> egui::Response {
    let input = InlineInput::new(buf).hint(hint).vars(defined);
    if monospace {
        input.mono().show(ui)
    } else {
        input.show(ui)
    }
}

/// A frameless single-line field that reads as part of the text around it,
/// such as an endpoint name or a response code edited in place. Built with
/// [`InlineInput::new`], drawn with [`InlineInput::show`].
#[must_use]
pub(crate) struct InlineInput<'a> {
    buf: &'a mut String,
    hint: &'a str,
    width: f32,
    tone: Tone,
    mono: bool,
    id: Option<egui::Id>,
    vars: Option<&'a dyn Fn(&str) -> bool>,
    grow: bool,
    size: Size,
}

impl<'a> InlineInput<'a> {
    /// A field editing `buf`, as wide as the space it sits in, in the
    /// default tone.
    pub(crate) fn new(buf: &'a mut String) -> Self {
        Self {
            buf,
            hint: "",
            width: f32::INFINITY,
            tone: Tone::Default,
            mono: false,
            id: None,
            vars: None,
            grow: false,
            size: Size::Body,
        }
    }

    /// Greyed text shown while the field is empty.
    pub(crate) fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }

    /// Makes the field exactly `width` wide.
    pub(crate) fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Draws the text in `tone`.
    pub(crate) fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// Draws the text at `size` instead of body size.
    pub(crate) fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// Uses the monospace font.
    pub(crate) fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// Lets the field grow past its width as the text gets longer, instead
    /// of scrolling the text inside it.
    pub(crate) fn grow(mut self) -> Self {
        self.grow = true;
        self
    }

    /// Gives the field a fixed id, so focus can be moved to it.
    pub(crate) fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }

    /// Colours the variable references in the text, by whether `defined`
    /// accepts their name, like [`url_layout_job`]. The tone is then unused.
    pub(crate) fn vars(mut self, defined: &'a dyn Fn(&str) -> bool) -> Self {
        self.vars = Some(defined);
        self
    }

    /// Draws the field.
    pub(crate) fn show(self, ui: &mut egui::Ui) -> egui::Response {
        let p = crate::ui::theme::palette(ui.ctx());
        let style = if self.mono {
            egui::TextStyle::Monospace
        } else {
            egui::TextStyle::Body
        };
        let mut font = style.resolve(ui.style());
        if let Some(points) = self.size.points() {
            font.size = points;
        }
        let mut edit = egui::TextEdit::singleline(self.buf)
            .frame(egui::Frame::NONE)
            .font(font.clone())
            .hint_text(self.hint)
            .text_color(self.tone.color(p))
            .desired_width(self.width)
            .clip_text(!self.grow);
        if let Some(id) = self.id {
            edit = edit.id(id);
        }
        match self.vars {
            Some(defined) => {
                let mut layouter = |ui: &egui::Ui, buf: &dyn TextBuffer, wrap_width: f32| {
                    let mut job = url_layout_job(buf.as_str(), p, font.clone(), defined);
                    job.wrap.max_width = wrap_width;
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                ui.add(edit.layouter(&mut layouter))
            }
            None => ui.add(edit),
        }
    }
}

/// An editable multiline code box with a frame, `rows` lines tall at least,
/// as wide as the space it sits in. For text that is not JSON, or JSON that
/// does not parse yet; JSON bodies use [`json_editor`].
pub(crate) fn code_editor(ui: &mut egui::Ui, buf: &mut String, rows: usize) -> egui::Response {
    ui.add(
        egui::TextEdit::multiline(buf)
            .code_editor()
            .desired_width(f32::INFINITY)
            .desired_rows(rows),
    )
}

/// Read-only monospace text with no frame, as wide as the space it sits in,
/// selectable so it can be copied.
pub(crate) fn code_view(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let mut shown = text;
    ui.add(
        egui::TextEdit::multiline(&mut shown)
            .code_editor()
            .frame(egui::Frame::NONE)
            .desired_width(f32::INFINITY),
    )
}

/// A framed multiline text box filling the space it is given, such as a
/// commit message.
pub(crate) fn text_area(ui: &mut egui::Ui, buf: &mut String, hint: &str) -> egui::Response {
    ui.add_sized(
        ui.available_size(),
        egui::TextEdit::multiline(buf).hint_text(hint),
    )
}

/// A checkbox with `label` beside it, or none when `label` is empty.
pub(crate) fn checkbox(ui: &mut egui::Ui, checked: &mut bool, label: &str) -> egui::Response {
    ui.checkbox(checked, label)
}

/// A checkbox for a group: ticked when every item is, a dash when only some
/// are (`mixed`), and empty when none are.
pub(crate) fn checkbox_mixed(ui: &mut egui::Ui, checked: &mut bool, mixed: bool) -> egui::Response {
    ui.add(egui::Checkbox::new(checked, "").indeterminate(mixed))
}

/// `TextEdit` layouter used by `json_editor`, so its editable and read-only
/// variants color JSON identically. The highlight is memoized per
/// `(text, font)`, so re-rendering unchanged JSON every frame is cheap.
fn json_layouter(
    ui: &egui::Ui,
    buf: &dyn TextBuffer,
    wrap_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let font_id = egui::TextStyle::Monospace.resolve(ui.style());
    let mut job =
        crate::ui::syntax_highlighting::highlight_json_cached(ui.ctx(), buf.as_str(), &font_id);
    job.wrap.max_width = wrap_width;
    ui.fonts_mut(|f| f.layout_job(job))
}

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
    let (row_h, char_w) = ui.fonts_mut(|f| (f.row_height(&font_id), f.glyph_width(&font_id, '0')));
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
        ui.painter()
            .galley(egui::pos2(rect.left(), y), number, muted);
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
