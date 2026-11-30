use crate::app::*;
use eframe::egui::{self, Align, Layout, RichText, Sense, Stroke, Vec2};
use qiff::theme::*;

impl QiffApp {
    pub(crate) fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(29.0)
            .frame(
                egui::Frame::new()
                    .fill(rail())
                    .inner_margin(egui::Margin::symmetric(18, 0)),
            )
            .show(ctx, |ui| {
                ui.centered_and_justified(|ui| {
                    ui.horizontal(|ui| {
                        let busy = self.workspace().busy;
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(
                            dot.center(),
                            3.5,
                            if busy { AMBER } else { TEAL },
                        );
                        ui.label(
                            RichText::new(if busy { "Comparing…" } else { "Ready" })
                                .size(11.0)
                                .color(muted()),
                        );
                        ui.separator();
                        let filters = self.workspace().options.active_filters();
                        if !filters.is_empty()
                            && self.workspace().kind() == qiff::model::InputKind::Files
                        {
                            ui.label(
                                RichText::new(format!("Ignoring: {}", filters.join(", ")))
                                    .size(11.0)
                                    .color(ink(AMBER)),
                            )
                            .on_hover_text(
                                "Differences hidden by these options still exist in the files.",
                            );
                            ui.separator();
                        }
                        let unsaved = self.workspace().unsaved();
                        if unsaved > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{unsaved} unsaved pane{} · no autosave, Ctrl+S saves",
                                    if unsaved == 1 { "" } else { "s" }
                                ))
                                .size(11.0)
                                .color(ink(AMBER)),
                            );
                        } else {
                            ui.label(RichText::new("All changes saved").size(11.0).color(muted()));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Label::new(
                                        RichText::new("Keyboard shortcuts")
                                            .size(11.0)
                                            .color(muted()),
                                    )
                                    .sense(Sense::click()),
                                )
                                .clicked()
                            {
                                self.shortcuts = true;
                            }
                            ui.label(
                                RichText::new(concat!("qiff ", env!("CARGO_PKG_VERSION")))
                                    .size(11.0)
                                    .color(muted()),
                            );
                        });
                    });
                });
            });
        if let Some((message, _)) = self.message.clone() {
            egui::Area::new(egui::Id::new("toast"))
                .anchor(egui::Align2::CENTER_BOTTOM, Vec2::new(0.0, -45.0))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(raised())
                        .stroke(Stroke::new(1.0_f32, border()))
                        .corner_radius(9.0)
                        .inner_margin(egui::Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            ui.label(RichText::new(message).size(12.0).color(text()));
                        });
                });
        }
    }
}
