use crate::diff::{compare, Entry, EntryState, FileComparison, Scan};
use crate::text::{self, Format};
use std::{collections::HashSet, path::PathBuf, sync::mpsc::Sender};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Files,
    Folders,
}

#[derive(Clone)]
pub struct Pane {
    pub path: Option<PathBuf>,
    pub label: String,
    pub text: String,
    pub saved: String,
    /// Text at the last undo point; typing bursts are recorded from here.
    pub checkpoint: String,
    /// Encoding and byte order mark the file had on disk; saving writes them back.
    pub format: Format,
    /// Some bytes could not be decoded, so editing and saving would damage the file.
    pub read_only: bool,
    /// What the file looked like when it was loaded or last saved; used to notice outside changes.
    pub disk: Option<DiskState>,
    /// Changes to a new, process-unique value whenever the text is replaced or edited, so caches
    /// built from the text (the editor's line index) know when to rebuild.
    pub rev: u64,
    pub editor: crate::editor::Editor,
}

static PANE_REVISIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn next_revision() -> u64 {
    PANE_REVISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Size, modification time and content hash of a file at one moment (B04).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskState {
    pub len: u64,
    pub modified: Option<std::time::SystemTime>,
    pub hash: u64,
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl DiskState {
    fn of(bytes: &[u8], path: &std::path::Path) -> Self {
        let modified = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        DiskState {
            len: bytes.len() as u64,
            modified,
            hash: hash_bytes(bytes),
        }
    }
}

/// Why a save did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The file was changed or removed by something else since qiff read it.
    ChangedOnDisk(String),
    Failed(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::ChangedOnDisk(m) | SaveError::Failed(m) => f.write_str(m),
        }
    }
}

impl From<SaveError> for String {
    fn from(e: SaveError) -> String {
        e.to_string()
    }
}

impl Pane {
    pub fn new(path: Option<PathBuf>, label: String, text: String) -> Self {
        Pane {
            path,
            label,
            saved: text.clone(),
            checkpoint: text.clone(),
            text,
            format: Format::default(),
            read_only: false,
            disk: None,
            rev: next_revision(),
            editor: crate::editor::Editor::default(),
        }
    }

    /// Call after changing `text` directly.
    pub fn touch(&mut self) {
        self.rev = next_revision();
    }

    pub fn modified(&self) -> bool {
        self.text != self.saved
    }
    pub fn extension(&self) -> &str {
        self.path
            .as_ref()
            .and_then(|p| p.extension())
            .and_then(|s| s.to_str())
            .unwrap_or("rs")
    }
}

pub enum View {
    Files {
        panes: Vec<Pane>,
        comparison: FileComparison,
    },
    Folders {
        roots: Vec<PathBuf>,
        entries: Vec<Entry>,
    },
}

const MAX_UNDO_STEPS: usize = 200;
const MAX_UNDO_BYTES: usize = 32 * 1024 * 1024;

/// What a pair comparison shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PairLayout {
    /// Only the two compared panes.
    Focus,
    /// Every pane; the ones not compared are dimmed.
    #[default]
    Context,
}

/// A reversible change to one pane's text: the bytes at `start` that were `old` became `new`.
/// Only the changed middle is stored, so a 16 MB file with a one-line edit costs a few bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub pane: usize,
    start: usize,
    old: String,
    new: String,
    pub description: String,
    /// Part of the same user action as the edit before it: undone and redone together.
    pub joined: bool,
}

impl Edit {
    /// The edit that turns `before` into `after`.
    pub fn between(pane: usize, before: &str, after: &str, description: String) -> Edit {
        let mut start = before
            .bytes()
            .zip(after.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        while !before.is_char_boundary(start) || !after.is_char_boundary(start) {
            start -= 1;
        }
        let max_tail = before.len().min(after.len()) - start;
        let mut tail = before
            .bytes()
            .rev()
            .zip(after.bytes().rev())
            .take(max_tail)
            .take_while(|(a, b)| a == b)
            .count();
        while !before.is_char_boundary(before.len() - tail)
            || !after.is_char_boundary(after.len() - tail)
        {
            tail -= 1;
        }
        Edit {
            pane,
            start,
            old: before[start..before.len() - tail].to_owned(),
            new: after[start..after.len() - tail].to_owned(),
            description,
            joined: false,
        }
    }

    pub fn bytes(&self) -> usize {
        self.old.len() + self.new.len()
    }

    /// Undo (`back`) or redo this edit on `text`. Returns false, leaving `text` alone, if the text is
    /// not what the edit expects.
    fn apply(&self, text: &mut String, back: bool) -> bool {
        let (from, to) = if back {
            (&self.new, &self.old)
        } else {
            (&self.old, &self.new)
        };
        let end = self.start + from.len();
        if text.get(self.start..end) != Some(from.as_str()) {
            return false;
        }
        text.replace_range(self.start..end, to);
        true
    }
}

pub struct Workspace {
    pub id: u64,
    pub title: String,
    pub view: View,
    pub selected_change: Option<usize>,
    pub selected_entry: Option<usize>,
    pub scroll_to_change: bool,
    pub focused_pane: usize,
    pub show_map: bool,
    pub generation: u64,
    pub busy: bool,
    pub last_activity: f64,
    pub options: crate::diff::Options,
    /// The mode to return to when a pair comparison is left.
    pub previous_mode: Option<crate::diff::CompareMode>,
    pub pair_layout: PairLayout,
    pub changes_only: bool,
    pub query: String,
    pub error: Option<String>,
    /// Folder view: relative paths of collapsed directories.
    pub collapsed: HashSet<String>,
    /// Folder names left out of a folder scan (files with these names are still listed).
    pub hidden_dirs: Vec<String>,
    /// How many folders the scan skipped, and what could not be read.
    pub scan_hidden: usize,
    pub scan_errors: Vec<String>,
    /// Undo history for block actions and typing: (pane, text before, description).
    pub undo: Vec<Edit>,
    pub redo: Vec<Edit>,
    /// A typing burst in progress: (pane, text before the burst, description). It becomes an
    /// [`Edit`] when the next step starts or on undo, once its final text is known.
    pub open_step: Option<(usize, String, String)>,
    /// Time and pane of the last keystroke, to group typing into undo steps.
    pub last_edit: (f64, usize),
}

impl Workspace {
    pub fn demo(id: u64) -> Self {
        let texts = demo_texts();
        let labels = [
            "Original",
            "Feature branch",
            "Review candidate",
            "Release build",
        ];
        let panes: Vec<_> = texts
            .into_iter()
            .zip(labels)
            .map(|(text, label)| Pane::new(None, label.into(), text))
            .collect();
        let comparison = compare(
            &panes.iter().map(|p| p.text.clone()).collect::<Vec<_>>(),
            false,
        );
        Self {
            id,
            title: "settings.rs · 4 versions".into(),
            view: View::Files { panes, comparison },
            selected_change: Some(0),
            selected_entry: None,
            scroll_to_change: false,
            focused_pane: 1,
            show_map: true,
            generation: 0,
            busy: false,
            last_activity: 0.0,
            options: crate::diff::Options::default(),
            previous_mode: None,
            pair_layout: PairLayout::default(),
            changes_only: false,
            query: String::new(),
            error: None,
            collapsed: HashSet::new(),
            hidden_dirs: crate::diff::DEFAULT_HIDDEN_DIRS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            scan_hidden: 0,
            scan_errors: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            open_step: None,
            last_edit: (f64::NEG_INFINITY, 0),
        }
    }

    pub fn kind(&self) -> InputKind {
        match self.view {
            View::Files { .. } => InputKind::Files,
            View::Folders { .. } => InputKind::Folders,
        }
    }
    pub fn pane_count(&self) -> usize {
        match &self.view {
            View::Files { panes, .. } => panes.len(),
            View::Folders { roots, .. } => roots.len(),
        }
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        match &self.view {
            View::Files { panes, .. } => panes.iter().filter_map(|p| p.path.clone()).collect(),
            View::Folders { roots, .. } => roots.clone(),
        }
    }
    pub fn change_count(&self) -> usize {
        match &self.view {
            View::Files { comparison, .. } => comparison.changes.len(),
            View::Folders { entries, .. } => entries
                .iter()
                .filter(|e| {
                    !e.directory && e.states.iter().any(|s| *s != crate::diff::EntryState::Same)
                })
                .count(),
        }
    }
    pub fn same_count(&self) -> usize {
        match &self.view {
            View::Files { comparison, .. } => comparison
                .rows
                .iter()
                .filter(|r| r.change.is_none())
                .count(),
            View::Folders { entries, .. } => entries
                .iter()
                .filter(|e| {
                    !e.directory && e.states.iter().all(|s| *s == crate::diff::EntryState::Same)
                })
                .count(),
        }
    }

    /// Panes with edits not yet written to their file (the example has no files, so it never counts).
    pub fn unsaved(&self) -> usize {
        match &self.view {
            View::Files { panes, .. } => panes
                .iter()
                .filter(|p| p.path.is_some() && p.modified())
                .count(),
            View::Folders { .. } => 0,
        }
    }

    /// Record an undo step for `pane` whose text was `before`; the pane's current text becomes the new checkpoint.
    pub fn record(&mut self, pane: usize, before: String, description: String) {
        self.record_step(pane, before, description, false);
    }

    /// Like [`record`](Self::record), but undone and redone together with the step recorded just before.
    pub fn record_joined(&mut self, pane: usize, before: String, description: String) {
        self.record_step(pane, before, description, true);
    }

    fn record_step(&mut self, pane: usize, before: String, description: String, joined: bool) {
        // A burst on this same pane ended with the text as it was before this action.
        self.commit_open_step(Some((pane, before.as_str())));
        let View::Files { panes, .. } = &mut self.view else {
            return;
        };
        let Some(p) = panes.get_mut(pane) else {
            return;
        };
        if p.text == before {
            return;
        }
        p.checkpoint = p.text.clone();
        let mut edit = Edit::between(pane, &before, &p.text, description);
        edit.joined = joined;
        self.push_undo(edit);
        self.redo.clear();
        self.last_edit.0 = f64::NEG_INFINITY; // the next keystroke starts a new typing step
    }

    /// A keystroke landed in `pane` at `now`: start a new undo step after a 1 s pause or a pane switch.
    pub fn typed(&mut self, pane: usize, now: f64) {
        let new_step = now - self.last_edit.0 > 1.0 || self.last_edit.1 != pane;
        self.last_edit = (now, pane);
        if !new_step {
            return;
        }
        // The keystroke is already in the pane's text; the previous burst on this pane ended at the checkpoint.
        let checkpoint = match &self.view {
            View::Files { panes, .. } => panes.get(pane).map(|p| p.checkpoint.clone()),
            _ => None,
        };
        self.commit_open_step(checkpoint.as_deref().map(|c| (pane, c)));
        let View::Files { panes, .. } = &mut self.view else {
            return;
        };
        let Some(p) = panes.get_mut(pane) else {
            return;
        };
        self.open_step = Some((pane, p.checkpoint.clone(), format!("Typing in {}", p.label)));
        self.redo.clear();
        self.last_edit = (now, pane);
    }

    /// Typing paused: what's in the panes now is where the next typing step starts.
    pub fn checkpoint(&mut self) {
        if let View::Files { panes, .. } = &mut self.view {
            for p in panes {
                if p.checkpoint != p.text {
                    p.checkpoint = p.text.clone();
                }
            }
        }
    }

    /// Turns the typing burst in progress into a stored edit, now that its final text is known.
    fn commit_open_step(&mut self, ended: Option<(usize, &str)>) {
        let Some((pane, before, description)) = self.open_step.take() else {
            return;
        };
        let View::Files { panes, .. } = &self.view else {
            return;
        };
        let Some(p) = panes.get(pane) else {
            return;
        };
        // `ended` names the text the burst really ended with when the pane has been touched since.
        let after = match ended {
            Some((ended_pane, text)) if ended_pane == pane => text,
            _ => p.text.as_str(),
        };
        if after != before {
            let edit = Edit::between(pane, &before, after, description);
            self.push_undo(edit);
        }
    }

    fn push_undo(&mut self, edit: Edit) {
        self.undo.push(edit);
        // Bounded by count and by bytes: steps hold only the changed text, not whole files.
        while self.undo.len() > MAX_UNDO_STEPS
            || (self.undo.len() > 1
                && self.undo.iter().map(Edit::bytes).sum::<usize>() > MAX_UNDO_BYTES)
        {
            self.undo.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.open_step.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Everything that could be undone, including a typing burst in progress.
    pub fn history(&self) -> Vec<Edit> {
        let mut history = self.undo.clone();
        if let (Some((pane, before, description)), View::Files { panes, .. }) =
            (&self.open_step, &self.view)
        {
            if let Some(p) = panes.get(*pane).filter(|p| p.text != *before) {
                history.push(Edit::between(*pane, before, &p.text, description.clone()));
            }
        }
        history
    }

    pub fn undo(&mut self) -> Option<String> {
        self.step(true)
    }
    pub fn redo(&mut self) -> Option<String> {
        self.step(false)
    }

    fn step(&mut self, back: bool) -> Option<String> {
        self.commit_open_step(None);
        let (description, mut joined) = self.step_one(back)?;
        // Edits joined to this one (a copy to every other pane) move together.
        loop {
            let more = if back {
                joined
            } else {
                self.redo.last().is_some_and(|e| e.joined)
            };
            if !more {
                break;
            }
            match self.step_one(back) {
                Some((_, j)) => joined = j,
                None => break,
            }
        }
        Some(description)
    }

    fn step_one(&mut self, back: bool) -> Option<(String, bool)> {
        let edit = if back {
            self.undo.pop()
        } else {
            self.redo.pop()
        }?;
        let View::Files { panes, .. } = &mut self.view else {
            return None;
        };
        let p = panes.get_mut(edit.pane)?;
        let applied = edit.apply(&mut p.text, back);
        p.touch();
        if !applied {
            // The text no longer matches what this step expects (it changed some other way): stop
            // rather than corrupt it.
            self.undo.clear();
            self.redo.clear();
            return None;
        }
        p.checkpoint = p.text.clone();
        let description = edit.description.clone();
        let joined = edit.joined;
        self.focused_pane = edit.pane;
        self.last_edit.0 = f64::NEG_INFINITY;
        if back {
            self.redo.push(edit);
        } else {
            self.undo.push(edit);
        }
        Some((description, joined))
    }

    /// Puts the panes in a new order: `order[i]` is the old index of the pane that becomes pane `i`.
    /// Undo history, focus and the comparison mode follow their panes. The comparison must be
    /// recomputed afterwards.
    pub fn reorder_panes(&mut self, order: &[usize]) {
        let View::Files { panes, .. } = &mut self.view else {
            return;
        };
        let n = panes.len();
        let mut seen = vec![false; n];
        if order.len() != n
            || order
                .iter()
                .any(|i| *i >= n || std::mem::replace(&mut seen[*i], true))
        {
            return;
        }
        self.commit_open_step(None);
        let View::Files { panes, .. } = &mut self.view else {
            return;
        };
        let mut old: Vec<Option<Pane>> = std::mem::take(panes).into_iter().map(Some).collect();
        *panes = order
            .iter()
            .map(|i| old[*i].take().expect("unique"))
            .collect();
        let mut new_index = vec![0; n];
        for (new, old) in order.iter().enumerate() {
            new_index[*old] = new;
        }
        for edit in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            edit.pane = new_index[edit.pane];
        }
        self.focused_pane = new_index[self.focused_pane.min(n - 1)];
        self.last_edit.1 = new_index[self.last_edit.1.min(n - 1)];
        self.options.mode = match self.options.mode {
            crate::diff::CompareMode::Reference(r) if r < n => {
                crate::diff::CompareMode::Reference(new_index[r])
            }
            crate::diff::CompareMode::Pair(a, b) if a < n && b < n => {
                crate::diff::CompareMode::Pair(new_index[a], new_index[b])
            }
            other => other,
        };
        self.previous_mode = None;
        self.selected_change = None;
    }

    pub fn schedule(&mut self, sender: &Sender<Job>) {
        self.generation += 1;
        self.busy = true;
        let job = match &self.view {
            View::Files { panes, .. } => Job {
                id: self.id,
                generation: self.generation,
                kind: JobKind::Files(panes.iter().map(|p| p.text.clone()).collect()),
                options: self.options.clone(),
            },
            View::Folders { roots, .. } => Job {
                id: self.id,
                generation: self.generation,
                kind: JobKind::Folders(roots.clone(), self.hidden_dirs.clone()),
                options: self.options.clone(),
            },
        };
        let _ = sender.send(job);
    }
}

pub struct Job {
    pub id: u64,
    pub generation: u64,
    pub kind: JobKind,
    pub options: crate::diff::Options,
}
pub enum JobKind {
    Files(Vec<String>),
    Folders(Vec<PathBuf>, Vec<String>),
}
pub struct JobResult {
    pub id: u64,
    pub generation: u64,
    pub result: Result<Computed, String>,
}
pub enum Computed {
    Files(FileComparison),
    Folders(Scan),
}

pub fn from_paths(id: u64, paths: Vec<PathBuf>) -> Result<Workspace, String> {
    if !(2..=4).contains(&paths.len()) {
        return Err("Choose between two and four inputs.".into());
    }
    if let Some(missing) = paths.iter().find(|p| !p.exists()) {
        return Err(format!("{} doesn't exist.", missing.display()));
    }
    let directories = paths[0].is_dir();
    if paths.iter().any(|p| p.is_dir() != directories) {
        return Err("Compare files with files, or folders with folders.".into());
    }
    if directories {
        return Ok(Workspace {
            id,
            title: "Folder comparison".into(),
            view: View::Folders {
                roots: paths,
                entries: Vec::new(),
            },
            selected_change: None,
            selected_entry: None,
            scroll_to_change: false,
            focused_pane: 0,
            show_map: true,
            generation: 0,
            busy: true,
            last_activity: 0.0,
            options: crate::diff::Options::default(),
            previous_mode: None,
            pair_layout: PairLayout::default(),
            changes_only: false,
            query: String::new(),
            error: None,
            collapsed: HashSet::new(),
            hidden_dirs: crate::diff::DEFAULT_HIDDEN_DIRS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            scan_hidden: 0,
            scan_errors: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            open_step: None,
            last_edit: (f64::NEG_INFINITY, 0),
        });
    }
    let mut panes = Vec::new();
    let title = paths[0]
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "File".into());
    for (path, label) in paths.iter().cloned().zip(display_names(&paths)) {
        panes.push(load_pane(path, label)?);
    }
    Ok(Workspace {
        id,
        title: format!("{title} · {} versions", panes.len()),
        view: View::Files {
            panes,
            comparison: FileComparison::default(),
        },
        selected_change: Some(0),
        selected_entry: None,
        scroll_to_change: false,
        focused_pane: 0,
        show_map: true,
        generation: 0,
        busy: true,
        last_activity: 0.0,
        options: crate::diff::Options::default(),
        previous_mode: None,
        pair_layout: PairLayout::default(),
        changes_only: false,
        query: String::new(),
        error: None,
        collapsed: HashSet::new(),
        hidden_dirs: crate::diff::DEFAULT_HIDDEN_DIRS
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        scan_hidden: 0,
        scan_errors: Vec::new(),
        undo: Vec::new(),
        redo: Vec::new(),
        open_step: None,
        last_edit: (f64::NEG_INFINITY, 0),
    })
}

/// Reads every input again and returns the refreshed workspace. Nothing is replaced unless every
/// file loads (B07), the view options survive (B08), and the old text of each changed pane goes
/// on the undo stack, so a reload can be undone. `generation` keeps counting up, so a comparison
/// still running for the old workspace can never be applied to the new one.
pub fn reload_workspace(old: &Workspace) -> Result<Workspace, String> {
    let mut new = from_paths(old.id, old.paths())?;
    new.generation = old.generation;
    new.title = old.title.clone();
    new.options = old.options.clone();
    new.changes_only = old.changes_only;
    new.query = old.query.clone();
    new.collapsed = old.collapsed.clone();
    new.hidden_dirs = old.hidden_dirs.clone();
    new.show_map = old.show_map;
    new.selected_change = old.selected_change;
    new.selected_entry = old.selected_entry;
    new.focused_pane = old.focused_pane.min(new.pane_count().saturating_sub(1));
    new.undo = old.history();
    new.redo = Vec::new();
    if let (View::Files { panes: before, .. }, View::Files { panes: after, .. }) =
        (&old.view, &new.view)
    {
        for (index, (was, now)) in before.iter().zip(after).enumerate() {
            if was.text != now.text {
                new.undo.push(Edit::between(
                    index,
                    &was.text,
                    &now.text,
                    "Reload from disk".into(),
                ));
            }
        }
    }
    Ok(new)
}

/// Pane titles: each input's file or folder name, or the full paths when two names are the same.
pub fn display_names(paths: &[PathBuf]) -> Vec<String> {
    let names: Vec<String> = paths
        .iter()
        .map(|p| {
            p.file_name().map_or_else(
                || p.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        })
        .collect();
    let unique = names.iter().collect::<HashSet<_>>().len() == names.len();
    if unique {
        names
    } else {
        paths.iter().map(|p| p.display().to_string()).collect()
    }
}

/// Indices of folder entries to show: a filtered flat list while searching, otherwise the tree minus collapsed subtrees.
/// Expects `entries` in tree order (see `diff::compare_directories`).
pub fn visible_entries(
    entries: &[Entry],
    collapsed: &HashSet<String>,
    changes_only: bool,
    query: &str,
) -> Vec<usize> {
    let differs = |e: &Entry| e.states.iter().any(|s| *s != EntryState::Same);
    if !query.is_empty() {
        let query = query.to_lowercase();
        return entries
            .iter()
            .enumerate()
            .filter(|(_, e)| (!changes_only || differs(e)) && matches_query(&query, &e.relative))
            .map(|(i, _)| i)
            .collect();
    }
    let mut hidden: Option<&str> = None;
    let mut out = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if let Some(prefix) = hidden {
            if e.relative.len() > prefix.len()
                && e.relative.starts_with(prefix)
                && e.relative.as_bytes()[prefix.len()] == b'/'
            {
                continue;
            }
            hidden = None;
        }
        if changes_only && !differs(e) {
            continue;
        }
        out.push(i);
        if e.directory && collapsed.contains(&e.relative) {
            hidden = Some(&e.relative);
        }
    }
    out
}

/// Case-insensitive file search. Plain text matches anywhere in the path; `*` and `?` make it a wildcard
/// pattern matched against the file name or the whole relative path (`*.rs`, `src/*test*`, `v?.txt`).
/// `query` must already be lowercase.
pub fn matches_query(query: &str, path: &str) -> bool {
    let path = path.to_lowercase();
    if !query.contains(['*', '?']) {
        return path.contains(query);
    }
    let name = path.rsplit('/').next().unwrap_or(&path);
    glob(query, name) || glob(query, &path)
}

fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

/// Reads one text file, keeping its encoding so it can be written back unchanged.
const MAX_TEXT_BYTES: u64 = 16 * 1024 * 1024;

pub fn load_pane(path: PathBuf, label: String) -> Result<Pane, String> {
    // Check the size first, so a huge file is never read into memory (B22).
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("Couldn't read {}: {e}", path.display()))?
        .len();
    if size > MAX_TEXT_BYTES {
        return Err(format!(
            "{} is larger than the 16 MB text-file limit.",
            path.display()
        ));
    }
    let bytes =
        std::fs::read(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
    // A UTF-16 file is full of NULs; only look for binary data once a BOM has ruled that out.
    let utf16_bom = bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]);
    if !utf16_bom && bytes[..bytes.len().min(4096)].contains(&0) {
        return Err(format!(
            "{} looks like a binary file. Qiff compares text files.",
            path.display()
        ));
    }
    let decoded = text::decode(&bytes);
    let mut pane = Pane::new(Some(path), label, decoded.text);
    pane.format = decoded.format;
    pane.read_only = decoded.lossy;
    pane.disk = Some(DiskState::of(
        &bytes,
        pane.path.as_ref().expect("set above"),
    ));
    Ok(pane)
}

/// Saves one pane if it has unsaved edits. Refuses (with [`SaveError::ChangedOnDisk`]) when the file
/// changed on disk since it was read; use [`save_pane_overwrite`] after the user agrees.
pub fn save_pane(pane: &mut Pane) -> Result<(), SaveError> {
    save_pane_with(pane, true)
}

/// Like [`save_pane`] but writes even if the file changed on disk.
pub fn save_pane_overwrite(pane: &mut Pane) -> Result<(), SaveError> {
    save_pane_with(pane, false)
}

fn save_pane_with(pane: &mut Pane, check: bool) -> Result<(), SaveError> {
    let Some(path) = pane.path.clone() else {
        pane.saved = pane.text.clone();
        return Ok(());
    };
    if !pane.modified() {
        return Ok(()); // never touch a file that has no edits
    }
    write_pane(pane, &path, check)?;
    pane.saved = pane.text.clone();
    Ok(())
}

/// Writes the pane's text to `path` (the pane's own file or a new one) and, on success only,
/// makes `path` the pane's file (B09).
pub fn save_pane_as(pane: &mut Pane, path: PathBuf, label: String) -> Result<(), SaveError> {
    let same = pane.path.as_ref() == Some(&path);
    write_pane(pane, &path, same)?;
    pane.path = Some(path);
    pane.label = label;
    pane.saved = pane.text.clone();
    Ok(())
}

fn write_pane(pane: &mut Pane, path: &std::path::Path, check: bool) -> Result<(), SaveError> {
    let fail = |e: String| SaveError::Failed(format!("Couldn't save {}: {e}", path.display()));
    if pane.read_only {
        return Err(fail(
            "some bytes could not be decoded, so the file is read-only to protect it".into(),
        ));
    }
    let bytes = text::encode(&pane.text, &pane.format).map_err(&fail)?;
    // Write through a symlink to the file it points at, so the link itself survives.
    let target = match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => {
            std::fs::canonicalize(path).map_err(|e| fail(e.to_string()))?
        }
        _ => path.to_path_buf(),
    };
    if check {
        if let Some(previous) = pane.disk {
            match std::fs::metadata(&target) {
                Ok(m) if m.len() == previous.len && m.modified().ok() == previous.modified => {}
                Ok(_) => {
                    let now = std::fs::read(&target).map_err(|e| fail(e.to_string()))?;
                    if hash_bytes(&now) != previous.hash {
                        return Err(SaveError::ChangedOnDisk(format!(
                            "{} changed on disk since it was opened.",
                            path.display()
                        )));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err(SaveError::ChangedOnDisk(format!(
                        "{} was removed since it was opened.",
                        path.display()
                    )));
                }
                Err(e) => return Err(fail(e.to_string())),
            }
        }
    }
    write_atomic(&target, &bytes).map_err(fail)?;
    pane.disk = Some(DiskState::of(&bytes, &target));
    Ok(())
}

/// Writes next to the target and renames over it, so a failure leaves the original intact.
/// ponytail: ownership and hard links of the original are not preserved; permissions are.
fn write_atomic(target: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let existing = std::fs::metadata(target).ok();
    if existing
        .as_ref()
        .is_some_and(|m| m.permissions().readonly())
    {
        return Err("the file is read-only".into());
    }
    let dir = target
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let name = target
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let temporary = dir.join(format!(".{name}.qiff-{}-{nanos}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|e| e.to_string())?;
        file.write_all(bytes).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        if let Some(m) = &existing {
            std::fs::set_permissions(&temporary, m.permissions()).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&temporary, target).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

pub fn demo_texts() -> [String; 4] {
    [
        r#"// Workspace preferences
[workspace]
name = "Atlas"
autosave = true
backup_count = 3

[editor]
theme = "slate"
font_size = 14
line_height = 1.6
show_guides = true

[comparison]
context_lines = 3
ignore_whitespace = false
wrap_text = false

[notifications]
build_complete = true
review_requested = true

fn apply_preferences(config: &Config) {
    config.validate();
    config.apply();
    config.persist();
}
"#
        .into(),
        r#"// Workspace preferences
[workspace]
name = "Atlas"
autosave = true
backup_count = 5

[editor]
theme = "midnight"
font_size = 15
line_height = 1.6
show_guides = true
highlight_current_line = true

[comparison]
context_lines = 5
ignore_whitespace = true
wrap_text = true

[notifications]
build_complete = true
review_requested = false

fn apply_preferences(config: &Config) {
    config.validate();
    config.apply();
    config.persist();
    telemetry.record("preferences_applied");
}
"#
        .into(),
        r#"// Workspace preferences
[workspace]
name = "Atlas"
autosave = true
backup_count = 5
sync_settings = true

[editor]
theme = "midnight"
font_size = 15
line_height = 1.7
show_guides = true
highlight_current_line = true

[comparison]
context_lines = 5
ignore_whitespace = true
wrap_text = true
inline_changes = true

[notifications]
build_complete = true
review_requested = true

fn apply_preferences(config: &Config) {
    config.validate();
    config.apply();
    config.persist();
}
"#
        .into(),
        r#"// Workspace preferences
[workspace]
name = "Atlas"
autosave = true
backup_count = 10

[editor]
theme = "midnight"
font_size = 15
line_height = 1.7
show_guides = false
highlight_current_line = true

[comparison]
context_lines = 5
ignore_whitespace = true
wrap_text = true
inline_changes = true

[notifications]
build_complete = true
review_requested = false

fn apply_preferences(config: &Config) {
    config.validate();
    config.apply();
    config.persist();
    telemetry.record("preferences_applied");
}
"#
        .into(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn command_line_paths_open_two_to_four_files_or_folders() {
        let root = std::env::temp_dir().join(format!(
            "qiff-cli-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut files = Vec::new();
        for (index, text) in ["first\n", "second\n", "third\n", "fourth\n"]
            .into_iter()
            .enumerate()
        {
            let path = root.join(format!("file {index}.txt"));
            std::fs::write(&path, text).unwrap();
            files.push(path);
        }
        for count in 2..=4 {
            let workspace = from_paths(1, files[..count].to_vec()).unwrap();
            assert_eq!(workspace.pane_count(), count);
            let View::Files { panes, .. } = workspace.view else {
                panic!("expected files");
            };
            assert_eq!(
                panes[count - 1].text,
                ["first\n", "second\n", "third\n", "fourth\n"][count - 1]
            );
        }
        let mut folders = Vec::new();
        for index in 0..4 {
            let folder = root.join(format!("folder {index}"));
            std::fs::create_dir(&folder).unwrap();
            std::fs::write(folder.join("shared.txt"), format!("version {index}\n")).unwrap();
            folders.push(folder);
        }
        let workspace = from_paths(1, folders.clone()).unwrap();
        assert_eq!(workspace.pane_count(), 4);
        assert_eq!(workspace.paths(), folders);
        assert!(from_paths(1, vec![files[0].clone()]).is_err());
        assert!(from_paths(1, vec![files[0].clone(), root.join("missing.txt")]).is_err());
        assert!(from_paths(1, vec![files[0].clone(), root.join("folder 0")]).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn undo_redo_covers_block_actions_and_typing_bursts() {
        let mut w = Workspace::demo(1);
        let text = |w: &Workspace| match &w.view {
            View::Files { panes, .. } => panes[0].text.clone(),
            _ => unreachable!(),
        };
        let set = |w: &mut Workspace, t: &str| {
            if let View::Files { panes, .. } = &mut w.view {
                panes[0].text = t.into();
            }
        };
        let original = text(&w);
        // Block action.
        set(&mut w, "block");
        w.record(0, original.clone(), "block".into());
        // Typing: two keystrokes 0.2 s apart are one step, a 2 s pause starts another.
        set(&mut w, "blockA");
        w.typed(0, 10.0);
        set(&mut w, "blockAB");
        w.typed(0, 10.2);
        w.checkpoint();
        set(&mut w, "blockABC");
        w.typed(0, 12.5);
        assert_eq!(w.undo().as_deref(), Some("Typing in Original"));
        assert_eq!(text(&w), "blockAB");
        w.undo();
        assert_eq!(text(&w), "block");
        w.undo();
        assert_eq!(text(&w), original);
        assert!(w.undo().is_none());
        w.redo();
        w.redo();
        assert_eq!(text(&w), "blockAB");
        // A new edit drops the redo history.
        set(&mut w, "x");
        w.typed(0, 20.0);
        assert!(w.redo().is_none());
    }

    #[test]
    fn reload_keeps_options_is_undoable_and_never_loses_edits_on_failure() {
        let dir = std::env::temp_dir().join(format!("qiff-reload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, "one\n").unwrap();
        std::fs::write(&b, "two\n").unwrap();
        let mut old = from_paths(7, vec![a.clone(), b.clone()]).unwrap();
        old.generation = 41;
        old.options.ignore_blank = true;
        old.options.ignore_eol = true;
        old.show_map = false;
        old.selected_change = Some(2);
        if let View::Files { panes, .. } = &mut old.view {
            panes[0].text.push_str("my edit\n");
        }
        // B07: a file that cannot be read means no reload at all; the edit survives in `old`.
        std::fs::remove_file(&b).unwrap();
        assert!(reload_workspace(&old).is_err());
        let View::Files { panes, .. } = &old.view else {
            panic!()
        };
        assert_eq!(panes[0].text, "one\nmy edit\n");
        // B08: options, selection and generation survive.
        std::fs::write(&b, "two\n").unwrap();
        std::fs::write(&a, "changed on disk\n").unwrap();
        let mut fresh = reload_workspace(&old).unwrap();
        assert!(fresh.options.ignore_blank && fresh.options.ignore_eol && !fresh.show_map);
        assert_eq!(fresh.selected_change, Some(2));
        assert_eq!(fresh.generation, 41);
        assert_eq!(
            (fresh.id, fresh.title.as_str()),
            (old.id, old.title.as_str())
        );
        let View::Files { panes, .. } = &fresh.view else {
            panic!()
        };
        assert_eq!(panes[0].text, "changed on disk\n");
        // The reload itself can be undone, back to the edited text.
        assert_eq!(fresh.undo().as_deref(), Some("Reload from disk"));
        let View::Files { panes, .. } = &fresh.view else {
            panic!()
        };
        assert_eq!(panes[0].text, "one\nmy edit\n");
        assert_eq!(panes[1].text, "two\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn edits_store_only_the_changed_text_and_round_trip_on_any_utf8() {
        let cases = [
            ("", ""),
            ("abc", "abc"),
            ("abc", "aXc"),
            ("é", "è"),
            ("日本語", "日本"),
            ("a😀b", "a😁b"),
            ("aaa", "aaaa"),
            ("line\r\nx\r\n", "line\nx\n"),
        ];
        for (before, after) in cases {
            let edit = Edit::between(0, before, after, String::new());
            let mut text = after.to_owned();
            assert!(edit.apply(&mut text, true), "{before:?} <- {after:?}");
            assert_eq!(text, before);
            assert!(edit.apply(&mut text, false));
            assert_eq!(text, after);
        }
        let big = "x".repeat(1_000_000);
        let edit = Edit::between(0, &big, &format!("{big}!"), String::new());
        assert_eq!(
            edit.bytes(),
            1,
            "a one-byte change costs one byte, not a copy of the file"
        );
        // A step that no longer matches the text is refused instead of corrupting it.
        let mut other = "different".to_owned();
        assert!(!Edit::between(0, "a", "b", String::new()).apply(&mut other, true));
        assert_eq!(other, "different");
    }

    #[test]
    fn undo_history_is_bounded_by_bytes_and_stays_small_for_small_edits() {
        // B19: 200 whole-file snapshots of a 16 MB file would be gigabytes.
        let mut w = Workspace::demo(1);
        let View::Files { panes, .. } = &mut w.view else {
            panic!()
        };
        let big = "line of text\n".repeat(80_000); // about 1 MB
        panes[0].text = big.clone();
        panes[0].saved = big.clone();
        panes[0].checkpoint = big.clone();
        for i in 0..100 {
            let View::Files { panes, .. } = &mut w.view else {
                panic!()
            };
            let before = panes[0].text.clone();
            panes[0].text.push_str(&format!("edit {i}\n"));
            w.record(0, before, format!("edit {i}"));
        }
        assert!(w.undo.iter().map(Edit::bytes).sum::<usize>() < 10_000);
        assert_eq!(w.undo.len(), 100);
        while w.undo().is_some() {}
        let View::Files { panes, .. } = &w.view else {
            panic!()
        };
        assert_eq!(
            panes[0].text, big,
            "every step undone restores the exact text"
        );
        // Large edits are dropped oldest-first once the byte cap is passed.
        for i in 0..40 {
            let View::Files { panes, .. } = &mut w.view else {
                panic!()
            };
            let before = panes[0].text.clone();
            panes[0].text = format!("{i}").repeat(1_000_000);
            w.record(0, before, "big".into());
        }
        let total: usize = w.undo.iter().map(Edit::bytes).sum();
        assert!(
            total <= MAX_UNDO_BYTES + 2_000_000 && w.undo.len() < 40,
            "{total} bytes in {} steps",
            w.undo.len()
        );
    }

    #[test]
    fn display_names_use_folder_names_unless_they_clash() {
        let paths = |v: &[&str]| v.iter().map(PathBuf::from).collect::<Vec<_>>();
        assert_eq!(
            display_names(&paths(&["/dir1", "/x/dir2/"])),
            ["dir1", "dir2"]
        );
        assert_eq!(
            display_names(&paths(&["/path1/dir", "/path2/dir", "/path3/other"])),
            ["/path1/dir", "/path2/dir", "/path3/other"]
        );
    }

    #[test]
    fn folder_tree_folds_and_wildcard_search() {
        let entry = |relative: &str, directory: bool, same: bool| Entry {
            path: PathBuf::new(),
            relative: relative.into(),
            directory,
            states: vec![
                if same {
                    EntryState::Same
                } else {
                    EntryState::Conflict
                };
                2
            ],
            sizes: vec![None; 2],
            groups: vec![None; 2],
            links: vec![None; 2],
        };
        let entries = [
            entry("src", true, false),
            entry("src/deep", true, true),
            entry("src/deep/x.rs", false, true),
            entry("src/main.rs", false, false),
            entry("src-old.txt", false, true),
            entry("v1.txt", false, true),
        ];
        let names = |v: Vec<usize>| {
            v.into_iter()
                .map(|i| entries[i].relative.as_str())
                .collect::<Vec<_>>()
        };
        let mut collapsed = HashSet::new();
        assert_eq!(
            names(visible_entries(&entries, &collapsed, false, "")).len(),
            6
        );
        collapsed.insert("src/deep".to_owned());
        assert_eq!(
            names(visible_entries(&entries, &collapsed, false, "")),
            ["src", "src/deep", "src/main.rs", "src-old.txt", "v1.txt"]
        );
        collapsed.insert("src".to_owned());
        assert_eq!(
            names(visible_entries(&entries, &collapsed, false, "")),
            ["src", "src-old.txt", "v1.txt"]
        );
        assert_eq!(
            names(visible_entries(&entries, &HashSet::new(), true, "")),
            ["src", "src/main.rs"]
        );
        // Search ignores folding.
        assert_eq!(
            names(visible_entries(&entries, &collapsed, false, "*.RS")),
            ["src/deep/x.rs", "src/main.rs"]
        );
        assert_eq!(
            names(visible_entries(&entries, &collapsed, false, "v?.txt")),
            ["v1.txt"]
        );
        assert_eq!(
            names(visible_entries(&entries, &collapsed, false, "src/*")),
            ["src/deep", "src/deep/x.rs", "src/main.rs"]
        );
        assert_eq!(
            names(visible_entries(&entries, &collapsed, false, "main")),
            ["src/main.rs"]
        );
        assert!(
            glob("a*b*c", "axxbyyc") && !glob("a*b*c", "axxbyy") && glob("*", "") && !glob("?", "")
        );
    }
}
