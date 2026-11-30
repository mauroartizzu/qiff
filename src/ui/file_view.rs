use crate::app::*;
use eframe::egui::{
    self, Align, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};
use qiff::{
    model::{InputKind, View},
    theme::{self, *},
};

use super::pane::*;
impl QiffApp {
    pub(crate) fn compare_screen(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(bg())
                    .inner_margin(egui::Margin::symmetric(10, 6)),
            )
            .show(ctx, |ui| {
                self.header_row(ui);
                self.comparison_toolbar(ui);
                ui.add_space(4.0);
                match self.workspace().kind() {
                    InputKind::Files => self.file_workspace(ui),
                    InputKind::Folders => self.folder_workspace(ui),
                }
            });
    }

    pub(crate) fn file_workspace(&mut self, ui: &mut egui::Ui) {
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let n = self.workspace().pane_count().max(1);
        let gap = 6.0;
        let side = if area.width() > 1300.0 { 220.0 } else { 0.0 };
        let map = if self.workspace().show_map { 18.0 } else { 0.0 };
        let extras = [side, map].iter().filter(|w| **w > 0.0).count() as f32;
        let pane_w =
            ((area.width() - side - map - gap * (n as f32 - 1.0 + extras)) / n as f32).max(120.0);
        let pane_rect = |i: usize| {
            Rect::from_min_size(
                Pos2::new(area.left() + i as f32 * (pane_w + gap), area.top()),
                Vec2::new(pane_w, area.height()),
            )
        };
        let header_h = 30.0;
        let body_h = area.height() - header_h;

        // Row geometry shared by every pane so lines stay aligned and scrolling stays in sync.
        let font = FontId::monospace(12.5);
        let (line_h, char_w) = ui.fonts(|f| {
            (
                (f.row_height(&font) + 5.0).round(),
                f.layout_no_wrap("0".repeat(100), font.clone(), Color32::WHITE)
                    .size()
                    .x
                    / 100.0,
            )
        });
        let View::Files { comparison, .. } = &self.workspace().view else {
            return;
        };
        let max_line = comparison
            .rows
            .iter()
            .flat_map(|r| r.cells.iter().filter_map(|c| c.line))
            .max()
            .unwrap_or(0)
            + 1;
        let gutter = max_line.to_string().len().max(3) as f32 * char_w + 16.0;
        let tops: Vec<f32> = if self.wrap {
            // ponytail: wrap lays out every row each frame (egui caches galleys); fine to ~50k rows, prefix-sum cache if larger files matter.
            let wrap_w = (pane_w - gutter - 24.0).max(40.0);
            let mut y = 0.0;
            let mut tops = vec![0.0];
            for row in &comparison.rows {
                let h = row
                    .cells
                    .iter()
                    .filter_map(|c| c.text.as_ref())
                    .map(|t| {
                        ui.fonts(|f| {
                            f.layout(t.clone(), font.clone(), Color32::WHITE, wrap_w)
                                .rect
                                .height()
                        })
                    })
                    .fold(0.0, f32::max);
                y += (h + 5.0).max(line_h);
                tops.push(y);
            }
            tops
        } else {
            (0..=comparison.rows.len())
                .map(|i| i as f32 * line_h)
                .collect()
        };
        let total_h = *tops.last().unwrap_or(&0.0);

        let scroll_key = egui::Id::new(("qiff-scroll", self.workspace().id));
        let mut scroll_y: f32 = ui.data(|d| d.get_temp(scroll_key)).unwrap_or(0.0);
        if self.workspace().scroll_to_change {
            if let Some(row) = self
                .workspace()
                .selected_change
                .and_then(|c| comparison.changes.get(c))
                .map(|c| c.row)
            {
                scroll_y = (tops[row] - body_h * 0.3).max(0.0);
            }
            self.workspace_mut().scroll_to_change = false;
        }

        let mut new_scroll = None;
        let mut clicked = None;
        let mut take = None;
        let mut save_pane = None;
        let mut chunk = None;
        let mut edited_any = false;
        let mut edited_panes = Vec::new();
        for pane in 0..n {
            let rect = pane_rect(pane);
            let focused = self.workspace().focused_pane == pane;
            ui.painter().rect(
                rect,
                8.0,
                bg(),
                Stroke::new(
                    1.0_f32,
                    if focused {
                        pane_color(pane).gamma_multiply(0.7)
                    } else {
                        border()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), header_h));
            ui.painter().rect_filled(
                header.shrink(1.0),
                egui::CornerRadius {
                    nw: 7,
                    ne: 7,
                    sw: 0,
                    se: 0,
                },
                if focused { raised() } else { surface() },
            );
            let (label, path, modified, labels) = {
                let View::Files { panes, .. } = &self.workspace().view else {
                    return;
                };
                let p = &panes[pane];
                (
                    if p.read_only {
                        format!("{} (read-only)", p.label)
                    } else {
                        p.label.clone()
                    },
                    p.path.as_ref().map(|p| p.display().to_string()),
                    p.modified() && p.path.is_some(),
                    panes.iter().map(|p| p.label.clone()).collect::<Vec<_>>(),
                )
            };
            let on_disk = path.is_some();
            // Right to left: buttons and save state claim their space first, the name truncates into the rest.
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(header.shrink2(Vec2::new(6.0, 4.0)))
                    .layout(Layout::right_to_left(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    theme::compact(ui);
                    let has_change = self.workspace().selected_change.is_some();
                    ui.add_enabled_ui(has_change, |ui| {
                        ui.menu_button("Take…", |ui| {
                            ui.label(
                                RichText::new("Replace the selected change here with:")
                                    .size(11.0)
                                    .color(muted()),
                            );
                            for (source, source_label) in labels.iter().enumerate() {
                                if source == pane {
                                    continue;
                                }
                                if ui
                                    .button(
                                        RichText::new(source_label).color(ink(pane_color(source))),
                                    )
                                    .clicked()
                                {
                                    take = Some((source, pane));
                                    ui.close();
                                }
                            }
                        })
                        .response
                        .on_hover_text(
                            "Copy the selected change from any other pane into this one",
                        );
                    });
                    // qiff never autosaves: say plainly whether this pane matches its file.
                    if modified {
                        if ui
                            .add(theme::primary("Save").min_size(Vec2::new(0.0, 20.0)))
                            .on_hover_text("Write this pane to its file - Ctrl+S")
                            .clicked()
                        {
                            save_pane = Some(pane);
                        }
                        ui.label(
                            RichText::new("● Unsaved")
                                .size(10.5)
                                .strong()
                                .color(ink(AMBER)),
                        )
                        .on_hover_text(
                            "Edited in qiff, not written to disk yet. qiff does not autosave.",
                        );
                    } else if on_disk {
                        ui.label(RichText::new("Saved").size(10.0).color(faint()))
                            .on_hover_text("Matches the file on disk");
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = ui.add(
                            egui::Label::new(
                                RichText::new(&label)
                                    .size(12.0)
                                    .strong()
                                    .color(ink(pane_color(pane))),
                            )
                            .sense(Sense::click())
                            .truncate(),
                        );
                        if name
                            .on_hover_text(path.unwrap_or_else(|| label.clone()))
                            .clicked()
                        {
                            self.workspace_mut().focused_pane = pane;
                        }
                    });
                },
            );
            let body = Rect::from_min_max(
                Pos2::new(rect.left() + 1.0, header.bottom()),
                rect.max - Vec2::splat(1.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(body)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    let out = self.pane_body(ui, pane, n, &tops, line_h, gutter, char_w, scroll_y);
                    if (out.offset - scroll_y).abs() > 0.5 && new_scroll.is_none() {
                        new_scroll = Some(out.offset);
                    }
                    if let Some(change) = out.clicked {
                        clicked = Some((pane, change));
                    }
                    if out.focused {
                        clicked.get_or_insert((pane, None));
                        self.editor_focused = true;
                    }
                    edited_any |= out.edited;
                    if out.edited {
                        edited_panes.push(pane);
                    }
                    if out.chunk.is_some() {
                        chunk = out.chunk;
                    }
                },
            );
        }
        let mut x = area.left() + n as f32 * (pane_w + gap);
        if map > 0.0 {
            let map_rect =
                Rect::from_min_size(Pos2::new(x, area.top() + header_h), Vec2::new(map, body_h));
            if let Some(y) = self.overview_map(ui, map_rect, &tops, scroll_y, body_h) {
                new_scroll = Some(y);
            }
            x += map + gap;
        }
        if side > 0.0 {
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(Rect::from_min_size(
                    Pos2::new(x, area.top()),
                    Vec2::new(side, area.height()),
                )),
                |ui| self.change_list(ui),
            );
        }
        if let Some(y) = new_scroll {
            ui.data_mut(|d| {
                d.insert_temp(scroll_key, y.clamp(0.0, (total_h - body_h + 40.0).max(0.0)))
            });
            ui.ctx().request_repaint();
        }
        if let Some((pane, change)) = clicked {
            let workspace = self.workspace_mut();
            workspace.focused_pane = pane;
            if change.is_some() {
                workspace.selected_change = change;
            }
        }
        if edited_any {
            let now = ui.input(|i| i.time);
            let workspace = self.workspace_mut();
            workspace.last_activity = now.max(0.001);
            for pane in edited_panes {
                workspace.typed(pane, now);
            }
        }
        match chunk {
            Some(Chunk::Copy { change, from, to }) => {
                self.workspace_mut().selected_change = Some(change);
                self.workspace_mut().focused_pane = to;
                self.replace(from, to);
            }
            Some(Chunk::Drop { change, pane }) => self.drop_block(change, pane),
            None => {}
        }
        if let Some(pane) = save_pane {
            self.workspace_mut().focused_pane = pane;
            let ctx = ui.ctx().clone();
            self.action(Action::Save, &ctx);
        }
        if let Some((source, destination)) = take {
            self.workspace_mut().focused_pane = destination;
            self.replace(source, destination);
        }
    }
}
