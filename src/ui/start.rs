use crate::app::*;
use eframe::egui::{self, Align, FontId, Layout, RichText, Sense, Stroke, Vec2};
use qiff::{
    icons::{self, Icon},
    model::{InputKind, Workspace},
    theme::{self, *},
};

impl QiffApp {
    pub(crate) fn new_workspace(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg()).inner_margin(egui::Margin::symmetric(42, 25))).show(ctx, |ui| {
            self.top_header(ui);
            ui.add_space(20.0);
            egui::ScrollArea::vertical().id_salt("qiff-new").auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(1060.0));
            ui.vertical(|ui| {
                egui::Frame::new().fill(surface()).stroke(Stroke::new(1.0_f32, border())).corner_radius(18.0).inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() * 0.49).max(320.0));
                            ui.add_space(12.0);
                            ui.label(RichText::new("See every side.").font(FontId::proportional(32.0)).strong().color(text()));
                            ui.add_space(10.0);
                            ui.label(RichText::new("Different files. One clear picture.").size(16.0).color(ink(ACCENT)));
                            ui.add_space(10.0);
                            ui.label(RichText::new("Compare up to four files or folders, find what changed, and move forward with confidence.").size(13.0).color(muted()));
                            ui.add_space(18.0);
                            theme::pill(ui, "LOCAL BY DESIGN", TEAL);
                        });
                        // Same light-purple card as the README: the white parrot and wordmark need it on the light theme.
                        egui::Frame::new().fill(ACCENT).corner_radius(16.0).inner_margin(egui::Margin::symmetric(28, 14)).show(ui, |ui| {
                            qiff::art::add(ui, qiff::art::MASCOT, Vec2::new(150.0, 200.0));
                        });
                    });
                });
                ui.add_space(22.0);
                ui.columns(2, |columns| {
                    for ((kind, icon, title, subtitle, color), ui) in [
                        (InputKind::Files, Icon::Compare, "Compare files", "Two, three or four versions, side by side.", ACCENT),
                        (InputKind::Folders, Icon::Folder, "Compare folders", "Find additions, edits and missing files.", TEAL),
                    ].into_iter().zip(columns.iter_mut()) {
                        let selected = self.draft.kind == kind;
                        let response = egui::Frame::new().fill(if selected { raised() } else { surface() }).stroke(Stroke::new(if selected { 1.5_f32 } else { 1.0_f32 }, if selected { color } else { border() })).corner_radius(12.0).inner_margin(18.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                icons::add(ui, icon, 28.0, color);
                                ui.label(RichText::new(title).size(17.0).strong().color(text()));
                                if selected { ui.with_layout(Layout::right_to_left(Align::Center), |ui| { icons::add(ui, Icon::Check, 18.0, color); }); }
                            });
                            ui.add_space(6.0);
                            ui.label(RichText::new(subtitle).size(12.5).color(muted()));
                        }).response.interact(Sense::click());
                        if response.clicked() { self.draft.kind = kind; self.draft.paths.clear(); }
                    }
                });
                ui.add_space(24.0);
                egui::Frame::new().fill(surface()).stroke(Stroke::new(1.0_f32, border())).corner_radius(12.0).inner_margin(24.0).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Your comparison").size(15.0).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| { ui.label(RichText::new("Up to 4 inputs").size(11.0).color(muted())); });
                    });
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary(match self.draft.kind { InputKind::Files => "Choose files…", InputKind::Folders => "Choose folders…" })).clicked() { self.pick_draft(); }
                        ui.label(RichText::new("Select them together, or start with a pair.").size(12.0).color(muted()));
                    });
                    ui.add_space(12.0);
                    if self.draft.paths.is_empty() {
                        ui.label(RichText::new("Nothing selected yet").size(12.0).color(faint()));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            for (index, path) in self.draft.paths.iter().enumerate() {
                                egui::Frame::new().fill(raised()).corner_radius(7.0).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                                    ui.label(RichText::new(format!("{}  {}", pane_letter(index), path.display())).size(12.0).color(text()));
                                });
                            }
                        });
                    }
                    ui.add_space(22.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(self.draft.paths.len() >= 2, theme::primary("Start comparing")).clicked() { let paths = self.draft.paths.clone(); self.open_paths(paths); self.draft.paths.clear(); }
                        if ui.add(theme::button("Open four-way example")).clicked() {
                            self.workspaces.push(Workspace::demo(self.next_id)); self.next_id += 1; self.active = self.workspaces.len() - 1; self.nav = Nav::Compare;
                        }
                    });
                });
            });
            ui.add_space(20.0);
            ui.label(RichText::new("Your files stay on your computer. No uploads, no accounts.").size(11.0).color(muted()));
            });
        });
    }

    pub(crate) fn saved_screen(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(bg())
                    .inner_margin(egui::Margin::symmetric(42, 25)),
            )
            .show(ctx, |ui| {
                self.top_header(ui);
                ui.add_space(50.0);
                ui.label(RichText::new("Your comparisons").size(24.0).strong());
                ui.add_space(9.0);
                ui.label(
                    RichText::new("Open workspaces from this session.")
                        .size(13.0)
                        .color(muted()),
                );
                ui.add_space(30.0);
                let mut select = None;
                for (index, workspace) in self.workspaces.iter().enumerate() {
                    egui::Frame::new()
                        .fill(surface())
                        .stroke(Stroke::new(1.0_f32, border()))
                        .corner_radius(9.0)
                        .inner_margin(18.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                icons::add(
                                    ui,
                                    if workspace.kind() == InputKind::Files {
                                        Icon::Compare
                                    } else {
                                        Icon::Folder
                                    },
                                    26.0,
                                    ACCENT,
                                );
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&workspace.title).size(14.0).strong());
                                    ui.label(
                                        RichText::new(format!(
                                            "{} inputs · {} differences",
                                            workspace.pane_count(),
                                            workspace.change_count()
                                        ))
                                        .size(11.0)
                                        .color(muted()),
                                    );
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.add(theme::button("Open")).clicked() {
                                        select = Some(index);
                                    }
                                });
                            });
                        });
                    ui.add_space(12.0);
                }
                if let Some(index) = select {
                    self.active = index;
                    self.nav = Nav::Compare;
                }
            });
    }
}
