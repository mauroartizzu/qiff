use crate::app::*;
use eframe::egui::{self, Align, Color32, Layout, Rect, RichText, Stroke, Vec2};
use qiff::{
    icons::{self, Icon},
    theme::{self, *},
};

impl QiffApp {
    pub(crate) fn rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("rail")
            .exact_width(74.0)
            .frame(egui::Frame::new().fill(rail()))
            .show(ctx, |ui| {
                ui.add_space(21.0);
                ui.vertical_centered(|ui| {
                    qiff::art::add(ui, qiff::art::LOGO, Vec2::splat(44.0));
                });
                ui.add_space(30.0);
                for (nav, glyph, label) in [
                    (Nav::Workspaces, Icon::Plus, "New comparison"),
                    (Nav::Compare, Icon::Compare, "Compare"),
                    (Nav::Saved, Icon::File, "Recent comparisons"),
                ] {
                    let selected = self.nav == nav;
                    let response = ui
                        .vertical_centered(|ui| {
                            let button = egui::Button::new("")
                                .fill(if selected {
                                    raised()
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::new(48.0, 43.0));
                            let r = ui.add(button).on_hover_text(label);
                            icons::paint(
                                ui,
                                glyph,
                                Rect::from_center_size(r.rect.center(), Vec2::splat(22.0)),
                                if selected { ACCENT } else { muted() },
                            );
                            ui.add_space(5.0);
                            ui.label(
                                RichText::new(label.split(' ').next().unwrap())
                                    .size(10.0)
                                    .color(if selected { text() } else { muted() }),
                            );
                            r
                        })
                        .inner;
                    if response.clicked() {
                        self.nav = nav;
                    }
                    ui.add_space(15.0);
                }
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.add_space(17.0);
                    if ui
                        .add(theme::icon("?"))
                        .on_hover_text("Keyboard shortcuts")
                        .clicked()
                    {
                        self.shortcuts = true;
                    }
                    ui.add_space(8.0);
                    if icons::button(ui, Icon::Settings, "Preferences").clicked() {
                        self.preferences = true;
                    }
                });
            });
    }
}
