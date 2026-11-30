use crate::app::*;
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use qiff::{
    diff::CellState,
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

/// Width of `text` in the editor font. Plain ASCII is one column per character; anything with tabs
/// or wider glyphs is measured by `measure` (the real layout).
pub(crate) fn text_width(measure: &dyn Fn(&str) -> f32, text: &str, char_w: f32) -> f32 {
    if text.bytes().all(|b| b.is_ascii() && b != b'\t') {
        text.len() as f32 * char_w
    } else {
        measure(text)
    }
}

/// Editor galley cache per pane: (text it was laid out from, style key, galley).
type GalleyCache = std::sync::Arc<(String, u64, std::sync::Arc<egui::Galley>)>;

#[derive(Default)]
pub(crate) struct PaneOut {
    pub(crate) offset: f32,
    pub(crate) clicked: Option<Option<usize>>,
    pub(crate) focused: bool,
    pub(crate) edited: bool,
    pub(crate) chunk: Option<Chunk>,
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
    /// One pane: diff-colored row grid underneath, live editor on top (read-only view when wrapping), chunk actions above both.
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
        let workspace = &mut self.workspaces[self.active];
        let (ws_id, selected, generation, busy) = (
            workspace.id,
            workspace.selected_change,
            workspace.generation,
            workspace.busy,
        );
        let View::Files { panes, comparison } = &mut workspace.view else {
            return PaneOut::default();
        };
        let comparison: &qiff::diff::FileComparison = comparison;
        let revision = comparison.revision;
        let read_only = panes[pane].read_only;
        let labels: Vec<String> = panes.iter().map(|p| p.label.clone()).collect();
        let buffer = &mut panes[pane].text;
        let rows = &comparison.rows;
        let width = ui.available_width();
        // Text width comes from last frame's cached galley; scanning the buffer every frame is O(file size).
        let cache_id = egui::Id::new(("qiff-galley", ws_id, pane));
        let text_w = ui
            .data(|d| d.get_temp::<GalleyCache>(cache_id))
            .map(|c| c.2.size().x)
            .unwrap_or_else(|| buffer.lines().map(str::len).max().unwrap_or(0) as f32 * char_w);
        let content_w = if wrap {
            width
        } else {
            (gutter + 24.0 + text_w).max(width)
        };
        let font = FontId::monospace(12.5);
        let mut out = PaneOut::default();
        let scroll = egui::ScrollArea::both()
            .id_salt(("qiff-pane", ws_id, pane))
            .auto_shrink([false, false])
            .animated(false)
            .vertical_scroll_offset(scroll_y)
            .show_viewport(ui, |ui, view| {
                ui.set_min_size(Vec2::new(content_w, *tops.last().unwrap_or(&0.0)));
                let origin = ui.max_rect().min;
                let painter = ui.painter().clone();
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
                    if !wrap {
                        // Positions come from the laid-out text, so tabs and wide glyphs are right (B23).
                        let measure = |t: &str| {
                            ui.fonts(|f| {
                                f.layout_no_wrap(t.to_owned(), font.clone(), Color32::WHITE)
                                    .size()
                                    .x
                            })
                        };
                        for &(start, end) in &cell.spans {
                            if end > content.len()
                                || !content.is_char_boundary(start)
                                || !content.is_char_boundary(end)
                            {
                                continue;
                            }
                            let x = rect.left()
                                + gutter
                                + text_width(&measure, &content[..start], char_w);
                            let w = text_width(&measure, &content[start..end], char_w);
                            painter.rect_filled(
                                Rect::from_min_size(
                                    Pos2::new(x, rect.top() + 1.0),
                                    Vec2::new(w, line_h - 2.0),
                                ),
                                2.0,
                                tint.gamma_multiply(0.38),
                            );
                        }
                    }
                    if let Some(line) = cell.line {
                        painter.text(
                            Pos2::new(rect.left() + gutter - 8.0, rect.top() + 3.0),
                            egui::Align2::RIGHT_TOP,
                            (line + 1).to_string(),
                            FontId::monospace(11.0),
                            faint(),
                        );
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
                if !wrap {
                    // Per buffer line: its comparison row and how many filler rows follow it, so the editor lines up
                    // with the other panes. Rebuilt only when the comparison changes, not every frame (B20).
                    let map_id = egui::Id::new(("qiff-linemap", ws_id, pane));
                    let map = match ui
                        .data(|d| d.get_temp::<std::sync::Arc<LineMap>>(map_id))
                        .filter(|m| m.revision == revision)
                    {
                        Some(map) => map,
                        None => {
                            let map = std::sync::Arc::new(LineMap::build(rows, pane, revision));
                            ui.data_mut(|d| d.insert_temp(map_id, map.clone()));
                            map
                        }
                    };
                    let (lead, info) = (map.lead, &map.info);
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
                        // Cheap key plus a memcmp of the text: hashing a large buffer every frame was the main cost.
                        let key = {
                            use std::hash::{Hash, Hasher};
                            let mut h = std::collections::hash_map::DefaultHasher::new();
                            (generation, busy, line_h.to_bits(), text().to_array()).hash(&mut h);
                            h.finish()
                        };
                        if let Some(cache) = ui.data(|d| d.get_temp::<GalleyCache>(cache_id)) {
                            if cache.1 == key && cache.0 == buf.as_str() {
                                return cache.2.clone();
                            }
                        }
                        let mut job = egui::text::LayoutJob::default();
                        job.wrap.max_width = f32::INFINITY;
                        let fill0 = info.first().map_or(0, |i| i.1);
                        job.first_row_min_height = line_h * (1 + lead + fill0) as f32;
                        for (line, piece) in buf.as_str().split_inclusive('\n').enumerate() {
                            let (row, fill) = info.get(line).copied().unwrap_or((None, 0));
                            let height = Some(line_h * (1 + fill) as f32);
                            let valign = if line == 0 {
                                egui::Align::BOTTOM
                            } else {
                                egui::Align::TOP
                            };
                            let body = piece.strip_suffix('\n').unwrap_or(piece);
                            let body = body.strip_suffix('\r').unwrap_or(body);
                            let _ = (row, body);
                            let mut sub =
                                line_job(piece, &[], Color32::TRANSPARENT, &font, height, valign);
                            job.sections
                                .extend(sub.sections.drain(..).map(|mut section| {
                                    section.byte_range = section.byte_range.start + job.text.len()
                                        ..section.byte_range.end + job.text.len();
                                    section
                                }));
                            job.text.push_str(piece);
                        }
                        if job.text.is_empty() {
                            job.append(
                                "",
                                0.0,
                                egui::TextFormat {
                                    font_id: font.clone(),
                                    line_height: Some(line_h),
                                    ..Default::default()
                                },
                            );
                        }
                        let galley = ui.fonts(|f| f.layout_job(job));
                        ui.data_mut(|d| {
                            d.insert_temp::<GalleyCache>(
                                cache_id,
                                std::sync::Arc::new((buf.as_str().to_owned(), key, galley.clone())),
                            )
                        });
                        galley
                    };
                    let editor = egui::TextEdit::multiline(buffer)
                        .id_salt(("qiff-editor", ws_id, pane))
                        .font(font.clone())
                        .interactive(!read_only)
                        .frame(false)
                        .lock_focus(true)
                        .desired_width(content_w - gutter - 8.0)
                        .desired_rows(1)
                        .margin(egui::Margin {
                            left: gutter.min(127.0) as i8,
                            right: 8,
                            top: 3,
                            bottom: 0,
                        })
                        .layouter(&mut layouter)
                        .show(ui);
                    out.edited = editor.response.changed();
                    out.focused = editor.response.has_focus();
                    if editor.response.clicked() {
                        if let Some(range) = editor.cursor_range {
                            let line = buffer
                                .chars()
                                .take(range.primary.index)
                                .filter(|c| *c == '\n')
                                .count();
                            out.clicked = Some(
                                info.get(line)
                                    .and_then(|i| i.0)
                                    .and_then(|r| rows[r].change),
                            );
                        }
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
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qiff::diff;

    #[test]
    fn highlight_positions_follow_the_laid_out_text() {
        // B23: tabs and wide glyphs are not one column each.
        let ctx = egui::Context::default();
        let _ = ctx.run(Default::default(), |_| {});
        let font = FontId::monospace(12.5);
        let measure = |t: &str| {
            ctx.fonts(|f| {
                f.layout_no_wrap(t.to_owned(), font.clone(), Color32::WHITE)
                    .size()
                    .x
            })
        };
        let char_w = measure("0");
        assert!((text_width(&measure, "abc", char_w) - 3.0 * char_w).abs() < 0.01);
        let tabbed = text_width(&measure, "\tx", char_w);
        assert!(
            (tabbed - 2.0 * char_w).abs() > 0.5,
            "a tab is measured, not counted as one column ({tabbed} vs {})",
            2.0 * char_w
        );
        assert!((tabbed - measure("\tx")).abs() < 0.01);
        // Anything that is not plain ASCII goes to the real layout (the default fonts have no CJK,
        // so compare against a stand-in measurement rather than a glyph width).
        assert_eq!(text_width(&|_: &str| 123.0, "日本", char_w), 123.0);
        assert_eq!(text_width(&|_: &str| 123.0, "é", char_w), 123.0);
        assert_eq!(text_width(&|_: &str| 123.0, "plain", char_w), 5.0 * char_w);
    }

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
