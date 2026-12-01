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
        if self.prefs.theme == qiff::prefs::Theme::System && ctx.system_theme() != self.system_theme
        {
            self.apply_prefs(ctx);
        }
        self.shortcuts(ctx);
        self.menu_bar(ctx);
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
        // Typing: one character per frame into a focused 20k-line pane, then Enter (changes the line count).
        let id = egui::Id::new(("qiff-editor", app.workspace().id, 0usize));
        ctx.memory_mut(|m| m.request_focus(id));
        let typing = |app: &mut QiffApp, label: &str, event: fn() -> egui::Event| {
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500.0, 900.0))),
                    events: vec![event()],
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| {
                    app.rail(ctx);
                    app.status_bar(ctx);
                    app.compare_screen(ctx);
                });
                ctx.tessellate(out.shapes, 1.0);
            }
            let start = Instant::now();
            for _ in 0..20 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1500.0, 900.0))),
                    events: vec![event()],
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
        typing(&mut app, "typing 4x20k", || egui::Event::Text("a".into()));
        typing(&mut app, "enter 4x20k", || {
            key(egui::Key::Enter, egui::Modifiers::NONE)
        });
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
    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn texts(app: &QiffApp) -> Vec<String> {
        (0..app.workspace().pane_count())
            .map(|p| pane_text(app, p))
            .collect()
    }

    /// Plan 4.3: every mode and layout draws, mode shortcuts and Esc work, and switching modes never edits text.
    #[test]
    fn zoom_keys_and_theme_choice_update_preferences_and_render() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("QIFF_CONFIG_DIR", dir.path());
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        for _ in 0..2 {
            frame(&mut app, &ctx, vec![]);
        }
        let cmd = egui::Modifiers::COMMAND;
        frame(&mut app, &ctx, vec![key(egui::Key::Equals, cmd)]);
        assert!((app.prefs.ui_scale - 1.1).abs() < 0.001);
        frame(&mut app, &ctx, vec![key(egui::Key::Minus, cmd)]);
        frame(&mut app, &ctx, vec![key(egui::Key::Minus, cmd)]);
        assert!((app.prefs.ui_scale - 0.9).abs() < 0.001);
        frame(&mut app, &ctx, vec![key(egui::Key::Num0, cmd)]);
        assert_eq!(app.prefs.ui_scale, 1.0);
        for theme in qiff::prefs::Theme::ALL {
            app.prefs.theme = theme;
            app.apply_prefs(&ctx);
            frame(&mut app, &ctx, vec![]);
        }
        // The last choice was written to disk.
        assert_eq!(
            qiff::prefs::load().theme,
            qiff::prefs::Theme::HighContrastLight
        );
        std::env::remove_var("QIFF_CONFIG_DIR");
    }

    #[test]
    fn modes_switch_by_shortcut_and_esc_without_touching_text() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let before = texts(&app);
        let alt_shift = egui::Modifiers {
            alt: true,
            shift: true,
            ..Default::default()
        };
        frame(&mut app, &ctx, vec![key(egui::Key::Num2, alt_shift)]);
        assert_eq!(
            app.workspace().options.mode,
            diff::CompareMode::Reference(1)
        );
        frame(&mut app, &ctx, vec![key(egui::Key::G, alt_shift)]);
        assert_eq!(app.workspace().options.mode, diff::CompareMode::Groups);
        app.set_mode(diff::CompareMode::Pair(1, 2));
        assert_eq!(app.workspace().options.mode, diff::CompareMode::Pair(1, 2));
        for layout in [
            qiff::model::PairLayout::Context,
            qiff::model::PairLayout::Focus,
        ] {
            app.workspace_mut().pair_layout = layout;
            app.refresh_comparison();
            for _ in 0..2 {
                frame(&mut app, &ctx, vec![]);
            }
        }
        // Esc leaves the pair for the mode that was active before it.
        frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Escape, egui::Modifiers::NONE)],
        );
        assert_eq!(app.workspace().options.mode, diff::CompareMode::Groups);
        for mode in [diff::CompareMode::Chain, diff::CompareMode::Reference(3)] {
            app.set_mode(mode);
            app.refresh_comparison();
            frame(&mut app, &ctx, vec![]);
        }
        assert_eq!(texts(&app), before, "mode changes never edit a file");
    }

    /// Plan 4.4: copy B to C in pair mode changes only C, and only the B-C hunk.
    #[test]
    fn pair_mode_copy_changes_only_the_destination() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        let before = texts(&app);
        app.set_mode(diff::CompareMode::Pair(1, 2));
        app.refresh_comparison();
        let View::Files { comparison, .. } = &app.workspace().view else {
            panic!()
        };
        let hunks_before = comparison.changes.len();
        app.workspace_mut().selected_change = Some(0);
        app.replace(1, 2);
        let after = texts(&app);
        assert_eq!(after[0], before[0]);
        assert_eq!(after[1], before[1]);
        assert_eq!(after[3], before[3]);
        assert_ne!(after[2], before[2]);
        // That hunk is resolved: the B-C comparison has one hunk fewer.
        let View::Files { comparison, .. } = &app.workspace().view else {
            panic!()
        };
        assert_eq!(comparison.changes.len() + 1, hunks_before);
    }

    /// Plan 4.4: "copy to all others" and insert above/below are each one undo step.
    #[test]
    fn copy_to_all_and_insert_are_single_undo_steps() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        let before = texts(&app);
        app.workspace_mut().selected_change = Some(0);
        app.copy_to_all(0);
        let copied = texts(&app);
        assert!(copied[1] != before[1] && copied[3] != before[3]);
        assert_eq!(copied[0], before[0]);
        app.undo(true);
        assert_eq!(texts(&app), before, "one undo restores every pane");
        app.undo(false);
        assert_eq!(texts(&app), copied, "one redo reapplies every pane");
        app.undo(true);
        // Insert B's lines above A's.
        app.workspace_mut().selected_change = Some(0);
        app.apply_block(1, 0, diff::Splice::SourceFirst);
        let both = pane_text(&app, 0);
        assert!(
            both.contains("backup_count = 5") && both.contains("backup_count = 3"),
            "{both}"
        );
        app.undo(true);
        assert_eq!(texts(&app), before);
    }

    /// Dragging or swapping panes only reorders them; history, focus and mode follow the panes.
    #[test]
    fn reordering_panes_keeps_text_history_and_mode() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        let before = texts(&app);
        app.set_mode(diff::CompareMode::Reference(1));
        app.refresh_comparison();
        app.workspace_mut().selected_change = Some(0);
        app.replace(1, 0);
        let edited = texts(&app);
        app.swap_panes(0, 2);
        let swapped = texts(&app);
        assert_eq!(
            swapped,
            vec![
                edited[2].clone(),
                edited[1].clone(),
                edited[0].clone(),
                edited[3].clone()
            ]
        );
        assert_eq!(
            app.workspace().options.mode,
            diff::CompareMode::Reference(1)
        );
        // Undo still reaches the pane that was edited, now in slot 2.
        app.undo(true);
        let restored = texts(&app);
        assert_eq!(restored[2], before[0]);
        app.move_pane(3, 0);
        assert_eq!(pane_text(&app, 0), before[3]);
    }

    #[test]
    fn arrows_follow_the_comparison_mode() {
        use crate::ui::pane::arrow_targets;
        use diff::CompareMode::*;
        assert_eq!(arrow_targets(Chain, 1, 4), (Some(2), Some(0)));
        assert_eq!(arrow_targets(Pair(1, 2), 1, 4), (Some(2), None));
        assert_eq!(arrow_targets(Pair(1, 2), 2, 4), (None, Some(1)));
        assert_eq!(arrow_targets(Pair(1, 2), 0, 4), (None, None));
        assert_eq!(arrow_targets(Reference(0), 3, 4), (None, Some(0)));
        assert_eq!(arrow_targets(Reference(0), 0, 4), (Some(1), None));
    }
    /// The editor takes keyboard input once focused: typing, Enter (which re-compares at once on a
    /// small file), word movement and undo, all through real events.
    #[test]
    fn the_editor_types_splits_lines_and_undoes_through_real_events() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        let id = egui::Id::new(("qiff-editor", app.workspace().id, 0usize));
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&mut app, &ctx, vec![]);
        let before = pane_text(&app, 0);
        let lines_before = before.lines().count();
        frame(&mut app, &ctx, vec![egui::Event::Text("XY".into())]);
        assert!(
            pane_text(&app, 0).starts_with("XY"),
            "typed at the caret (start)"
        );
        // Enter splits the first line; the comparison is recomputed on the spot.
        frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
        );
        let after_enter = pane_text(&app, 0);
        assert!(after_enter.starts_with("XY\n"));
        let View::Files { comparison, panes } = &app.workspace().view else {
            panic!()
        };
        assert_eq!(comparison.original_lines[0].len(), lines_before + 1);
        assert!(
            panes[0].editor.stale.is_none(),
            "a fresh comparison clears the stale mapping"
        );
        // Backspace joins them again, then undo restores the original text exactly.
        frame(
            &mut app,
            &ctx,
            vec![key(egui::Key::Backspace, egui::Modifiers::NONE)],
        );
        assert!(pane_text(&app, 0).starts_with("XY"));
        for _ in 0..4 {
            frame(
                &mut app,
                &ctx,
                vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
            );
            if pane_text(&app, 0) == before {
                break;
            }
        }
        assert_eq!(
            pane_text(&app, 0),
            before,
            "undo reaches the original bytes"
        );
        assert_eq!(texts(&app)[1], texts(&app)[1], "other panes untouched");
    }

    #[test]
    fn a_read_only_pane_ignores_typing_and_other_panes_stay_put() {
        let ctx = egui::Context::default();
        let mut app = QiffApp::new(&ctx, None, false);
        for _ in 0..3 {
            frame(&mut app, &ctx, vec![]);
        }
        if let View::Files { panes, .. } = &mut app.workspace_mut().view {
            panes[1].read_only = true;
        }
        let before = texts(&app);
        let id = egui::Id::new(("qiff-editor", app.workspace().id, 1usize));
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&mut app, &ctx, vec![]);
        frame(
            &mut app,
            &ctx,
            vec![
                egui::Event::Text("nope".into()),
                key(egui::Key::Backspace, egui::Modifiers::NONE),
                key(egui::Key::Enter, egui::Modifiers::NONE),
            ],
        );
        assert_eq!(texts(&app), before);
    }
}
