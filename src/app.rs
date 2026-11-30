use eframe::egui::{
    self, Align, Color32, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Vec2,
};
use qiff::{
    diff::{self, CellState, EntryState},
    model::{self, Computed, InputKind, Job, JobResult, View, Workspace},
    theme::{self, *},
};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Sender},
    time::Instant,
};

#[derive(Clone, Copy, PartialEq)]
enum Nav {
    Workspaces,
    Compare,
    Saved,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    NewComparison,
    Save,
    SaveAll,
    Reload,
    Next,
    Previous,
    ToggleMap,
    SaveAs,
    NextPane,
    PrevPane,
    Close,
    Undo,
    Redo,
}
/// Something that would throw away unsaved edits, waiting for the user's answer.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pending {
    Close(u64),
    Reload(u64),
    Quit,
}
#[derive(Clone)]
struct Draft {
    kind: InputKind,
    paths: Vec<PathBuf>,
}
#[derive(Clone)]
struct ChangeRow {
    index: usize,
    count: usize,
    preview: String,
    panes: Vec<bool>,
}

pub struct QiffApp {
    nav: Nav,
    workspaces: Vec<Workspace>,
    active: usize,
    next_id: u64,
    draft: Draft,
    jobs: Sender<Job>,
    results: std::sync::mpsc::Receiver<JobResult>,

    frames: u32,
    started: Instant,
    captured: bool,
    screenshot: bool,
    preferences: bool,
    shortcuts: bool,
    light: bool,
    wrap: bool,
    find_open: bool,
    find_text: String,
    message: Option<(String, Instant)>,
    copied: Option<Instant>,
    pending: Option<Pending>,
    /// Set once the user chose to quit without saving, so the next close request goes through.
    quit_confirmed: bool,
}

impl QiffApp {
    pub fn new(ctx: &egui::Context, initial: Option<Vec<PathBuf>>, screenshot: bool) -> Self {
        let light = std::env::var_os("QIFF_LIGHT").is_some();
        theme::configure(ctx, light);
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (result_tx, result_rx) = mpsc::channel::<JobResult>();
        let repaint = ctx.clone();
        std::thread::Builder::new()
            .name("qiff-comparison".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let result = match job.kind {
                        model::JobKind::Files(texts) => {
                            Ok(Computed::Files(diff::compare(&texts, job.ignore_blank)))
                        }
                        model::JobKind::Folders(paths) => {
                            diff::compare_directories(&paths, job.ignore_blank)
                                .map(Computed::Folders)
                                .map_err(|e| format!("Couldn't scan this folder: {e}"))
                        }
                    };
                    if result_tx
                        .send(JobResult {
                            id: job.id,
                            generation: job.generation,
                            result,
                        })
                        .is_err()
                    {
                        break;
                    }
                    repaint.request_repaint();
                }
            })
            .expect("comparison worker");
        let mut app = Self {
            nav: Nav::Compare,
            workspaces: vec![Workspace::demo(1)],
            active: 0,
            next_id: 2,
            draft: Draft {
                kind: InputKind::Files,
                paths: Vec::new(),
            },
            jobs: job_tx,
            results: result_rx,
            frames: 0,
            started: Instant::now(),
            captured: false,
            screenshot,
            preferences: false,
            shortcuts: false,
            light,
            wrap: false,
            find_open: false,
            find_text: String::new(),
            message: None,
            copied: None,
            pending: None,
            quit_confirmed: false,
        };
        if let Some(paths) = initial {
            match model::from_paths(1, paths) {
                Ok(workspace) => app.workspaces[0] = workspace,
                Err(e) => app.message = Some((e, Instant::now())),
            }
        }
        app.schedule();
        app
    }

    fn schedule(&mut self) {
        let Some(workspace) = self.workspaces.get_mut(self.active) else {
            return;
        };
        workspace.schedule(&self.jobs);
    }

    fn receive_results(&mut self) {
        while let Ok(result) = self.results.try_recv() {
            if let Some(workspace) = self
                .workspaces
                .iter_mut()
                .find(|w| w.id == result.id && w.generation == result.generation)
            {
                workspace.busy = false;
                match result.result {
                    Ok(Computed::Files(comparison)) => {
                        if let View::Files {
                            comparison: old, ..
                        } = &mut workspace.view
                        {
                            if workspace
                                .selected_change
                                .is_some_and(|c| c >= comparison.changes.len())
                            {
                                workspace.selected_change = comparison.changes.len().checked_sub(1);
                            }
                            *old = comparison;
                        }
                    }
                    Ok(Computed::Folders(entries)) => {
                        if let View::Folders { entries: old, .. } = &mut workspace.view {
                            // First scan: start with every folder folded so four big trees stay navigable.
                            if old.is_empty() {
                                workspace.collapsed = entries
                                    .iter()
                                    .filter(|e| e.directory)
                                    .map(|e| e.relative.clone())
                                    .collect();
                            }
                            *old = entries;
                        }
                    }
                    Err(error) => workspace.error = Some(error),
                }
            }
        }
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }
    fn workspace(&self) -> &Workspace {
        &self.workspaces[self.active]
    }
    fn workspace_mut(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active]
    }

    fn open_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.len() < 2 {
            self.toast("Choose two, three or four inputs to compare.");
            return;
        }
        match model::from_paths(self.next_id, paths) {
            Ok(workspace) => {
                let id = self.next_id;
                self.next_id += 1;
                self.workspaces.push(workspace);
                self.active = self.workspaces.len() - 1;
                self.nav = Nav::Compare;
                self.schedule();
                self.toast(format!("Comparison {} is ready", id));
            }
            Err(e) => self.toast(e),
        }
    }

    fn pick_draft(&mut self) {
        let paths = match self.draft.kind {
            InputKind::Files => rfd::FileDialog::new().pick_files(),
            InputKind::Folders => rfd::FileDialog::new().pick_folders(),
        };
        if let Some(paths) = paths {
            self.draft.paths = paths.into_iter().take(4).collect();
        }
    }

    fn action(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::NewComparison => self.nav = Nav::Workspaces,
            Action::Save => {
                let focused = self.workspace().focused_pane;
                let result = match &mut self.workspace_mut().view {
                    View::Files { panes, .. } => model::save_pane(&mut panes[focused]),
                    _ => Err("Folder comparisons have no edited file to save here.".into()),
                };
                self.handle_save_result(result);
            }
            Action::SaveAll => {
                let result = match &mut self.workspace_mut().view {
                    View::Files { panes, .. } => panes.iter_mut().try_for_each(model::save_pane),
                    _ => Ok(()),
                };
                self.handle_save_result(result);
            }
            Action::Reload => {
                if self.workspace().unsaved() > 0 {
                    self.pending = Some(Pending::Reload(self.workspace().id));
                    return;
                }
                let paths = self.workspace().paths();
                if paths.len() == self.workspace().pane_count() {
                    match model::from_paths(self.workspace().id, paths) {
                        Ok(mut workspace) => {
                            workspace.show_map = self.workspace().show_map;
                            self.workspaces[self.active] = workspace;
                            self.schedule();
                            self.toast("Reloaded from disk");
                        }
                        Err(e) => self.toast(e),
                    }
                } else {
                    self.toast("The example has no files on disk. Open a comparison to reload.");
                }
            }
            Action::Next => self.navigate(1),
            Action::Previous => self.navigate(-1),
            Action::ToggleMap => {
                let value = !self.workspace().show_map;
                self.workspace_mut().show_map = value;
            }
            Action::SaveAs => {
                if let Some(path) = rfd::FileDialog::new().set_title("Save pane as").save_file() {
                    let focused = self.workspace().focused_pane;
                    let result = if let View::Files { panes, .. } = &mut self.workspace_mut().view {
                        panes[focused].path = Some(path);
                        model::save_pane(&mut panes[focused])
                    } else {
                        Ok(())
                    };
                    self.handle_save_result(result);
                }
            }
            Action::NextPane => {
                let n = self.workspace().pane_count();
                let current = self.workspace().focused_pane;
                self.workspace_mut().focused_pane = (current + 1) % n;
            }
            Action::PrevPane => {
                let n = self.workspace().pane_count();
                let current = self.workspace().focused_pane;
                self.workspace_mut().focused_pane = (current + n - 1) % n;
            }
            Action::Close => {
                let _ = ctx;
                self.close_workspace(self.active, false);
            }
            Action::Undo => self.undo(true),
            Action::Redo => self.undo(false),
        }
    }

    /// Close a tab; with unsaved edits (and no `force`) ask first. Closing the last tab opens the start screen.
    fn close_workspace(&mut self, index: usize, force: bool) {
        let Some(workspace) = self.workspaces.get(index) else {
            return;
        };
        if !force && workspace.unsaved() > 0 {
            self.pending = Some(Pending::Close(workspace.id));
            return;
        }
        self.workspaces.remove(index);
        if self.workspaces.is_empty() {
            self.workspaces.push(Workspace::demo(self.next_id));
            self.next_id += 1;
            self.nav = Nav::Workspaces;
        }
        if self.active > index || self.active >= self.workspaces.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    fn handle_save_result(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.toast("Saved");
                self.schedule();
                // A saved file may sit inside an open folder comparison: rescan those.
                for workspace in self
                    .workspaces
                    .iter_mut()
                    .filter(|w| w.kind() == InputKind::Folders)
                {
                    workspace.schedule(&self.jobs);
                }
            }
            Err(e) => self.toast(e),
        }
    }

    /// Save every modified pane of one workspace.
    fn save_workspace(&mut self, id: u64) -> Result<(), String> {
        let Some(workspace) = self.workspaces.iter_mut().find(|w| w.id == id) else {
            return Ok(());
        };
        match &mut workspace.view {
            View::Files { panes, .. } => panes
                .iter_mut()
                .filter(|p| p.modified())
                .try_for_each(model::save_pane),
            _ => Ok(()),
        }
    }

    /// The user answered the unsaved-changes dialog: `save` first, or discard.
    fn resolve_pending(&mut self, save: bool, ctx: &egui::Context) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if save {
            let ids: Vec<u64> = match pending {
                Pending::Close(id) | Pending::Reload(id) => vec![id],
                Pending::Quit => self.workspaces.iter().map(|w| w.id).collect(),
            };
            if let Err(e) = ids.into_iter().try_for_each(|id| self.save_workspace(id)) {
                self.toast(e);
                return;
            }
        }
        match pending {
            Pending::Close(id) => {
                if let Some(index) = self.workspaces.iter().position(|w| w.id == id) {
                    self.close_workspace(index, true);
                }
            }
            Pending::Reload(id) => {
                if let Some(index) = self.workspaces.iter().position(|w| w.id == id) {
                    if let View::Files { panes, .. } = &mut self.workspaces[index].view {
                        for pane in panes.iter_mut() {
                            pane.text = pane.saved.clone();
                        }
                    }
                    self.active = index;
                    self.action(Action::Reload, ctx);
                }
            }
            Pending::Quit => {
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Undo (`back`) or redo the last block action or typing step.
    fn undo(&mut self, back: bool) {
        let workspace = self.workspace_mut();
        match if back {
            workspace.undo()
        } else {
            workspace.redo()
        } {
            Some(description) => {
                self.toast(format!(
                    "{}: {description}",
                    if back { "Undone" } else { "Redone" }
                ));
                self.schedule();
            }
            None => self.toast(if back {
                "Nothing to undo"
            } else {
                "Nothing to redo"
            }),
        }
    }

    fn navigate(&mut self, direction: i32) {
        let workspace = self.workspace_mut();
        match &workspace.view {
            View::Files { comparison, .. } => {
                if let Some(next) = comparison.next_change(workspace.selected_change, direction) {
                    workspace.selected_change = Some(next);
                    workspace.scroll_to_change = true;
                }
            }
            View::Folders { entries, .. } => {
                let candidates: Vec<_> = model::visible_entries(
                    entries,
                    &workspace.collapsed,
                    workspace.changes_only,
                    &workspace.query,
                )
                .into_iter()
                .filter(|i| !entries[*i].directory)
                .collect();
                if !candidates.is_empty() {
                    let current = workspace
                        .selected_entry
                        .and_then(|selected| candidates.iter().position(|i| *i == selected));
                    let position = match (current, direction < 0) {
                        (None, true) => candidates.len() - 1,
                        (None, false) => 0,
                        (Some(i), true) => (i + candidates.len() - 1) % candidates.len(),
                        (Some(i), false) => (i + 1) % candidates.len(),
                    };
                    workspace.selected_entry = Some(candidates[position]);
                }
            }
        }
    }

    fn open_selected_entry(&mut self) {
        let Some(selected) = self.workspace().selected_entry else {
            return;
        };
        let View::Folders { roots, entries } = &self.workspace().view else {
            return;
        };
        let Some(entry) = entries.get(selected) else {
            return;
        };
        if entry.directory {
            self.toast(
                "Folders are already scanned recursively. Choose a file to compare its contents.",
            );
            return;
        }
        let paths: Vec<_> = roots
            .iter()
            .map(|root| root.join(&entry.relative))
            .filter(|path| path.is_file())
            .collect();
        if paths.len() >= 2 {
            self.open_paths(paths);
        } else {
            self.toast("This file exists in only one folder; add another copy to compare it.");
        }
    }

    fn replace(&mut self, source: usize, destination: usize) {
        let title = {
            let workspace = self.workspace_mut();
            let Some(change) = workspace.selected_change else {
                return;
            };
            let View::Files { panes, comparison } = &mut workspace.view else {
                return;
            };
            let before = std::mem::take(&mut panes[destination].text);
            panes[destination].text =
                comparison.replace_block(&before, destination, change, source);
            let title = format!(
                "Replaced change {} in {} with {}",
                change + 1,
                panes[destination].label,
                panes[source].label
            );
            workspace.record(destination, before, title.clone());
            title
        };
        self.toast(title);
        self.schedule();
    }

    fn drop_block(&mut self, change: usize, pane: usize) {
        let label = {
            let workspace = self.workspace_mut();
            let View::Files { panes, comparison } = &mut workspace.view else {
                return;
            };
            let before = std::mem::take(&mut panes[pane].text);
            panes[pane].text = comparison.delete_block(&before, pane, change);
            let label = format!("Deleted change {} from {}", change + 1, panes[pane].label);
            workspace.record(pane, before, label.clone());
            workspace.focused_pane = pane;
            label
        };
        self.toast(label);
        self.schedule();
    }

    fn change_rows(&self) -> Vec<ChangeRow> {
        let View::Files { comparison, .. } = &self.workspace().view else {
            return Vec::new();
        };
        let mut counts = vec![0; comparison.changes.len()];
        for change in comparison.rows.iter().filter_map(|r| r.change) {
            counts[change] += 1;
        }
        comparison
            .changes
            .iter()
            .enumerate()
            .map(|(index, change)| {
                let preview = comparison
                    .rows
                    .get(change.row)
                    .and_then(|r| r.cells.iter().find_map(|c| c.text.as_deref()))
                    .unwrap_or("Change")
                    .to_owned();
                ChangeRow {
                    index,
                    count: counts[index],
                    preview,
                    panes: change
                        .ranges
                        .iter()
                        .map(|range| range.0 != range.1)
                        .collect(),
                }
            })
            .collect()
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown)) {
            self.action(Action::Next, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp)) {
            self.action(Action::Previous, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::N)) {
            self.action(Action::NewComparison, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::S)) {
            self.action(Action::Save, ctx);
        }
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::S)
        }) {
            self.action(Action::SaveAs, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::R))
            || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5))
        {
            self.action(Action::Reload, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::F)) {
            self.find_open = true;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F9)) {
            self.action(Action::ToggleMap, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::PageDown)) {
            self.action(Action::NextPane, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::PageUp)) {
            self.action(Action::PrevPane, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F3)) {
            self.navigate(1);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F3)) {
            self.navigate(-1);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft)) {
            let focus = self.workspace().focused_pane;
            if focus > 0 {
                self.replace(focus, focus - 1);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight)) {
            let focus = self.workspace().focused_pane;
            if focus + 1 < self.workspace().pane_count() {
                self.replace(focus, focus + 1);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::W)) {
            self.action(Action::Close, ctx);
        }
        // One history for block actions and typing, so these are taken before the focused editor sees them.
        // Redo first: Ctrl+Z also matches Ctrl+Shift+Z.
        if ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z)
                || i.consume_key(egui::Modifiers::CTRL, egui::Key::Y)
        }) {
            self.action(Action::Redo, ctx);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::Z)) {
            self.action(Action::Undo, ctx);
        }
    }
}

include!("app_impl.rs");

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
