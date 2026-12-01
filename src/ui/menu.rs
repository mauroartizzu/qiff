use crate::app::*;
use eframe::egui::{self, Button, Context};
use qiff::{diff::CompareMode, model::InputKind};

/// "Cmd" on macOS, "Ctrl" elsewhere, matching `Modifiers::COMMAND`.
fn cmd(rest: &str) -> String {
    format!(
        "{}{rest}",
        if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl+"
        }
    )
}

impl QiffApp {
    /// Every command with its shortcut (plan 5.2). Commands unavailable for the current view are disabled.
    pub(crate) fn menu_bar(&mut self, ctx: &Context) {
        let files = self.workspace().kind() == InputKind::Files;
        let panes = self.workspace().pane_count();
        let mut act: Option<Action> = None;
        let mut mode: Option<CompareMode> = None;
        let mut zoom: Option<i8> = None;
        let (mut quit, mut find, mut prefs, mut keys, mut leave) =
            (false, false, false, false, false);
        let item = |ui: &mut egui::Ui, label: &str, short: String, enabled: bool| -> bool {
            let clicked = ui
                .add_enabled(enabled, Button::new(label).shortcut_text(short))
                .clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        egui::TopBottomPanel::top("menu_bar")
            .frame(
                egui::Frame::new()
                    .fill(qiff::theme::rail())
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show(ctx, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button("File", |ui| {
                        if item(ui, "New comparison", cmd("N"), true) {
                            act = Some(Action::NewComparison);
                        }
                        ui.separator();
                        if item(ui, "Save", cmd("S"), files) {
                            act = Some(Action::Save);
                        }
                        if item(ui, "Save as…", cmd("⇧S"), files) {
                            act = Some(Action::SaveAs);
                        }
                        if item(ui, "Save all", String::new(), files) {
                            act = Some(Action::SaveAll);
                        }
                        ui.separator();
                        if item(ui, "Reload", cmd("R"), true) {
                            act = Some(Action::Reload);
                        }
                        if item(ui, "Close tab", cmd("W"), true) {
                            act = Some(Action::Close);
                        }
                        ui.separator();
                        if item(ui, "Quit", String::new(), true) {
                            quit = true;
                        }
                    });
                    ui.menu_button("Edit", |ui| {
                        if item(ui, "Undo", cmd("Z"), files) {
                            act = Some(Action::Undo);
                        }
                        if item(ui, "Redo", cmd("⇧Z"), files) {
                            act = Some(Action::Redo);
                        }
                        ui.separator();
                        if item(ui, "Find…", cmd("F"), true) {
                            find = true;
                        }
                    });
                    ui.menu_button("View", |ui| {
                        if item(ui, "Toggle change overview", "F9".into(), files) {
                            act = Some(Action::ToggleMap);
                        }
                        if item(ui, "Zoom in", cmd("+"), true) {
                            zoom = Some(1);
                        }
                        if item(ui, "Zoom out", cmd("−"), true) {
                            zoom = Some(-1);
                        }
                        if item(ui, "Actual size", cmd("0"), true) {
                            zoom = Some(0);
                        }
                        ui.separator();
                        if item(ui, "Preferences…", String::new(), true) {
                            prefs = true;
                        }
                    });
                    ui.menu_button("Compare", |ui| {
                        if item(ui, "Next change", "Alt+↓".into(), files) {
                            act = Some(Action::Next);
                        }
                        if item(ui, "Previous change", "Alt+↑".into(), files) {
                            act = Some(Action::Previous);
                        }
                        ui.separator();
                        for i in 0..panes.min(4) {
                            let name = format!("Reference: {}", (b'A' + i as u8) as char);
                            if item(ui, &name, format!("Alt+⇧{}", i + 1), files) {
                                mode = Some(CompareMode::Reference(i));
                            }
                        }
                        if item(
                            ui,
                            "Chain (each with the next)",
                            "Alt+⇧0".into(),
                            files && panes > 2,
                        ) {
                            mode = Some(CompareMode::Chain);
                        }
                        if item(ui, "Groups", "Alt+⇧G".into(), files && panes > 2) {
                            mode = Some(CompareMode::Groups);
                        }
                        if item(ui, "Leave pair view", "Esc".into(), files) {
                            leave = true;
                        }
                    });
                    ui.menu_button("Window", |ui| {
                        if item(ui, "Next pane", "Alt+PgDn".into(), files) {
                            act = Some(Action::NextPane);
                        }
                        if item(ui, "Previous pane", "Alt+PgUp".into(), files) {
                            act = Some(Action::PrevPane);
                        }
                    });
                    ui.menu_button("Help", |ui| {
                        if item(ui, "Keyboard shortcuts", String::new(), true) {
                            keys = true;
                        }
                    });
                });
            });
        if let Some(action) = act {
            self.action(action, ctx);
        }
        if let Some(mode) = mode {
            self.set_mode(mode);
        }
        if let Some(step) = zoom {
            self.zoom(ctx, step);
        }
        if leave {
            self.leave_pair();
        }
        if find {
            self.find_open = true;
        }
        if prefs {
            self.preferences = true;
        }
        if keys {
            self.shortcuts = true;
        }
        if quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
