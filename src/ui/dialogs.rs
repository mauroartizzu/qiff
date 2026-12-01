use crate::app::*;
use eframe::egui::{self, Align, Layout, RichText, Vec2};
use qiff::{
    model::InputKind,
    theme::{self, *},
};

impl QiffApp {
    pub(crate) fn dialogs(&mut self, ctx: &egui::Context) {
        if self.preferences {
            let mut open = true;
            let before = self.prefs.clone();
            let mut reset = false;
            egui::Window::new("Preferences").collapsible(false).resizable(false).open(&mut open).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                ui.set_min_width(390.0);
                ui.label(RichText::new("Make the workspace comfortable. Saved for your user account.").size(13.0).color(muted()));
                ui.add_space(14.0);
                egui::ComboBox::from_label("Theme").selected_text(self.prefs.theme.label()).show_ui(ui, |ui| {
                    for theme in qiff::prefs::Theme::ALL {
                        ui.selectable_value(&mut self.prefs.theme, theme, theme.label());
                    }
                });
                let (lo, hi) = qiff::prefs::SCALE_RANGE;
                ui.add(egui::Slider::new(&mut self.prefs.ui_scale, lo..=hi).text("Interface zoom (Ctrl +/−/0)"));
                let (lo, hi) = qiff::prefs::FONT_RANGE;
                ui.add(egui::Slider::new(&mut self.prefs.font_size, lo..=hi).text("Text size in panes"));
                ui.checkbox(&mut self.wrap, "Wrap long text lines");
                self.prefs.wrap = self.wrap;
                let mut map = self.workspace().show_map;
                if ui.checkbox(&mut map, "Show change overview").changed() { self.workspace_mut().show_map = map; }
                ui.add_space(10.0);
                if ui.add(theme::button("Reset to defaults")).clicked() { reset = true; }
                ui.add_space(6.0);
                ui.label(RichText::new("Changes are calculated on a background worker. Text files up to 16 MB are supported; binary files and symbolic links are skipped safely.").size(11.0).color(muted()));
            });
            if reset {
                self.prefs = qiff::prefs::Prefs::default();
                self.wrap = false;
            }
            self.preferences = open;
            if self.prefs != before {
                self.apply_prefs(ctx);
            }
        }
        if let Some(pending) = self.pending {
            let (what, verb) = match pending {
                Pending::Close(id) => (
                    self.workspaces
                        .iter()
                        .find(|w| w.id == id)
                        .map_or(String::new(), |w| w.title.clone()),
                    "closing",
                ),
                Pending::Reload(id) => (
                    self.workspaces
                        .iter()
                        .find(|w| w.id == id)
                        .map_or(String::new(), |w| w.title.clone()),
                    "reloading",
                ),
                Pending::Quit => (String::new(), "quitting"),
            };
            let headline = match pending {
                Pending::Quit => match self.workspaces.iter().map(|w| w.unsaved()).sum::<usize>() {
                    1 => "1 pane has unsaved changes.".to_owned(),
                    n => format!("{n} panes have unsaved changes."),
                },
                _ => format!("“{what}” has unsaved changes."),
            };
            let mut answer = None;
            egui::Window::new("Unsaved changes")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_min_width(380.0);
                    ui.label(RichText::new(headline).size(13.0).color(text()));
                    ui.label(
                        RichText::new(format!("Save them before {verb}?"))
                            .size(12.0)
                            .color(muted()),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::primary("Save")).clicked() {
                            answer = Some(Some(true));
                        }
                        if ui.add(theme::button("Don't save")).clicked() {
                            answer = Some(Some(false));
                        }
                        if ui.add(theme::button("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            answer = Some(None);
                        }
                    });
                });
            match answer {
                Some(Some(save)) => self.resolve_pending(save, ctx),
                Some(None) => self.pending = None,
                None => {}
            }
        }
        if let Some(conflict) = self.conflict.clone() {
            let mut answer = None;
            egui::Window::new("File changed on disk")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    ui.set_min_width(380.0);
                    ui.label(RichText::new(&conflict.message).size(13.0).color(text()));
                    ui.label(
                        RichText::new(
                            "Overwriting replaces what is on disk with this pane's text.",
                        )
                        .size(12.0)
                        .color(muted()),
                    );
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::button("Overwrite")).clicked() {
                            answer = Some(true);
                        }
                        if ui.add(theme::primary("Cancel")).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            answer = Some(false);
                        }
                    });
                });
            match answer {
                Some(true) => self.overwrite_conflict(),
                Some(false) => self.conflict = None,
                None => {}
            }
        }
        if self.find_open {
            egui::Window::new("Find in this comparison")
                .collapsible(false)
                .resizable(false)
                .default_width(420.0)
                .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 115.0))
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if self.workspace().kind() == InputKind::Folders {
                            self.find_text = self.workspace().query.clone();
                        }
                        let hint = if self.workspace().kind() == InputKind::Folders {
                            "Find files… e.g. *.rs, src/*test*"
                        } else {
                            "Find text…"
                        };
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.find_text)
                                .hint_text(hint)
                                .desired_width(270.0),
                        );
                        if response.changed() && self.find_text.trim().eq_ignore_ascii_case("qiff")
                        {
                            self.find_text.clear();
                            let on = theme::toggle_d1ff();
                            self.toast(if on {
                                "d1ff mode: 00d1ff · d1ff00 · 1ff00d · ff00d1"
                            } else {
                                "Back to the feathers"
                            });
                        }
                        if response.changed() && self.workspace().kind() == InputKind::Folders {
                            self.workspace_mut().query = self.find_text.clone();
                        }
                        response.request_focus();
                        if ui.button("Close").clicked() {
                            self.find_open = false;
                            self.find_text.clear();
                            self.workspace_mut().query.clear();
                        }
                    });
                    ui.add_space(5.0);
                    ui.label(
                        RichText::new(if self.workspace().kind() == InputKind::Folders {
                            "Lists matching files and folders. * matches anything, ? one character."
                        } else {
                            "Matching lines are highlighted. F3 and Shift+F3 move between changes."
                        })
                        .size(10.0)
                        .color(muted()),
                    );
                });
        }
        if self.shortcuts {
            let mut open = true;
            egui::Window::new("Keyboard shortcuts")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_width(410.0);
                    for (key, description) in [
                        ("Alt + Up / Down", "Previous / next difference"),
                        ("Alt + Left / Right", "Copy change to adjacent pane"),
                        ("Alt + PgUp / PgDn", "Previous / next pane"),
                        ("Ctrl + S", "Save focused pane"),
                        ("Ctrl + Shift + S", "Save focused pane as"),
                        ("Ctrl + N", "New comparison"),
                        ("Ctrl + R or F5", "Reload from disk"),
                        ("Ctrl + F", "Find text"),
                        ("F9", "Show or hide overview map"),
                        ("Ctrl + W", "Close workspace"),
                        ("Ctrl + Z", "Undo (block actions and typing)"),
                        ("Ctrl + Shift + Z / Ctrl + Y", "Redo"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(key).monospace().color(ink(ACCENT)));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(description);
                            });
                        });
                        ui.add_space(5.0);
                    }
                });
            self.shortcuts = open;
        }
        if self.screenshot && self.captured {
            for event in &ctx.input(|i| i.raw.events.clone()) {
                if let egui::Event::Screenshot { image, .. } = event {
                    if let Ok(path) = std::env::var("QIFF_SCREENSHOT_TO") {
                        match image::save_buffer(
                            &path,
                            image.as_raw(),
                            image.width() as u32,
                            image.height() as u32,
                            image::ColorType::Rgba8,
                        ) {
                            Ok(()) => {
                                eprintln!("Qiff screenshot saved to {path}");
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(error) => {
                                eprintln!("Qiff couldn't save screenshot: {error}");
                                std::process::exit(1);
                            }
                        }
                    }
                }
            }
        }
    }
}
