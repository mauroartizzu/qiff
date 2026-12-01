use eframe::egui::{self};
use qiff::{
    diff::{self},
    model::{self, Computed, InputKind, Job, JobResult, View, Workspace},
    theme::{self},
};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Sender},
    time::Instant,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Nav {
    Workspaces,
    Compare,
    Saved,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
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
pub(crate) enum Pending {
    Close(u64),
    Reload(u64),
    Quit,
}
#[derive(Clone)]
pub(crate) struct Draft {
    pub(crate) kind: InputKind,
    pub(crate) paths: Vec<PathBuf>,
}
#[derive(Clone)]
pub(crate) struct ChangeRow {
    pub(crate) index: usize,
    pub(crate) count: usize,
    pub(crate) preview: String,
    pub(crate) panes: Vec<bool>,
}

pub struct QiffApp {
    pub(crate) nav: Nav,
    pub(crate) workspaces: Vec<Workspace>,
    pub(crate) active: usize,
    pub(crate) next_id: u64,
    pub(crate) draft: Draft,
    pub(crate) jobs: Sender<Job>,
    pub(crate) results: std::sync::mpsc::Receiver<JobResult>,

    pub(crate) frames: u32,
    pub(crate) started: Instant,
    pub(crate) captured: bool,
    pub(crate) screenshot: bool,
    pub(crate) preferences: bool,
    pub(crate) shortcuts: bool,
    pub(crate) prefs: qiff::prefs::Prefs,
    /// The OS theme last seen, so "follow the system" can react when it changes.
    pub(crate) system_theme: Option<egui::Theme>,
    pub(crate) wrap: bool,
    pub(crate) find_open: bool,
    pub(crate) find_text: String,
    pub(crate) message: Option<(String, Instant)>,
    pub(crate) copied: Option<Instant>,
    pub(crate) pending: Option<Pending>,
    /// Set once the user chose to quit without saving, so the next close request goes through.
    pub(crate) quit_confirmed: bool,
    /// A pane editor had keyboard focus in the last frame.
    pub(crate) editor_focused: bool,
    /// A save was refused because the file changed on disk; waiting for the user's answer.
    pub(crate) conflict: Option<Conflict>,
    /// Change list rows for (workspace id, comparison revision), so they are not rebuilt every frame.
    pub(crate) change_rows_cache: Option<(u64, u64, std::sync::Arc<Vec<ChangeRow>>)>,
    /// The A..D pair matrix for (workspace id, comparison revision); computed only while it is open.
    pub(crate) matrix_cache: Option<(u64, u64, std::sync::Arc<PairMatrix>)>,
    /// First header Ctrl+clicked while choosing a pair.
    pub(crate) pair_pick: Option<usize>,
}

pub(crate) type PairMatrix = Vec<Vec<Option<diff::PairStat>>>;

#[derive(Clone)]
pub(crate) struct Conflict {
    pub(crate) workspace: u64,
    pub(crate) pane: usize,
    pub(crate) message: String,
}

impl QiffApp {
    pub fn new(ctx: &egui::Context, initial: Option<Vec<PathBuf>>, screenshot: bool) -> Self {
        let mut prefs = if screenshot {
            qiff::prefs::Prefs::default()
        } else {
            qiff::prefs::load()
        };
        if std::env::var_os("QIFF_LIGHT").is_some() {
            prefs.theme = qiff::prefs::Theme::Light;
        }
        theme::apply(ctx, &prefs);
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (result_tx, result_rx) = mpsc::channel::<JobResult>();
        let repaint = ctx.clone();
        std::thread::Builder::new()
            .name("qiff-comparison".into())
            .spawn(move || {
                while let Ok(job) = job_rx.recv() {
                    let result = match job.kind {
                        model::JobKind::Files(texts) => {
                            Ok(Computed::Files(diff::compare_with(&texts, &job.options)))
                        }
                        model::JobKind::Folders(paths, hidden_dirs) => {
                            Ok(Computed::Folders(diff::scan_directories(
                                &paths,
                                &diff::ScanOptions {
                                    ignore_blank: job.options.ignore_blank,
                                    hidden_dirs,
                                },
                            )))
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
            wrap: prefs.wrap,
            system_theme: ctx.system_theme(),
            prefs,
            find_open: false,
            find_text: String::new(),
            message: None,
            copied: None,
            pending: None,
            quit_confirmed: false,
            editor_focused: false,
            conflict: None,
            change_rows_cache: None,
            matrix_cache: None,
            pair_pick: None,
        };
        if let Some(paths) = initial.clone().filter(|p| p.len() == 1) {
            // One path is not a comparison yet: open the start screen with it already chosen.
            app.draft.kind = if paths[0].is_dir() {
                InputKind::Folders
            } else {
                InputKind::Files
            };
            app.draft.paths = paths;
            app.nav = Nav::Workspaces;
        } else if let Some(paths) = initial {
            match model::from_paths(1, paths) {
                Ok(workspace) => app.workspaces[0] = workspace,
                Err(e) => app.message = Some((e, Instant::now())),
            }
        }
        app.schedule();
        app
    }

    pub(crate) fn schedule(&mut self) {
        let Some(workspace) = self.workspaces.get_mut(self.active) else {
            return;
        };
        workspace.schedule(&self.jobs);
    }

    pub(crate) fn receive_results(&mut self) {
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
                            comparison: old,
                            panes,
                        } = &mut workspace.view
                        {
                            // Rows now match the text again, unless typing has moved on since.
                            for (pane, lines) in panes.iter_mut().zip(&comparison.original_lines) {
                                if pane.editor.matches_line_count(lines.len()) {
                                    pane.editor.stale = None;
                                }
                            }
                            if workspace
                                .selected_change
                                .is_some_and(|c| c >= comparison.changes.len())
                            {
                                workspace.selected_change = comparison.changes.len().checked_sub(1);
                            }
                            *old = comparison;
                        }
                    }
                    Ok(Computed::Folders(scan)) => {
                        workspace.scan_hidden = scan.hidden;
                        workspace.scan_errors = scan.errors;
                        let entries = scan.entries;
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

    pub(crate) fn toast(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }
    pub(crate) fn workspace(&self) -> &Workspace {
        &self.workspaces[self.active]
    }
    pub(crate) fn workspace_mut(&mut self) -> &mut Workspace {
        &mut self.workspaces[self.active]
    }

    pub(crate) fn open_paths(&mut self, paths: Vec<PathBuf>) {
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

    pub(crate) fn pick_draft(&mut self) {
        let paths = match self.draft.kind {
            InputKind::Files => rfd::FileDialog::new().pick_files(),
            InputKind::Folders => rfd::FileDialog::new().pick_folders(),
        };
        if let Some(paths) = paths {
            self.draft.paths = paths.into_iter().take(4).collect();
        }
    }
}
