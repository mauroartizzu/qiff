use crate::diff::{compare, Entry, FileComparison};
use std::{path::PathBuf, sync::mpsc::Sender};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InputKind { Files, Folders }

#[derive(Clone)]
pub struct Pane {
    pub path: Option<PathBuf>,
    pub label: String,
    pub text: String,
    pub saved: String,
}
impl Pane {
    pub fn modified(&self) -> bool { self.text != self.saved }
    pub fn extension(&self) -> &str { self.path.as_ref().and_then(|p| p.extension()).and_then(|s| s.to_str()).unwrap_or("rs") }
}

pub enum View {
    Files { panes: Vec<Pane>, comparison: FileComparison },
    Folders { roots: Vec<PathBuf>, entries: Vec<Entry> },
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
    pub ignore_blank: bool,
    pub changes_only: bool,
    pub query: String,
    pub error: Option<String>,
}

impl Workspace {
    pub fn demo(id: u64) -> Self {
        let texts = demo_texts();
        let labels = ["Original", "Feature branch", "Review candidate", "Release build"];
        let panes: Vec<_> = texts.into_iter().zip(labels).map(|(text, label)| Pane {
            path: None, label: label.into(), saved: text.clone(), text,
        }).collect();
        let comparison = compare(&panes.iter().map(|p| p.text.clone()).collect::<Vec<_>>(), false);
        Self { id, title: "settings.rs · 4 versions".into(), view: View::Files { panes, comparison }, selected_change: Some(0), selected_entry: None, scroll_to_change: false, focused_pane: 1, show_map: true, generation: 0, busy: false, last_activity: 0.0, ignore_blank: false, changes_only: false, query: String::new(), error: None }
    }

    pub fn kind(&self) -> InputKind { match self.view { View::Files { .. } => InputKind::Files, View::Folders { .. } => InputKind::Folders } }
    pub fn pane_count(&self) -> usize { match &self.view { View::Files { panes, .. } => panes.len(), View::Folders { roots, .. } => roots.len() } }
    pub fn paths(&self) -> Vec<PathBuf> { match &self.view { View::Files { panes, .. } => panes.iter().filter_map(|p| p.path.clone()).collect(), View::Folders { roots, .. } => roots.clone() } }
    pub fn change_count(&self) -> usize { match &self.view { View::Files { comparison, .. } => comparison.changes.len(), View::Folders { entries, .. } => entries.iter().filter(|e| !e.directory && e.states.iter().any(|s| *s != crate::diff::EntryState::Same)).count() } }
    pub fn same_count(&self) -> usize { match &self.view { View::Files { comparison, .. } => comparison.rows.iter().filter(|r| r.change.is_none()).count(), View::Folders { entries, .. } => entries.iter().filter(|e| !e.directory && e.states.iter().all(|s| *s == crate::diff::EntryState::Same)).count() } }

    pub fn schedule(&mut self, sender: &Sender<Job>) {
        self.generation += 1;
        self.busy = true;
        let job = match &self.view {
            View::Files { panes, .. } => Job { id: self.id, generation: self.generation, kind: JobKind::Files(panes.iter().map(|p| p.text.clone()).collect()), ignore_blank: self.ignore_blank },
            View::Folders { roots, .. } => Job { id: self.id, generation: self.generation, kind: JobKind::Folders(roots.clone()), ignore_blank: self.ignore_blank },
        };
        let _ = sender.send(job);
    }
}

pub struct Job { pub id: u64, pub generation: u64, pub kind: JobKind, pub ignore_blank: bool }
pub enum JobKind { Files(Vec<String>), Folders(Vec<PathBuf>) }
pub struct JobResult { pub id: u64, pub generation: u64, pub result: Result<Computed, String> }
pub enum Computed { Files(FileComparison), Folders(Vec<Entry>) }

pub fn from_paths(id: u64, paths: Vec<PathBuf>) -> Result<Workspace, String> {
    if !(2..=4).contains(&paths.len()) { return Err("Choose between two and four inputs.".into()); }
    let directories = paths[0].is_dir();
    if paths.iter().any(|p| p.is_dir() != directories) { return Err("Compare files with files, or folders with folders.".into()); }
    if paths.iter().any(|p| !p.exists()) { return Err("One of the selected paths doesn't exist.".into()); }
    if directories {
        return Ok(Workspace { id, title: "Folder comparison".into(), view: View::Folders { roots: paths, entries: Vec::new() }, selected_change: None, selected_entry: None, scroll_to_change: false, focused_pane: 0, show_map: true, generation: 0, busy: true, last_activity: 0.0, ignore_blank: false, changes_only: false, query: String::new(), error: None });
    }
    let mut panes = Vec::new();
    for path in paths {
        let bytes = std::fs::read(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        if bytes[..bytes.len().min(4096)].contains(&0) { return Err(format!("{} looks like a binary file. Qiff compares text files.", path.display())); }
        if bytes.len() > 16 * 1024 * 1024 { return Err(format!("{} is larger than the 16 MB text-file limit.", path.display())); }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("File").to_owned();
        panes.push(Pane { path: Some(path), label, saved: text.clone(), text });
    }
    Ok(Workspace { id, title: format!("{} · {} versions", panes[0].label, panes.len()), view: View::Files { panes, comparison: FileComparison::default() }, selected_change: Some(0), selected_entry: None, scroll_to_change: false, focused_pane: 0, show_map: true, generation: 0, busy: true, last_activity: 0.0, ignore_blank: false, changes_only: false, query: String::new(), error: None })
}

pub fn save_pane(pane: &mut Pane) -> Result<(), String> {
    let Some(path) = &pane.path else { pane.saved = pane.text.clone(); return Ok(()); };
    std::fs::write(path, &pane.text).map_err(|e| format!("Couldn't save {}: {e}", path.display()))?;
    pane.saved = pane.text.clone();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn command_line_paths_open_two_to_four_files_or_folders() {
        let root = std::env::temp_dir().join(format!("qiff-cli-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&root).unwrap();
        let mut files = Vec::new();
        for (index, text) in ["first\n", "second\n", "third\n", "fourth\n"].into_iter().enumerate() {
            let path = root.join(format!("file {index}.txt"));
            std::fs::write(&path, text).unwrap();
            files.push(path);
        }
        for count in 2..=4 {
            let workspace = from_paths(1, files[..count].to_vec()).unwrap();
            assert_eq!(workspace.pane_count(), count);
            let View::Files { panes, .. } = workspace.view else { panic!("expected files"); };
            assert_eq!(panes[count - 1].text, ["first\n", "second\n", "third\n", "fourth\n"][count - 1]);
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
"#.into(),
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
"#.into(),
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
"#.into(),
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
"#.into(),
    ]
}
