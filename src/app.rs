use eframe::egui::{self};

mod actions;
mod shortcuts;
mod state;

pub use state::QiffApp;
pub(crate) use state::{Action, ChangeRow, Nav, Pending};

impl eframe::App for QiffApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames += 1;
        self.receive_results();
        // Window close with unsaved edits: cancel it and ask.
        if ctx.input(|i| i.viewport().close_requested())
            && !self.quit_confirmed
            && self.workspaces.iter().any(|w| w.unsaved() > 0)
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }
        // Re-diff shortly after typing stops in an edited pane.
        let (activity, now) = (self.workspace().last_activity, ctx.input(|i| i.time));
        if activity > 0.0 {
            if now - activity > 0.15 {
                self.workspace_mut().last_activity = 0.0;
                self.workspace_mut().checkpoint();
                self.schedule();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if self.screenshot {
            ctx.request_repaint();
        }
        self.shortcuts(ctx);
        self.rail(ctx);
        self.status_bar(ctx);
        match self.nav {
            Nav::Workspaces => self.new_workspace(ctx),
            Nav::Compare => self.compare_screen(ctx),
            Nav::Saved => self.saved_screen(ctx),
        }
        self.dialogs(ctx);
        if self.screenshot && self.frames >= 120 && !self.captured && !self.workspace().busy {
            self.captured = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        if self.screenshot && self.started.elapsed().as_secs() > 90 {
            eprintln!("Qiff screenshot timed out before the window image was received");
            std::process::exit(1);
        }
        if self.copied.is_some_and(|at| at.elapsed().as_secs() > 2) {
            self.copied = None;
        }
        if self
            .message
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed().as_secs() > 8)
        {
            self.message = None;
        }
    }
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use eframe::egui::{Pos2, Rect, Vec2};
    use qiff::{
        diff::{self, EntryState},
        model::{View, Workspace},
    };
    use std::{path::PathBuf, time::Instant};

    fn frame(app: &mut QiffApp, ctx: &egui::Context, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500.0, 854.0))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            app.shortcuts(ctx);
            app.rail(ctx);
            app.status_bar(ctx);
            app.compare_screen(ctx);
        });
    }

    fn click(app: &mut QiffApp, ctx: &egui::Context, x: f32, y: f32) {
        let pos = Pos2::new(x, y);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(app, ctx, vec![egui::Event::PointerMoved(pos)]);
        frame(app, ctx, vec![button(true)]);
        frame(app, ctx, vec![button(false)]);
        frame(app, ctx, vec![]);
    }

    fn pane_text(app: &QiffApp, pane: usize) -> String {
        let View::Files { panes, .. } = &app.workspace().view else {
            panic!("files")
        };
        panes[pane].text.clone()
    }

    #[test]
    fn closing_tabs_guards_unsaved_edits() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        app.workspaces.push(Workspace::demo(7));
        app.workspaces.push(Workspace::demo(8));
        app.active = 2;
        app.close_workspace(0, false);
        assert_eq!(
            (app.workspaces.len(), app.active, app.workspace().id),
            (2, 1, 8),
            "closing a tab before the active one keeps it active"
        );
        if let View::Files { panes, .. } = &mut app.workspaces[1].view {
            panes[0].path = Some(PathBuf::from("x.txt"));
            panes[0].text.push('!');
        }
        app.close_workspace(1, false);
        assert_eq!(app.workspaces.len(), 2, "unsaved edits block the close");
        assert_eq!(app.pending, Some(Pending::Close(8)), "and ask what to do");
        app.resolve_pending(false, &ctx); // discard
        app.close_workspace(0, false);
        assert_eq!(
            app.workspaces.len(),
            1,
            "closing the last tab leaves a fresh start screen"
        );
        assert!(app.nav == Nav::Workspaces);
    }

    #[test]
    fn block_actions_can_be_undone() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        let original: Vec<String> = (0..4).map(|p| pane_text(&app, p)).collect();
        app.workspace_mut().selected_change = Some(0);
        app.replace(1, 0);
        app.drop_block(0, 3);
        assert_ne!(pane_text(&app, 0), original[0]);
        assert_ne!(pane_text(&app, 3), original[3]);
        app.undo(true);
        assert_eq!(
            pane_text(&app, 3),
            original[3],
            "undo restores the deleted block"
        );
        app.undo(true);
        assert_eq!(pane_text(&app, 0), original[0], "then the copied one");
        assert!(app.workspace().undo.is_empty());
    }

    /// Frame-time probe: `cargo test --release frame_time -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn frame_time() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        let texts: Vec<String> = (0..4)
            .map(|p| {
                (0..20_000)
                    .map(|i| {
                        if i % 50 == p {
                            format!("changed line {i} in {p}\n")
                        } else {
                            format!("let value_{i} = compute({i}, \"some text here\");\n")
                        }
                    })
                    .collect()
            })
            .collect();
        let comparison = diff::compare(&texts, false);
        if let View::Files {
            panes,
            comparison: c,
        } = &mut app.workspace_mut().view
        {
            for (pane, text) in panes.iter_mut().zip(&texts) {
                pane.text = text.clone();
                pane.saved = text.clone();
            }
            *c = comparison;
        }
        app.workspace_mut().busy = false;
        let time = |app: &mut QiffApp, label: &str| {
            for _ in 0..3 {
                let out = ctx.run(Default::default(), |ctx| {
                    app.rail(ctx);
                    app.status_bar(ctx);
                    app.compare_screen(ctx);
                });
                ctx.tessellate(out.shapes, 1.0);
            }
            let start = Instant::now();
            for i in 0..20 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500.0, 900.0))),
                    events: vec![egui::Event::PointerMoved(Pos2::new(
                        400.0,
                        300.0 + i as f32,
                    ))],
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| {
                    app.rail(ctx);
                    app.status_bar(ctx);
                    app.compare_screen(ctx);
                });
                ctx.tessellate(out.shapes, 1.0);
            }
            eprintln!(
                "{label}: {:.2} ms/frame",
                start.elapsed().as_secs_f64() * 1000.0 / 20.0
            );
        };
        time(&mut app, "files 4x20k");
        let entries: Vec<_> = (0..20_000)
            .map(|i| diff::Entry {
                path: PathBuf::new(),
                relative: format!("dir{}/sub{}/file{i}.txt", i / 1000, i / 100),
                directory: false,
                states: vec![
                    if i % 7 == 0 {
                        EntryState::Conflict
                    } else {
                        EntryState::Same
                    };
                    4
                ],
                sizes: vec![None; 4],
            })
            .collect();
        app.workspace_mut().view = View::Folders {
            roots: vec![
                PathBuf::from("a"),
                PathBuf::from("b"),
                PathBuf::from("c"),
                PathBuf::from("d"),
            ],
            entries,
        };
        time(&mut app, "folders 20k");
    }

    /// Drives the real compare screen headlessly: every pane is a live editor, and block actions copy/delete.
    #[test]
    fn panes_are_editable_and_block_actions_work() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let before: Vec<String> = (0..4).map(|p| pane_text(&app, p)).collect();

        // Type into pane C (third column) on its first line.
        click(&mut app, &ctx, 760.0, 128.0);
        frame(&mut app, &ctx, vec![egui::Event::Text("ZZ".into())]);
        assert!(
            pane_text(&app, 2).contains("ZZ"),
            "typing should edit pane C"
        );
        assert_eq!(pane_text(&app, 0), before[0]);
        app.workspace_mut().view = {
            let mut w = Workspace::demo(1);
            std::mem::replace(
                &mut w.view,
                View::Folders {
                    roots: vec![],
                    entries: vec![],
                },
            )
        };
        app.workspace_mut().selected_change = Some(0);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }

        // Change 1 is selected, so its buttons show at the right edge of each pane on row 5.
        let pane_right = |pane: usize| {
            let w = (1500.0 - 74.0 - 20.0 - 220.0 - 18.0 - 6.0 * 5.0) / 4.0;
            74.0 + 10.0 + pane as f32 * (w + 6.0) + w
        };
        let y = 206.0;
        // Pane D: rightmost visible button is "delete" (no pane to the right).
        click(&mut app, &ctx, pane_right(3) - 1.0 - 14.0 - 4.0, y);
        assert!(
            !pane_text(&app, 3).contains("backup_count = 10"),
            "delete should drop D's block:\n{}",
            pane_text(&app, 3)
        );
        // Pane B: leftmost of its three buttons copies the block to pane A.
        click(
            &mut app,
            &ctx,
            pane_right(1) - 1.0 - 14.0 - 4.0 - 2.0 * 23.0,
            y,
        );
        assert!(
            pane_text(&app, 0).contains("backup_count = 5"),
            "copy left should put B's block into A:\n{}",
            pane_text(&app, 0)
        );
        // Ctrl+Z while an editor still has keyboard focus must undo the block action, not go to the editor.
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        assert!(
            ctx.wants_keyboard_input(),
            "an editor keeps focus after clicking a block button"
        );
        frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Z, egui::Modifiers::CTRL)],
        );
        assert!(
            !pane_text(&app, 0).contains("backup_count = 5"),
            "Ctrl+Z undoes the copy into A"
        );
        frame(
            &mut app,
            &ctx,
            vec![key(
                egui::Key::Z,
                egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
            )],
        );
        assert!(
            pane_text(&app, 0).contains("backup_count = 5"),
            "Ctrl+Shift+Z redoes it"
        );
    }
}
