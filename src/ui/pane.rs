use crate::app::*;
use eframe::egui::{self, text::CCursor, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use qiff::{
    diff::CellState,
    editor::{Display, Editor, Input},
    icons::{self, Icon},
    model::View,
    theme::*,
};

#[derive(Clone, Copy)]
pub(crate) enum Chunk {
    Copy {
        change: usize,
        from: usize,
        to: usize,
    },
    Drop {
        change: usize,
        pane: usize,
    },
}

/// For each line of a pane's text: its comparison row and how many filler rows follow it.
pub(crate) struct LineMap {
    revision: u64,
    lead: usize,
    info: Vec<(Option<usize>, usize)>,
}

impl LineMap {
    pub(crate) fn build(rows: &[qiff::diff::DiffRow], pane: usize, revision: u64) -> Self {
        let mut lead = 0usize;
        let mut info: Vec<(Option<usize>, usize)> = Vec::new();
        let mut last = None;
        for (index, row) in rows.iter().enumerate() {
            match row.cells.get(pane).and_then(|c| c.line) {
                Some(line) => {
                    if info.len() <= line {
                        info.resize(line + 1, (None, 0));
                    }
                    info[line].0 = Some(index);
                    last = Some(line);
                }
                None => match last {
                    Some(line) => info[line].1 += 1,
                    None => lead += 1,
                },
            }
        }
        LineMap {
            revision,
            lead,
            info,
        }
    }
}

/// Lines longer than this many columns are drawn cut off (the rest is still in the buffer).
// ponytail: a line of millions of characters would otherwise be laid out in full every frame; scrolling sideways past this column shows nothing.
const MAX_COLS: usize = 10_000;

/// How one text line is drawn.
struct LineStyle<'a> {
    font: &'a FontId,
    tab_w: usize,
    line_h: f32,
    char_w: f32,
    /// Screen x where the text starts.
    left: f32,
    selection: Color32,
}

/// The display row of a buffer line, or the row after the last one for the empty line at the end.
fn row_of_line(map: &LineMap, editor: &Editor, line: usize) -> usize {
    let line = editor.comparison_line(line);
    match map.info.get(line) {
        Some((Some(row), _)) => *row,
        _ => match map.info.last() {
            Some((Some(row), fill)) => row + 1 + fill,
            _ => map.lead,
        },
    }
}

/// Draws one line of the buffer: text with word highlights, then the part of the selection that falls on it.
#[allow(clippy::too_many_arguments)]
fn paint_line(
    painter: &egui::Painter,
    st: &LineStyle,
    editor: &Editor,
    text_buf: &str,
    line: usize,
    top: f32,
    cell: &qiff::diff::Cell,
    tint: Color32,
) {
    let body = editor.body(text_buf, line);
    let display = Display::new(body, st.tab_w);
    let cut = display.byte_at_column(MAX_COLS);
    let shown = &display.text[..cut];
    // Highlights belong to the text the comparison saw; if the line was edited since, show none.
    let spans: Vec<(usize, usize)> = if !cell.spans.is_empty() && cell.text.as_deref() == Some(body)
    {
        display
            .spans(body, &cell.spans)
            .into_iter()
            .filter(|(_, b)| *b <= cut)
            .collect()
    } else {
        Vec::new()
    };
    let galley = painter.layout_job(line_job(
        shown,
        &spans,
        tint,
        st.font,
        None,
        egui::Align::TOP,
    ));
    let (a, b) = editor.selection();
    let range = editor.index.range(line, text_buf.len());
    if a != b && a < range.end && b > range.start {
        let x_of = |offset: usize| {
            let rel = offset.saturating_sub(range.start).min(body.len());
            let column = display.column(body[..rel].chars().count()).min(MAX_COLS);
            galley.pos_from_cursor(CCursor::new(column)).min.x
        };
        let from = x_of(a);
        // A selection that runs past the end of the line shows the line break as a little extra.
        let to = if b > range.start + body.len() {
            galley.size().x + st.char_w * 0.6
        } else {
            x_of(b)
        };
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(st.left + from, top),
                Pos2::new(st.left + to.max(from), top + st.line_h),
            ),
            0.0,
            st.selection,
        );
    }
    let y = top + (st.line_h - galley.size().y) / 2.0;
    painter.galley(Pos2::new(st.left, y), galley, text());
}

/// Draws the caret (and any text an input method is composing) on `line`. Returns the caret rectangle.
#[allow(clippy::too_many_arguments)]
fn paint_caret(
    ui: &egui::Ui,
    painter: &egui::Painter,
    st: &LineStyle,
    editor: &Editor,
    text_buf: &str,
    line: usize,
    top: f32,
    visible: bool,
) -> Rect {
    let body = editor.body(text_buf, line);
    let display = Display::new(body, st.tab_w);
    let shown = &display.text[..display.byte_at_column(MAX_COLS)];
    let galley = painter.layout_no_wrap(shown.to_owned(), st.font.clone(), Color32::WHITE);
    let start = editor.index.start(line);
    let rel = editor.cursor.saturating_sub(start).min(body.len());
    let column = display.column(body[..rel].chars().count()).min(MAX_COLS);
    let x = st.left + galley.pos_from_cursor(CCursor::new(column)).min.x;
    let rect = Rect::from_min_size(
        Pos2::new(x - 1.0, top + 1.0),
        Vec2::new(2.0, st.line_h - 2.0),
    );
    if visible {
        painter.rect_filled(rect, 0.5, text());
    }
    if !editor.preedit.is_empty() {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &editor.preedit,
            0.0,
            egui::TextFormat {
                font_id: st.font.clone(),
                color: text(),
                background: raised(),
                underline: Stroke::new(1.0_f32, text()),
                ..Default::default()
            },
        );
        let preedit = painter.layout_job(job);
        let y = top + (st.line_h - preedit.size().y) / 2.0;
        painter.galley(Pos2::new(x, y), preedit, text());
    }
    // Tell the system where the caret is so an input method can place its candidate window.
    ui.ctx().output_mut(|o| {
        o.ime = Some(egui::output::IMEOutput {
            rect: ui.clip_rect(),
            cursor_rect: rect,
        })
    });
    rect
}

#[derive(Default)]
pub(crate) struct PaneOut {
    pub(crate) offset: f32,
    pub(crate) clicked: Option<Option<usize>>,
    pub(crate) focused: bool,
    pub(crate) edited: bool,
    pub(crate) chunk: Option<Chunk>,
    /// The edit added or removed lines, so the comparison needs recomputing now.
    pub(crate) structural: bool,
}

pub(crate) fn state_tint(state: CellState) -> Color32 {
    match state {
        CellState::Modified => AMBER,
        CellState::Added => TEAL,
        CellState::Missing => faint(),
        CellState::Same => Color32::TRANSPARENT,
    }
}

/// One line of text with word-level highlights; `content` may include its trailing newline.
pub(crate) fn line_job(
    content: &str,
    spans: &[(usize, usize)],
    tint: Color32,
    font: &FontId,
    line_height: Option<f32>,
    valign: egui::Align,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let plain = egui::TextFormat {
        font_id: font.clone(),
        color: text(),
        line_height,
        valign,
        ..Default::default()
    };
    let strong = egui::TextFormat {
        background: tint.gamma_multiply(0.38),
        ..plain.clone()
    };
    let mut offset = 0;
    for &(start, end) in spans {
        if start < offset
            || end > content.len()
            || !content.is_char_boundary(start)
            || !content.is_char_boundary(end)
        {
            continue;
        }
        job.append(&content[offset..start], 0.0, plain.clone());
        job.append(&content[start..end], 0.0, strong.clone());
        offset = end;
    }
    job.append(&content[offset..], 0.0, plain);
    job
}

/// Where this pane's arrows copy a block: (to the right, to the left). Follows the comparison mode:
/// in a pair only the other pane of the pair, against a reference only toward the reference.
pub(crate) fn arrow_targets(
    mode: qiff::diff::CompareMode,
    pane: usize,
    n: usize,
) -> (Option<usize>, Option<usize>) {
    use qiff::diff::CompareMode;
    let toward = |t: usize| {
        if t > pane {
            (Some(t), None)
        } else {
            (None, Some(t))
        }
    };
    match mode {
        CompareMode::Pair(a, b) if pane == a => toward(b),
        CompareMode::Pair(a, b) if pane == b => toward(a),
        CompareMode::Pair(..) => (None, None),
        CompareMode::Reference(r) if pane != r => toward(r),
        _ => (
            (pane + 1 < n).then_some(pane + 1),
            (pane > 0).then(|| pane - 1),
        ),
    }
}

/// Meld-style block actions at the first row of each visible change: copy left, delete here, copy right.
#[allow(clippy::too_many_arguments)]
pub(crate) fn chunk_actions(
    ui: &mut egui::Ui,
    origin: Pos2,
    view: Rect,
    tops: &[f32],
    line_h: f32,
    comparison: &qiff::diff::FileComparison,
    pane: usize,
    panes_total: usize,
    selected: Option<usize>,
    labels: &[String],
) -> Option<Chunk> {
    let mut action = None;
    let (right_to, left_to) = arrow_targets(comparison.mode, pane, panes_total);
    let name = |i: usize| {
        labels
            .get(i)
            .cloned()
            .unwrap_or_else(|| pane_letter(i).to_string())
    };
    // Only panes that take part in the comparison can lose lines to a delete.
    let takes_part = match comparison.mode {
        qiff::diff::CompareMode::Pair(a, b) => pane == a || pane == b,
        _ => true,
    };
    let size = Vec2::new(20.0, (line_h - 4.0).max(14.0));
    let first = comparison
        .changes
        .partition_point(|c| tops[c.row + 1] <= view.min.y);
    for (change, block) in comparison.changes.iter().enumerate().skip(first) {
        if tops[block.row] > view.max.y {
            break;
        }
        let end = tops[(block.row
            + comparison
                .rows
                .iter()
                .skip(block.row)
                .take_while(|r| r.change == Some(change))
                .count())
        .min(tops.len() - 1)];
        let hovered = ui.rect_contains_pointer(Rect::from_x_y_ranges(
            origin.x + view.min.x..=origin.x + view.max.x,
            origin.y + tops[block.row]..=origin.y + end,
        ));
        if !hovered && selected != Some(change) {
            continue;
        }
        let has_lines = block.ranges.get(pane).is_some_and(|r| r.0 != r.1);
        let mut x = origin.x + view.max.x - 4.0;
        let y = origin.y + tops[block.row] + 2.0;
        for (icon, tip, act) in [
            (
                Icon::Right,
                right_to.map(|to| format!("Copy this block from {} to {}", name(pane), name(to))),
                right_to.map(|to| Chunk::Copy {
                    change,
                    from: pane,
                    to,
                }),
            ),
            (
                Icon::Difference,
                Some(format!("Delete this block from {}", name(pane))),
                (has_lines && takes_part).then_some(Chunk::Drop { change, pane }),
            ),
            (
                Icon::Left,
                left_to.map(|to| format!("Copy this block from {} to {}", name(pane), name(to))),
                left_to.map(|to| Chunk::Copy {
                    change,
                    from: pane,
                    to,
                }),
            ),
        ] {
            let Some(act) = act else {
                continue;
            };
            x -= size.x + 3.0;
            let rect = Rect::from_min_size(Pos2::new(x, y), size);
            // The editor underneath would show a text cursor; these are buttons.
            let response = ui
                .interact(
                    rect,
                    ui.id().with(("chunk", change, x as i32)),
                    Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::Default)
                .on_hover_text(tip.unwrap_or_default());
            let strong = response.hovered() || selected == Some(change);
            ui.painter().rect(
                rect,
                4.0,
                if response.hovered() {
                    pane_color(pane).gamma_multiply(0.35)
                } else {
                    raised()
                },
                Stroke::new(
                    1.0_f32,
                    if strong {
                        pane_color(pane).gamma_multiply(0.8)
                    } else {
                        border()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            icons::paint(
                ui,
                icon,
                rect.shrink(3.0),
                if strong { text() } else { muted() },
            );
            if response.clicked() {
                action = Some(act);
            }
        }
    }
    action
}

impl QiffApp {
    /// One pane: the diff-coloured row grid with the pane's live text drawn on it, chunk actions on top.
    /// Only the visible rows are drawn; typing, selection and the caret go through `qiff::editor`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn pane_body(
        &mut self,
        ui: &mut egui::Ui,
        pane: usize,
        panes_total: usize,
        tops: &[f32],
        line_h: f32,
        gutter: f32,
        char_w: f32,
        scroll_y: f32,
    ) -> PaneOut {
        let query = if self.find_open {
            self.find_text.to_lowercase()
        } else {
            String::new()
        };
        let wrap = self.wrap;
        let now = ui.input(|i| i.time);
        let workspace = &mut self.workspaces[self.active];
        let (ws_id, selected) = (workspace.id, workspace.selected_change);
        let View::Files { panes, comparison } = &mut workspace.view else {
            return PaneOut::default();
        };
        let comparison: &qiff::diff::FileComparison = comparison;
        let revision = comparison.revision;
        let labels: Vec<String> = panes.iter().map(|p| p.label.clone()).collect();
        let p = &mut panes[pane];
        let read_only = p.read_only;
        p.editor.sync(&p.text, p.rev);
        let rows = &comparison.rows;
        let width = ui.available_width();
        let view_h = ui.available_height();
        let editor_id = egui::Id::new(("qiff-editor", ws_id, pane));
        let focused = !wrap && ui.memory(|m| m.has_focus(editor_id));
        let mut out = PaneOut::default();

        // Keyboard, clipboard and input-method events go to the focused editor first, so this
        // frame already draws the result.
        let mut reveal = false;
        if focused {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    editor_id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: false,
                    },
                )
            });
            let events = ui.input(|i| i.events.clone());
            let page = ((view_h / line_h) as usize).saturating_sub(1).max(1);
            let (effect, clipboard) = p.editor.handle_events(
                &mut p.text,
                &Input {
                    read_only,
                    page,
                    now,
                    events: &events,
                },
            );
            if let Some(copied) = clipboard {
                ui.ctx().copy_text(copied);
            }
            if effect.changed {
                p.touch();
                p.editor.acknowledge(p.rev, &p.text);
                out.edited = true;
                out.structural = effect.structural;
            }
            reveal = effect.moved;
        }
        let (text_buf, editor) = (&p.text, &mut p.editor);
        let tab_w = editor.tab_width;
        let text_w = (editor.index.max_len + 8) as f32 * char_w;
        let content_w = if wrap {
            width
        } else {
            (gutter + 24.0 + text_w).max(width)
        };
        let font = FontId::monospace(self.prefs.font_size);
        // Where each buffer line sits among the filler rows; needed to find the caret's row.
        let map = if focused {
            let map_id = egui::Id::new(("qiff-linemap", ws_id, pane));
            Some(
                match ui
                    .data(|d| d.get_temp::<std::sync::Arc<LineMap>>(map_id))
                    .filter(|m| m.revision == revision)
                {
                    Some(map) => map,
                    None => {
                        let map = std::sync::Arc::new(LineMap::build(rows, pane, revision));
                        ui.data_mut(|d| d.insert_temp(map_id, map.clone()));
                        map
                    }
                },
            )
        } else {
            None
        };
        let mut target_offset = None;
        if let (true, Some(map)) = (reveal, &map) {
            // Keep the caret on screen after it moved.
            let top = row_of_line(map, editor, editor.line()) as f32 * line_h;
            if top < scroll_y {
                target_offset = Some(top);
            } else if top + line_h > scroll_y + view_h {
                target_offset = Some(top + line_h - view_h);
            }
        }
        let caret_blink_on = {
            let phase = (now - editor.last_input).rem_euclid(1.06);
            if focused {
                let next = if phase < 0.53 {
                    0.53 - phase
                } else {
                    1.06 - phase
                };
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(next + 0.01));
            }
            phase < 0.53
        };
        let mut scroll_by = 0.0_f32;
        let scroll = egui::ScrollArea::both()
            .id_salt(("qiff-pane", ws_id, pane))
            .auto_shrink([false, false])
            .animated(false)
            // Dragging inside the text selects it; only the wheel and the bars scroll.
            .scroll_source(
                egui::scroll_area::ScrollSource::SCROLL_BAR
                    | egui::scroll_area::ScrollSource::MOUSE_WHEEL,
            )
            .vertical_scroll_offset(scroll_y)
            .show_viewport(ui, |ui, view| {
                // One extra row below the last: the empty line after a final line ending lives there.
                let content_h = *tops.last().unwrap_or(&0.0) + if wrap { 0.0 } else { line_h };
                ui.set_min_size(Vec2::new(content_w, content_h));
                let origin = ui.max_rect().min;
                let painter = ui.painter().clone();
                let style = LineStyle {
                    font: &font,
                    tab_w,
                    line_h,
                    char_w,
                    left: origin.x + gutter,
                    selection: if focused {
                        ACCENT.gamma_multiply(0.38)
                    } else {
                        faint().gamma_multiply(0.35)
                    },
                };
                // Which buffer line and offset a point on screen means.
                let locate = |ui: &egui::Ui, editor: &Editor, pos: Pos2| {
                    let row = ((pos.y - origin.y) / line_h).floor().max(0.0) as usize;
                    let change = rows.get(row).and_then(|r| r.change);
                    let last = editor.index.len() - 1;
                    let line = if row >= rows.len() {
                        last
                    } else {
                        // Filler rows belong to the line above them.
                        let mut r = row;
                        let old = loop {
                            if let Some(l) = rows[r].cells.get(pane).and_then(|c| c.line) {
                                break Some(l);
                            }
                            if r == 0 {
                                break None;
                            }
                            r -= 1;
                        };
                        match old {
                            Some(o) => editor.buffer_line(o).unwrap_or(editor.line()).min(last),
                            None => 0,
                        }
                    };
                    let body = editor.body(text_buf, line);
                    let display = Display::new(body, tab_w);
                    let shown = &display.text[..display.byte_at_column(MAX_COLS)];
                    let galley = ui.fonts(|f| {
                        f.layout_no_wrap(shown.to_owned(), font.clone(), Color32::WHITE)
                    });
                    let column = galley
                        .cursor_from_pos(Vec2::new(pos.x - style.left, 0.0))
                        .index;
                    (editor.offset_at(text_buf, line, column), change)
                };
                if !wrap {
                    let area = Rect::from_min_size(origin, Vec2::new(content_w, content_h));
                    let response = ui.interact(area, editor_id, Sense::click_and_drag());
                    if response.hovered() {
                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Text);
                    }
                    let (pressed, shift, pointer) = ui.input(|i| {
                        (
                            i.pointer.primary_pressed(),
                            i.modifiers.shift,
                            i.pointer.latest_pos(),
                        )
                    });
                    if let (true, true, Some(pos)) = (pressed, response.hovered(), pointer) {
                        response.request_focus();
                        let (offset, change) = locate(ui, editor, pos);
                        editor.move_to(offset, shift);
                        editor.last_input = now;
                        out.clicked = Some(change);
                    } else if let (true, Some(pos)) = (response.dragged(), pointer) {
                        let (offset, _) = locate(ui, editor, pos);
                        editor.move_to(offset, true);
                        // Dragging past the top or bottom edge keeps scrolling.
                        let clip = ui.clip_rect();
                        if pos.y < clip.top() {
                            scroll_by = -((clip.top() - pos.y) * 0.3 + 4.0);
                        } else if pos.y > clip.bottom() {
                            scroll_by = (pos.y - clip.bottom()) * 0.3 + 4.0;
                        }
                        if scroll_by != 0.0 {
                            ui.ctx().request_repaint();
                        }
                    }
                    if response.double_clicked() {
                        let (a, b) = editor.word_range(text_buf, editor.cursor);
                        editor.anchor = a;
                        editor.cursor = b;
                    }
                    if response.triple_clicked() {
                        let (a, b) = editor.line_range(text_buf, editor.cursor);
                        editor.anchor = a;
                        editor.cursor = b;
                    }
                }
                let editor: &Editor = editor;
                let first = tops.partition_point(|t| *t <= view.min.y).saturating_sub(1);
                for index in first..rows.len() {
                    if tops[index] > view.max.y {
                        break;
                    }
                    let row = &rows[index];
                    let Some(cell) = row.cells.get(pane) else {
                        continue;
                    };
                    let rect = Rect::from_min_size(
                        origin + Vec2::new(0.0, tops[index]),
                        Vec2::new(content_w, tops[index + 1] - tops[index]),
                    );
                    let tint = match (comparison.mode, cell.group) {
                        // Groups mode: one colour per variant, so identical panes read as a set.
                        (qiff::diff::CompareMode::Groups, Some(g))
                            if row.change.is_some() && cell.state != CellState::Missing =>
                        {
                            pane_color(g as usize)
                        }
                        _ => state_tint(cell.state),
                    };
                    if cell.state == CellState::Missing {
                        painter.rect_filled(rect, 0.0, tint.gamma_multiply(0.08));
                    } else if cell.state != CellState::Same {
                        painter.rect_filled(rect, 0.0, tint.gamma_multiply(0.14));
                    }
                    // Lines that differ from pane A but are identical here are still part of the change.
                    else if row.change.is_some() {
                        painter.rect_filled(rect, 0.0, AMBER.gamma_multiply(0.05));
                    }
                    let content = cell.text.as_deref().unwrap_or("");
                    if !query.is_empty() && content.to_lowercase().contains(&query) {
                        painter.rect_filled(rect, 0.0, AMBER.gamma_multiply(0.30));
                    }
                    if row.change.is_some() && row.change == selected {
                        painter.rect_filled(rect, 0.0, ACCENT.gamma_multiply(0.10));
                        painter.rect_filled(
                            Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())),
                            0.0,
                            pane_color(pane),
                        );
                    }
                    // The comparison numbers lines as they were when it ran; after a structural
                    // edit the editor says which buffer line that is now.
                    let buffer_line = match (wrap, cell.line) {
                        (false, Some(old)) => editor.buffer_line(old),
                        (true, line) => line,
                        _ => None,
                    };
                    if let Some(line) = buffer_line {
                        painter.text(
                            Pos2::new(rect.left() + gutter - 8.0, rect.top() + 3.0),
                            egui::Align2::RIGHT_TOP,
                            (line + 1).to_string(),
                            FontId::monospace(11.0),
                            faint(),
                        );
                        if !wrap {
                            paint_line(
                                &painter,
                                &style,
                                editor,
                                text_buf,
                                line,
                                rect.top(),
                                cell,
                                tint,
                            );
                        }
                    }
                    if wrap && !content.is_empty() {
                        let mut job =
                            line_job(content, &cell.spans, tint, &font, None, egui::Align::TOP);
                        job.wrap.max_width = (width - gutter - 24.0).max(40.0);
                        painter.galley(
                            Pos2::new(rect.left() + gutter, rect.top() + 3.0),
                            painter.layout_job(job),
                            text(),
                        );
                    }
                    if wrap
                        && ui
                            .interact(rect, ui.id().with(("row", index)), Sense::click())
                            .clicked()
                    {
                        out.clicked = Some(row.change);
                    }
                }
                if let (false, Some(map)) = (wrap, &map) {
                    let line = editor.line();
                    let row = row_of_line(map, editor, line);
                    let top = origin.y + row as f32 * line_h;
                    let caret = paint_caret(
                        ui,
                        &painter,
                        &style,
                        editor,
                        text_buf,
                        line,
                        top,
                        caret_blink_on || editor.has_selection(),
                    );
                    if reveal {
                        // Horizontal: keep the caret in view; the vertical position is handled by the caller.
                        let y_range = origin.y + view.min.y..=origin.y + view.max.y;
                        ui.scroll_to_rect(
                            Rect::from_x_y_ranges(
                                caret.center().x - 40.0..=caret.center().x + 60.0,
                                y_range,
                            ),
                            None,
                        );
                    }
                }
                out.chunk = chunk_actions(
                    ui,
                    origin,
                    view,
                    tops,
                    line_h,
                    comparison,
                    pane,
                    panes_total,
                    selected,
                    &labels,
                );
            });
        out.offset = scroll.state.offset.y;
        if let Some(y) = target_offset {
            out.offset = y;
        } else if scroll_by != 0.0 {
            out.offset = (scroll_y + scroll_by).max(0.0);
        }
        out.focused = !wrap && ui.memory(|m| m.has_focus(editor_id));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qiff::diff;

    #[test]
    fn the_line_map_matches_the_rows_and_carries_the_comparison_revision() {
        let c = diff::compare(&["a\nb\n".into(), "a\nX\nY\nb\n".into()], false);
        let map = LineMap::build(&c.rows, 0, c.revision);
        assert_eq!(map.revision, c.revision);
        // Pane A has two lines; the two lines inserted in B show up as filler rows after line 0.
        assert_eq!(map.info.len(), 2);
        assert_eq!(map.info[0].1, 2);
        assert_eq!(map.lead, 0);
    }
}
