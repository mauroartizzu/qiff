use crate::app::*;
use eframe::egui::{self, Align, Color32, Layout, RichText, Sense, Vec2};
use qiff::{
    icons::{self, Icon},
    model::{InputKind, View},
    theme::{self, *},
};

impl QiffApp {
    pub(crate) fn top_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            ui.label(RichText::new("qiff").size(23.0).strong().color(text()));
            ui.label(RichText::new("/").size(18.0).color(border()));
            ui.label(
                RichText::new("Comparison workspace")
                    .size(13.0)
                    .color(muted()),
            );
            if self.nav != Nav::Workspaces {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(theme::primary("New comparison")).clicked() {
                        self.nav = Nav::Workspaces;
                    }
                });
            }
        });
    }

    /// Tabs on the left, document actions on the right: one compact row.
    pub(crate) fn header_row(&mut self, ui: &mut egui::Ui) {
        let files = self.workspace().kind() == InputKind::Files;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let (mut select, mut close) = (None, None);
            for (index, workspace) in self.workspaces.iter().enumerate() {
                let selected = index == self.active;
                let tab = egui::Frame::new()
                    .fill(if selected {
                        raised()
                    } else {
                        Color32::TRANSPARENT
                    })
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(9, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            icons::add(
                                ui,
                                if workspace.kind() == InputKind::Files {
                                    Icon::Compare
                                } else {
                                    Icon::Folder
                                },
                                15.0,
                                if selected { ACCENT } else { muted() },
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&workspace.title)
                                        .size(12.0)
                                        .color(if selected { text() } else { muted() }),
                                )
                                .selectable(false)
                                .truncate(),
                            );
                            if workspace.unsaved() > 0 {
                                ui.label(RichText::new("●").size(10.0).color(ink(AMBER)))
                                    .on_hover_text("Unsaved changes");
                            }
                            let (x, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            x
                        })
                        .inner
                    });
                let close_rect = tab.inner;
                let response = tab.response.interact(Sense::click());
                // The tab's own click sense sits on top, so hit-test the × by pointer position.
                let over_close = ui.rect_contains_pointer(close_rect);
                if over_close {
                    ui.painter().rect_filled(close_rect, 4.0, border());
                }
                icons::paint(
                    ui,
                    Icon::Difference,
                    close_rect.shrink(3.0),
                    if over_close { text() } else { muted() },
                );
                let response = if over_close {
                    response.on_hover_text("Close - Ctrl+W")
                } else {
                    response
                };
                if response.clicked() {
                    if over_close {
                        close = Some(index);
                    } else {
                        select = Some(index);
                    }
                }
                if response.middle_clicked() {
                    close = Some(index);
                }
            }
            if let Some(index) = select {
                self.active = index;
            }
            if let Some(index) = close {
                self.close_workspace(index, false);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ctx = ui.ctx().clone();
                if icons::button(ui, Icon::Plus, "New comparison - Ctrl+N").clicked() {
                    self.nav = Nav::Workspaces;
                }
                if icons::button(ui, Icon::Reload, "Reload from disk - F5").clicked() {
                    self.action(Action::Reload, &ctx);
                }
                if files {
                    let can_undo = self.workspace().can_undo();
                    let can_redo = self.workspace().can_redo();
                    if ui
                        .add_enabled(can_redo, theme::button("Redo"))
                        .on_hover_text("Redo - Ctrl+Shift+Z or Ctrl+Y")
                        .clicked()
                    {
                        self.action(Action::Redo, &ctx);
                    }
                    if ui
                        .add_enabled(can_undo, theme::button("Undo"))
                        .on_hover_text("Undo the last block copy, delete or typing - Ctrl+Z")
                        .clicked()
                    {
                        self.action(Action::Undo, &ctx);
                    }
                    if ui
                        .add(theme::button("Save all"))
                        .on_hover_text("Save every modified pane - Ctrl+Shift+S saves as")
                        .clicked()
                    {
                        self.action(Action::SaveAll, &ctx);
                    }
                    if ui
                        .add(theme::primary("Save"))
                        .on_hover_text("Save focused pane - Ctrl+S")
                        .clicked()
                    {
                        self.action(Action::Save, &ctx);
                    }
                }
            });
        });
    }

    pub(crate) fn comparison_toolbar(&mut self, ui: &mut egui::Ui) {
        let (selected, total, kind, busy, inputs) = {
            let w = self.workspace();
            (
                w.selected_change.map(|i| i + 1).unwrap_or(0),
                w.change_count(),
                w.kind(),
                w.busy,
                w.pane_count(),
            )
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let ctx = ui.ctx().clone();
            if icons::button(ui, Icon::Up, "Previous change - Alt+Up").clicked() {
                self.action(Action::Previous, &ctx);
            }
            if icons::button(ui, Icon::Down, "Next change - Alt+Down").clicked() {
                self.action(Action::Next, &ctx);
            }
            let status = if busy {
                "Comparing…".to_owned()
            } else if total == 0 {
                "No differences".to_owned()
            } else if kind == InputKind::Files {
                format!("Change {} of {}", selected.max(1), total)
            } else {
                format!("{total} differing files")
            };
            ui.label(RichText::new(status).size(12.0).color(ink(if total > 0 {
                AMBER
            } else {
                TEAL
            })));
            let items = match &self.workspace().view {
                View::Folders { entries, .. } => format!(" · {} items", entries.len()),
                _ => String::new(),
            };
            ui.label(
                RichText::new(format!("· {inputs} inputs{items}"))
                    .size(11.0)
                    .color(muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(theme::button("Find"))
                    .on_hover_text("Find - Ctrl+F")
                    .clicked()
                {
                    self.find_open = !self.find_open;
                }
                if kind == InputKind::Files {
                    let mut map = self.workspace().show_map;
                    if theme::toggle(ui, &mut map, "Overview")
                        .on_hover_text("Change overview beside the panes - F9")
                        .changed()
                    {
                        self.workspace_mut().show_map = map;
                    }
                    let mut ignore = self.workspace().options.ignore_blank;
                    if theme::toggle(ui, &mut ignore, "Ignore blank lines").changed() {
                        self.workspace_mut().options.ignore_blank = ignore;
                        self.schedule();
                    }
                    let mut ignore_eol = self.workspace().options.ignore_eol;
                    if theme::toggle(ui, &mut ignore_eol, "Ignore line endings")
                        .on_hover_text("Treat LF, CRLF, CR and a missing final newline as equal")
                        .changed()
                    {
                        self.workspace_mut().options.ignore_eol = ignore_eol;
                        self.schedule();
                    }
                    let mut wrap = self.wrap;
                    if theme::toggle(ui, &mut wrap, "Wrap lines")
                        .on_hover_text("Wrapped view is read-only")
                        .changed()
                    {
                        self.wrap = wrap;
                    }
                } else {
                    let mut changes_only = self.workspace().changes_only;
                    if theme::toggle(ui, &mut changes_only, "Changes only")
                        .on_hover_text("Hide identical files and folders")
                        .changed()
                    {
                        self.workspace_mut().changes_only = changes_only;
                    }
                    ui.add_space(6.0);
                    let mut hidden = self.workspace().hidden_dirs.join(", ");
                    let mut rescan = false;
                    ui.menu_button("Hidden folders", |ui| {
                        ui.label(
                            RichText::new("Folders with these names are not scanned (comma separated). Files with these names are still compared.")
                                .size(11.0)
                                .color(muted()),
                        );
                        let edit = ui.add(egui::TextEdit::singleline(&mut hidden).desired_width(260.0));
                        let defaults = qiff::diff::DEFAULT_HIDDEN_DIRS.join(", ");
                        if ui.add(theme::button("Reset to default")).clicked() {
                            hidden = defaults;
                            rescan = true;
                        }
                        if edit.lost_focus() {
                            rescan = true;
                        }
                    });
                    if rescan {
                        let names: Vec<String> = hidden
                            .split(',')
                            .map(|n| n.trim().to_owned())
                            .filter(|n| !n.is_empty())
                            .collect();
                        if names != self.workspace().hidden_dirs {
                            self.workspace_mut().hidden_dirs = names;
                            self.schedule();
                        }
                    }
                    let workspace = self.workspace_mut();
                    if ui
                        .add(theme::button("Collapse all"))
                        .on_hover_text("Fold every folder - Left arrow folds the selected one")
                        .clicked()
                    {
                        if let View::Folders { entries, .. } = &workspace.view {
                            workspace.collapsed = entries
                                .iter()
                                .filter(|e| e.directory)
                                .map(|e| e.relative.clone())
                                .collect();
                        }
                    }
                    if ui
                        .add(theme::button("Expand all"))
                        .on_hover_text("Unfold every folder - Right arrow unfolds the selected one")
                        .clicked()
                    {
                        workspace.collapsed.clear();
                    }
                }
            });
        });
    }
}
