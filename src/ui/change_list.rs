use crate::app::*;
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Stroke, Vec2};
use qiff::theme::*;

impl QiffApp {
    pub(crate) fn change_list(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(surface())
            .stroke(Stroke::new(1.0_f32, border()))
            .corner_radius(8.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.label(RichText::new("Changes").size(12.0).strong().color(text()));
                ui.add_space(4.0);
                let mut selected = None;
                let rows = self.change_rows();
                ui.spacing_mut().item_spacing.y = 0.0;
                egui::ScrollArea::vertical()
                    .id_salt(("qiff-changes", self.workspace().id))
                    .auto_shrink([false, false])
                    .show_rows(ui, 48.0, rows.len(), |ui, range| {
                        for change in &rows[range] {
                            let current = self.workspace().selected_change == Some(change.index);
                            let response = egui::Frame::new()
                                .fill(if current {
                                    raised()
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(6.0)
                                .inner_margin(7.0)
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.set_height(34.0); // fixed row height so show_rows only builds visible entries
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{:02}", change.index + 1))
                                                .size(11.0)
                                                .strong()
                                                .color(if current { ink(ACCENT) } else { muted() }),
                                        );
                                        ui.label(
                                            RichText::new(format!(
                                                "{} line{}",
                                                change.count,
                                                if change.count == 1 { "" } else { "s" }
                                            ))
                                            .size(10.0)
                                            .color(muted()),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                for (index, present) in
                                                    change.panes.iter().enumerate().rev()
                                                {
                                                    let (rect, _) = ui.allocate_exact_size(
                                                        Vec2::splat(9.0),
                                                        Sense::hover(),
                                                    );
                                                    ui.painter().circle_filled(
                                                        rect.center(),
                                                        3.0,
                                                        if *present {
                                                            pane_color(index)
                                                        } else {
                                                            border()
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                    });
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(change.preview.trim())
                                                .monospace()
                                                .size(11.0)
                                                .color(if current { text() } else { muted() }),
                                        )
                                        .truncate(),
                                    );
                                })
                                .response
                                .interact(Sense::click());
                            if response.clicked() {
                                selected = Some(change.index);
                            }
                        }
                    });
                if let Some(index) = selected {
                    self.workspace_mut().selected_change = Some(index);
                    self.workspace_mut().scroll_to_change = true;
                }
            });
    }
}
