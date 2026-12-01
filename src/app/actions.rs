use crate::app::*;
use eframe::egui::{self};
use qiff::{
    diff,
    model::{self, InputKind, View, Workspace},
};

impl QiffApp {
    pub(crate) fn action(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::NewComparison => self.nav = Nav::Workspaces,
            Action::Save => {
                let focused = self.workspace().focused_pane;
                self.save_panes(Some(focused));
            }
            Action::SaveAll => self.save_panes(None),
            Action::Reload => {
                if self.workspace().unsaved() > 0 {
                    self.pending = Some(Pending::Reload(self.workspace().id));
                    return;
                }
                self.reload(self.active);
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
                    let label = model::display_names(std::slice::from_ref(&path)).remove(0);
                    let result = if let View::Files { panes, .. } = &mut self.workspace_mut().view {
                        model::save_pane_as(&mut panes[focused], path, label)
                    } else {
                        Ok(())
                    };
                    self.finish_save(result, focused);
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

    /// Re-applies theme, zoom and font after a preference changed, and saves the file.
    pub(crate) fn apply_prefs(&mut self, ctx: &egui::Context) {
        self.prefs.wrap = self.wrap;
        qiff::theme::apply(ctx, &self.prefs);
        self.system_theme = ctx.system_theme();
        if !self.screenshot {
            if let Err(error) = qiff::prefs::save(&self.prefs) {
                self.message = Some((
                    format!(
                        "Could not save preferences: {error}. Check that the folder is writable."
                    ),
                    std::time::Instant::now(),
                ));
            }
        }
    }

    pub(crate) fn zoom(&mut self, ctx: &egui::Context, step: i8) {
        let (lo, hi) = qiff::prefs::SCALE_RANGE;
        let scale = if step == 0 {
            1.0
        } else {
            (self.prefs.ui_scale + 0.1 * f32::from(step)).clamp(lo, hi)
        };
        self.prefs.ui_scale = (scale * 100.0).round() / 100.0;
        self.apply_prefs(ctx);
    }

    /// Close a tab; with unsaved edits (and no `force`) ask first. Closing the last tab opens the start screen.
    pub(crate) fn close_workspace(&mut self, index: usize, force: bool) {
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

    /// Re-read a workspace's files. The old workspace is replaced only when every file loads.
    pub(crate) fn reload(&mut self, index: usize) {
        let workspace = &self.workspaces[index];
        if workspace.paths().len() != workspace.pane_count() {
            self.toast("The example has no files on disk. Open a comparison to reload.");
            return;
        }
        match model::reload_workspace(workspace) {
            Ok(fresh) => {
                self.workspaces[index] = fresh;
                if index == self.active {
                    self.schedule();
                } else {
                    let jobs = self.jobs.clone();
                    self.workspaces[index].schedule(&jobs);
                }
                self.toast("Reloaded from disk");
            }
            Err(e) => self.toast(format!("Reload failed, nothing was changed: {e}")),
        }
    }

    /// Save the modified panes of this workspace: one pane, or all of them. Panes without edits are
    /// never written. Stops at the first file that changed on disk and asks what to do.
    pub(crate) fn save_panes(&mut self, only: Option<usize>) {
        let outcome = match &mut self.workspace_mut().view {
            View::Files { panes, .. } => {
                let mut saved = 0;
                let mut outcome = Ok(0);
                for (index, pane) in panes.iter_mut().enumerate() {
                    if only.is_some_and(|o| o != index) || !pane.modified() {
                        continue;
                    }
                    match model::save_pane(pane) {
                        Ok(()) => saved += 1,
                        Err(e) => {
                            outcome = Err((index, e));
                            break;
                        }
                    }
                    outcome = Ok(saved);
                }
                outcome
            }
            _ => {
                self.toast("Folder comparisons have no edited file to save here.");
                return;
            }
        };
        match outcome {
            Ok(0) => self.toast("No changes to save"),
            Ok(_) => self.after_save(),
            Err((pane, e)) => self.finish_save(Err(e), pane),
        }
    }

    /// Report a save result; a file that changed on disk opens the overwrite dialog.
    pub(crate) fn finish_save(&mut self, result: Result<(), model::SaveError>, pane: usize) {
        match result {
            Ok(()) => self.after_save(),
            Err(model::SaveError::ChangedOnDisk(message)) => {
                self.conflict = Some(Conflict {
                    workspace: self.workspace().id,
                    pane,
                    message,
                });
            }
            Err(e) => self.toast(e.to_string()),
        }
    }

    fn after_save(&mut self) {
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

    /// The user chose to overwrite a file that changed on disk.
    pub(crate) fn overwrite_conflict(&mut self) {
        let Some(conflict) = self.conflict.take() else {
            return;
        };
        let Some(workspace) = self
            .workspaces
            .iter_mut()
            .find(|w| w.id == conflict.workspace)
        else {
            return;
        };
        let result = match &mut workspace.view {
            View::Files { panes, .. } => panes
                .get_mut(conflict.pane)
                .map_or(Ok(()), model::save_pane_overwrite),
            _ => Ok(()),
        };
        self.finish_save(result, conflict.pane);
    }

    /// Save every modified pane of one workspace.
    pub(crate) fn save_workspace(&mut self, id: u64) -> Result<(), String> {
        let Some(workspace) = self.workspaces.iter_mut().find(|w| w.id == id) else {
            return Ok(());
        };
        match &mut workspace.view {
            View::Files { panes, .. } => panes
                .iter_mut()
                .filter(|p| p.modified())
                .try_for_each(model::save_pane)
                .map_err(String::from),
            _ => Ok(()),
        }
    }

    /// The user answered the unsaved-changes dialog: `save` first, or discard.
    pub(crate) fn resolve_pending(&mut self, save: bool, ctx: &egui::Context) {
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
                    self.active = index;
                    self.reload(index);
                }
            }
            Pending::Quit => {
                self.quit_confirmed = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    /// Undo (`back`) or redo the last block action or typing step.
    pub(crate) fn undo(&mut self, back: bool) {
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
                self.refresh_comparison();
            }
            None => self.toast(if back {
                "Nothing to undo"
            } else {
                "Nothing to redo"
            }),
        }
    }

    pub(crate) fn navigate(&mut self, direction: i32) {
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

    pub(crate) fn open_selected_entry(&mut self) {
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
        if entry.links.iter().any(Option::is_some) {
            let message = format!(
                "{} is a symbolic link; qiff lists links but does not follow them.",
                entry.relative
            );
            self.toast(message);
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

    /// True (with a toast) when `pane` could not be decoded and must not be edited.
    pub(crate) fn refuse_read_only(&mut self, pane: usize) -> bool {
        let View::Files { panes, .. } = &self.workspace().view else {
            return false;
        };
        let Some(p) = panes.get(pane).filter(|p| p.read_only) else {
            return false;
        };
        let message = format!(
            "{} is read-only: some of its bytes could not be decoded.",
            p.label
        );
        self.toast(message);
        true
    }

    /// B06: block actions use line ranges from the last comparison. If a pane was edited since, refresh
    /// the comparison now and tell the caller to drop the action instead of editing the wrong lines.
    pub(crate) fn refuse_stale(&mut self) -> bool {
        let View::Files { panes, comparison } = &self.workspace().view else {
            return false;
        };
        let texts: Vec<&str> = panes.iter().map(|p| p.text.as_str()).collect();
        if comparison.matches_texts(&texts) {
            return false;
        }
        self.refresh_comparison();
        self.toast("The comparison was out of date and has been refreshed. Nothing was changed; try again.");
        true
    }

    /// Typing added or removed lines. Small files are re-compared right now so the panes never look
    /// misaligned; large ones are compared in the background at once (the editor maps old rows onto
    /// the new text meanwhile).
    pub(crate) fn after_structural_edit(&mut self) {
        let lines: usize = match &self.workspace().view {
            View::Files { panes, .. } => panes.iter().map(|p| p.editor.index.len()).sum(),
            _ => 0,
        };
        // About 20 ms of comparison work: more than that would stall typing.
        if lines <= 4_000 {
            self.refresh_comparison();
        } else {
            self.schedule();
        }
    }

    /// Recompute the comparison now, on this thread, so the next block action sees current ranges.
    /// The background job still runs after typing; this is for one-shot edits like block copies.
    pub(crate) fn refresh_comparison(&mut self) {
        let options = self.workspace().options.clone();
        let workspace = self.workspace_mut();
        let View::Files { panes, comparison } = &mut workspace.view else {
            return;
        };
        let owned: Vec<String> = panes.iter().map(|p| p.text.clone()).collect();
        *comparison = diff::compare_with(&owned, &options);
        // A fresh comparison matches the text exactly: nothing is stale any more.
        for pane in panes.iter_mut() {
            pane.editor.stale = None;
        }
        if workspace
            .selected_change
            .is_some_and(|c| c >= comparison.changes.len())
        {
            workspace.selected_change = comparison.changes.len().checked_sub(1);
        }
    }

    pub(crate) fn replace(&mut self, source: usize, destination: usize) {
        self.apply_block(source, destination, diff::Splice::Replace);
    }

    /// Copies the selected change from `source` into `destination`: replacing the destination's
    /// lines, or keeping both (source above or below). One undo step.
    pub(crate) fn apply_block(&mut self, source: usize, destination: usize, how: diff::Splice) {
        if self.refuse_read_only(destination) || self.refuse_stale() {
            return;
        }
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
                comparison.combine_block(&before, destination, change, source, how);
            panes[destination].touch();
            let (verb, tail) = match how {
                diff::Splice::Replace => ("Replaced", "with"),
                diff::Splice::SourceFirst => ("Inserted", "above the lines in"),
                diff::Splice::DestinationFirst => ("Inserted", "below the lines in"),
            };
            let title = match how {
                diff::Splice::Replace => format!(
                    "{verb} change {} in {} {tail} {}",
                    change + 1,
                    panes[destination].label,
                    panes[source].label
                ),
                _ => format!(
                    "{verb} change {} from {} {tail} {}",
                    change + 1,
                    panes[source].label,
                    panes[destination].label
                ),
            };
            workspace.record(destination, before, title.clone());
            title
        };
        self.toast(title);
        self.refresh_comparison();
    }

    /// Copies the selected change from `source` into every other pane as one undo step.
    pub(crate) fn copy_to_all(&mut self, source: usize) {
        if self.refuse_stale() {
            return;
        }
        let n = self.workspace().pane_count();
        let locked = match &self.workspace().view {
            View::Files { panes, .. } => panes
                .iter()
                .enumerate()
                .any(|(d, p)| d != source && p.read_only),
            _ => false,
        };
        if locked {
            self.toast("Some panes are read-only; nothing was copied.");
            return;
        }
        let title = {
            let workspace = self.workspace_mut();
            let Some(change) = workspace.selected_change else {
                return;
            };
            let View::Files { panes, comparison } = &mut workspace.view else {
                return;
            };
            let label = panes[source].label.clone();
            // Every destination is computed from the same comparison, so each range is valid.
            let mut steps = Vec::new();
            for d in (0..n).filter(|d| *d != source) {
                let before = std::mem::take(&mut panes[d].text);
                panes[d].text = comparison.replace_block(&before, d, change, source);
                panes[d].touch();
                steps.push((d, before));
            }
            let title = format!(
                "Copied change {} from {label} to all other panes",
                change + 1
            );
            for (i, (d, before)) in steps.into_iter().enumerate() {
                if i == 0 {
                    workspace.record(d, before, title.clone());
                } else {
                    workspace.record_joined(d, before, title.clone());
                }
            }
            title
        };
        self.toast(title);
        self.refresh_comparison();
    }

    /// Every pair compared on its own, recomputed only when the comparison changes.
    pub(crate) fn pair_matrix(&mut self) -> std::sync::Arc<crate::app::state::PairMatrix> {
        let id = self.workspace().id;
        let View::Files { panes, comparison } = &self.workspace().view else {
            return std::sync::Arc::default();
        };
        let revision = comparison.revision;
        if let Some((cached_id, cached_revision, matrix)) = &self.matrix_cache {
            if (*cached_id, *cached_revision) == (id, revision) {
                return matrix.clone();
            }
        }
        let texts: Vec<String> = panes.iter().map(|p| p.text.clone()).collect();
        let matrix = std::sync::Arc::new(diff::pair_matrix(&texts, &self.workspace().options));
        self.matrix_cache = Some((id, revision, matrix.clone()));
        matrix
    }

    /// Changes which panes are compared and how. Never edits any text.
    pub(crate) fn set_mode(&mut self, mode: diff::CompareMode) {
        let panes = self.workspace().pane_count();
        let mode = mode.clamped(panes);
        let workspace = self.workspace_mut();
        if workspace.options.mode == mode {
            return;
        }
        let from = workspace.options.mode;
        // Leaving a pair returns to what was shown before it, not to the pair itself.
        workspace.previous_mode = Some(from);
        workspace.options.mode = mode;
        workspace.selected_change = None;
        self.schedule();
    }

    /// Esc: leave a pair comparison and return to the mode before it.
    pub(crate) fn leave_pair(&mut self) {
        if let diff::CompareMode::Pair(..) = self.workspace().options.mode {
            let back = self
                .workspace()
                .previous_mode
                .filter(|m| !matches!(m, diff::CompareMode::Pair(..)))
                .unwrap_or(diff::CompareMode::Reference(0));
            self.set_mode(back);
        }
    }

    /// Moves a pane to a new position (drag a header, or swap two panes). Text is untouched.
    pub(crate) fn move_pane(&mut self, from: usize, to: usize) {
        let n = self.workspace().pane_count();
        if from >= n || to >= n || from == to {
            return;
        }
        let mut order: Vec<usize> = (0..n).collect();
        let moved = order.remove(from);
        order.insert(to, moved);
        self.workspace_mut().reorder_panes(&order);
        self.refresh_comparison();
        self.schedule();
    }

    pub(crate) fn swap_panes(&mut self, a: usize, b: usize) {
        let n = self.workspace().pane_count();
        if a >= n || b >= n || a == b {
            return;
        }
        let mut order: Vec<usize> = (0..n).collect();
        order.swap(a, b);
        self.workspace_mut().reorder_panes(&order);
        self.refresh_comparison();
        self.schedule();
    }

    pub(crate) fn drop_block(&mut self, change: usize, pane: usize) {
        if self.refuse_read_only(pane) || self.refuse_stale() {
            return;
        }
        let label = {
            let workspace = self.workspace_mut();
            let View::Files { panes, comparison } = &mut workspace.view else {
                return;
            };
            let before = std::mem::take(&mut panes[pane].text);
            panes[pane].text = comparison.delete_block(&before, pane, change);
            panes[pane].touch();
            let label = format!("Deleted change {} from {}", change + 1, panes[pane].label);
            workspace.record(pane, before, label.clone());
            workspace.focused_pane = pane;
            label
        };
        self.toast(label);
        self.refresh_comparison();
    }

    /// The change list rows, rebuilt only when the comparison changes (not every frame).
    pub(crate) fn change_rows(&mut self) -> std::sync::Arc<Vec<ChangeRow>> {
        let id = self.workspace().id;
        let View::Files { comparison, .. } = &self.workspace().view else {
            return std::sync::Arc::default();
        };
        let revision = comparison.revision;
        if let Some((cached_id, cached_revision, rows)) = &self.change_rows_cache {
            if (*cached_id, *cached_revision) == (id, revision) {
                return rows.clone();
            }
        }
        let rows = std::sync::Arc::new(Self::build_change_rows(comparison));
        self.change_rows_cache = Some((id, revision, rows.clone()));
        rows
    }

    fn build_change_rows(comparison: &diff::FileComparison) -> Vec<ChangeRow> {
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
}
