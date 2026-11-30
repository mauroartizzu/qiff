use eframe::egui::{self};

mod actions;
mod shortcuts;
mod state;

pub use state::QiffApp;
pub(crate) use state::{Action, ChangeRow, Conflict, Nav, Pending};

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
        model::{InputKind, View, Workspace},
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
        assert!(!app.workspace().can_undo());
    }

    /// B20: the change list is rebuilt only when the comparison changes.
    #[test]
    fn change_rows_are_cached_per_comparison() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        let first = app.change_rows();
        assert!(!first.is_empty());
        assert!(
            std::sync::Arc::ptr_eq(&first, &app.change_rows()),
            "same comparison, same rows"
        );
        app.workspace_mut().selected_change = Some(0);
        app.replace(1, 0); // refreshes the comparison
        let second = app.change_rows();
        assert!(
            !std::sync::Arc::ptr_eq(&first, &second),
            "new comparison, new rows"
        );
    }

    /// B18: a file manager's "Open with" can pass a single path; that opens the start screen with it chosen.
    #[test]
    fn a_single_path_opens_the_start_screen_with_it_selected() {
        let ctx = egui::Context::default();
        let file = std::env::temp_dir().join("qiff-single.txt");
        std::fs::write(&file, "x").unwrap();
        let app = QiffApp::new(&ctx, Some(vec![file.clone()]), false);
        assert!(app.nav == Nav::Workspaces);
        assert_eq!(app.draft.paths, vec![file.clone()]);
        assert!(app.draft.kind == InputKind::Files);
        let dir = QiffApp::new(&ctx, Some(vec![std::env::temp_dir()]), false);
        assert!(dir.draft.kind == InputKind::Folders);
        std::fs::remove_file(file).unwrap();
    }

    /// B06: insert a line, then copy a block before the new comparison arrives. The copy used the old
    /// line ranges and edited the wrong line; now it is refused and the comparison refreshed.
    #[test]
    fn block_actions_never_use_ranges_from_an_older_text() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        app.workspace_mut().selected_change = Some(0);
        let before: Vec<String> = (0..4).map(|p| pane_text(&app, p)).collect();
        // Edit pane A without waiting for the background comparison.
        if let View::Files { panes, .. } = &mut app.workspace_mut().view {
            panes[0].text.insert_str(0, "an inserted first line\n");
        }
        let edited = pane_text(&app, 0);
        app.replace(1, 0);
        app.drop_block(0, 3);
        assert_eq!(pane_text(&app, 0), edited, "the copy was refused");
        assert_eq!(pane_text(&app, 3), before[3], "the delete was refused");
        // The refresh made the comparison current, so the same action now works.
        app.workspace_mut().selected_change = Some(0);
        app.replace(1, 0);
        assert_ne!(
            pane_text(&app, 0),
            edited,
            "the action now runs on a current comparison"
        );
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
                groups: vec![None; 4],
                links: vec![None; 4],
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

    /// Drives the real compare screen headlessly without pixel coordinates: block actions go through
    /// `replace`/`drop_block`, undo and redo through real key events (an editor may still have focus).
    #[test]
    fn block_actions_and_undo_shortcuts_work_without_pixel_coordinates() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let before: Vec<String> = (0..4).map(|p| pane_text(&app, p)).collect();
        assert!(!before[3].is_empty() && before[3].contains("backup_count = 10"));
        app.workspace_mut().selected_change = Some(0);
        frame(&mut app, &ctx, vec![]);

        // Delete D's block, then copy B's block into A.
        app.drop_block(0, 3);
        assert!(
            !pane_text(&app, 3).contains("backup_count = 10"),
            "delete drops D's block"
        );
        app.replace(1, 0);
        assert!(
            pane_text(&app, 0).contains("backup_count = 5"),
            "copy puts B's block into A"
        );
        assert_eq!(
            pane_text(&app, 1),
            before[1],
            "the source pane is untouched"
        );

        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        assert_eq!(
            pane_text(&app, 0),
            before[0],
            "Ctrl+Z undoes the copy into A"
        );
        frame(
            &mut app,
            &ctx,
            vec![key(
                egui::Key::Z,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            )],
        );
        assert!(
            pane_text(&app, 0).contains("backup_count = 5"),
            "Ctrl+Shift+Z redoes it"
        );
        frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        let after: Vec<String> = (0..4).map(|p| pane_text(&app, p)).collect();
        assert_eq!(
            after, before,
            "undoing every step restores every pane exactly"
        );
    }
}
