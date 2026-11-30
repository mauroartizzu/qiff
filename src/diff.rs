use similar::{ChangeTag, TextDiff};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    Same,
    Modified,
    Added,
    Missing,
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub text: Option<String>,
    pub line: Option<usize>,
    pub state: CellState,
    pub spans: Vec<(usize, usize)>,
}

#[derive(Clone, Debug)]
pub struct DiffRow {
    pub cells: Vec<Cell>,
    pub change: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Change {
    pub row: usize,
    pub ranges: Vec<(usize, usize)>,
}

#[derive(Clone, Debug, Default)]
pub struct FileComparison {
    pub rows: Vec<DiffRow>,
    pub changes: Vec<Change>,
    /// Original, unaligned lines keep replacement indices independent of display.
    pub original_lines: Vec<Vec<String>>,
}

impl FileComparison {
    pub fn next_change(&self, current: Option<usize>, direction: i32) -> Option<usize> {
        if self.changes.is_empty() {
            return None;
        }
        match (current, direction < 0) {
            (None, true) => Some(self.changes.len() - 1),
            (None, false) => Some(0),
            (Some(0), true) => Some(self.changes.len() - 1),
            (Some(i), true) => Some(i - 1),
            (Some(i), false) => Some((i + 1) % self.changes.len()),
        }
    }

    pub fn replacement_lines(&self, pane: usize, change: usize) -> Vec<String> {
        if !self.replace_range_is_valid(pane, change) {
            return Vec::new();
        }
        let Some(c) = self.changes.get(change) else {
            return Vec::new();
        };
        let (start, end) = c.ranges.get(pane).copied().unwrap_or((0, 0));
        self.original_lines
            .get(pane)
            .and_then(|lines| lines.get(start..end))
            .unwrap_or(&[])
            .to_vec()
    }

    pub fn replace_block(
        &self,
        text: &str,
        destination: usize,
        change: usize,
        source: usize,
    ) -> String {
        if !self.replace_range_is_valid(destination, change)
            || !self.replace_range_is_valid(source, change)
        {
            return text.to_owned();
        }
        let Some(c) = self.changes.get(change) else {
            return text.to_owned();
        };
        let (start, end) = c.ranges.get(destination).copied().unwrap_or((0, 0));
        let trailing_newline = text.ends_with('\n');
        let mut lines = split_lines(text);
        let replacement = self.replacement_lines(source, change);
        lines.splice(start.min(lines.len())..end.min(lines.len()), replacement);
        let mut result = lines.join("\n");
        if trailing_newline && !result.ends_with('\n') {
            result.push('\n');
        }
        result
    }

    /// Removes this pane's lines for a change (meld's "delete chunk").
    pub fn delete_block(&self, text: &str, pane: usize, change: usize) -> String {
        if !self.replace_range_is_valid(pane, change) {
            return text.to_owned();
        }
        let (start, end) = self.changes[change].ranges[pane];
        let mut lines = split_lines(text);
        lines.drain(start.min(lines.len())..end.min(lines.len()));
        let mut result = lines.join("\n");
        if text.ends_with('\n') && !result.is_empty() {
            result.push('\n');
        }
        result
    }

    pub fn replace_range_is_valid(&self, pane: usize, change: usize) -> bool {
        let Some(range) = self.changes.get(change).and_then(|c| c.ranges.get(pane)) else {
            return false;
        };
        self.original_lines.get(pane).is_some_and(|lines| {
            range.0 != usize::MAX && range.0 <= range.1 && range.1 <= lines.len()
        })
    }

    pub fn rows_text(&self, pane: usize) -> String {
        self.rows
            .iter()
            .filter_map(|r| r.cells.get(pane))
            .filter_map(|c| c.text.as_deref())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|s| s.strip_suffix('\r').unwrap_or(s).to_owned())
        .collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

#[derive(Clone, Debug)]
struct PairCell {
    text: Option<(usize, String)>,
    range: (usize, usize),
}
#[derive(Clone, Debug)]
struct PairRow {
    base: Option<(usize, String)>,
    cells: Vec<PairCell>,
}

fn align_pair(base: &[String], other: &[String]) -> Vec<PairRow> {
    // Every line takes part in the alignment, so every line gets a row. "Ignore blank lines" only
    // changes how a row is classified (see `compare`), never which rows exist (B10).
    let base_indices: Vec<usize> = (0..base.len()).collect();
    let other_indices: Vec<usize> = (0..other.len()).collect();
    let base_lines: Vec<&str> = base_indices.iter().map(|i| base[*i].as_str()).collect();
    let other_lines: Vec<&str> = other_indices.iter().map(|i| other[*i].as_str()).collect();
    let base_boundary = |index: usize| base_indices.get(index).copied().unwrap_or(base.len());
    let other_boundary = |index: usize| other_indices.get(index).copied().unwrap_or(other.len());
    let mut pairs = Vec::new();
    // Positions come from running cursors, not from each op's own indices: `similar` can report
    // stale positions on Delete/Insert ops (B01).
    let (mut old_index, mut new_index) = (0, 0);
    for operation in TextDiff::from_slices(&base_lines, &other_lines).ops() {
        use similar::DiffOp;
        let (this_old, this_new) = (old_index, new_index);
        old_index += operation.old_range().len();
        new_index += operation.new_range().len();
        let (old_index, new_index) = (this_old, this_new);
        match *operation {
            DiffOp::Equal { len, .. } => {
                for offset in 0..len {
                    let a = base_indices[old_index + offset];
                    let b = other_indices[new_index + offset];
                    let text = base[a].clone();
                    pairs.push(PairRow {
                        base: Some((a, text.clone())),
                        cells: vec![
                            PairCell {
                                text: Some((a, text.clone())),
                                range: (a, a + 1),
                            },
                            PairCell {
                                text: Some((b, text)),
                                range: (b, b + 1),
                            },
                        ],
                    });
                }
            }
            DiffOp::Delete { old_len, .. } => {
                let destination = other_boundary(new_index);
                for offset in 0..old_len {
                    let a = base_indices[old_index + offset];
                    let text = base[a].clone();
                    pairs.push(PairRow {
                        base: Some((a, text.clone())),
                        cells: vec![
                            PairCell {
                                text: Some((a, text)),
                                range: (a, a + 1),
                            },
                            PairCell {
                                text: None,
                                range: (destination, destination),
                            },
                        ],
                    });
                }
            }
            DiffOp::Insert { new_len, .. } => {
                let anchor = base_boundary(old_index);
                for offset in 0..new_len {
                    let b = other_indices[new_index + offset];
                    pairs.push(PairRow {
                        base: None,
                        cells: vec![
                            PairCell {
                                text: None,
                                range: (anchor, anchor),
                            },
                            PairCell {
                                text: Some((b, other[b].clone())),
                                range: (b, b + 1),
                            },
                        ],
                    });
                }
            }
            DiffOp::Replace {
                old_len, new_len, ..
            } => {
                let old_end = base_boundary(old_index + old_len);
                let new_end = other_boundary(new_index + new_len);
                for offset in 0..old_len.max(new_len) {
                    let a = (offset < old_len).then(|| base_indices[old_index + offset]);
                    let b = (offset < new_len).then(|| other_indices[new_index + offset]);
                    pairs.push(PairRow {
                        base: a.map(|line| (line, base[line].clone())),
                        cells: vec![
                            PairCell {
                                text: a.map(|line| (line, base[line].clone())),
                                range: a.map_or((old_end, old_end), |line| (line, line + 1)),
                            },
                            PairCell {
                                text: b.map(|line| (line, other[line].clone())),
                                range: b.map_or((new_end, new_end), |line| (line, line + 1)),
                            },
                        ],
                    });
                }
            }
        }
    }
    pairs
}

/// Align every pane against the first. Each base-line anchor owns one row,
/// followed by any rows inserted immediately before that base line.
pub fn compare(texts: &[String], ignore_blank: bool) -> FileComparison {
    if texts.len() < 2 {
        return FileComparison::default();
    }
    let lines: Vec<Vec<String>> = texts.iter().map(|text| split_lines(text)).collect();
    let pairs: Vec<Vec<PairRow>> = (0..texts.len())
        .map(|p| align_pair(&lines[0], &lines[p]))
        .collect();
    let base_len = lines[0].len();
    // Per pane: pair rows grouped by base anchor, and the next real line boundary at each anchor (linear, not a scan per anchor).
    let buckets: Vec<Vec<Vec<&PairRow>>> = pairs
        .iter()
        .map(|pair| {
            let mut buckets = vec![Vec::new(); base_len + 1];
            for row in pair {
                let anchor = row
                    .base
                    .as_ref()
                    .map(|(line, _)| *line)
                    .unwrap_or(row.cells[0].range.0);
                if anchor <= base_len {
                    buckets[anchor].push(row);
                }
            }
            buckets
        })
        .collect();
    let boundaries: Vec<Vec<usize>> = pairs
        .iter()
        .enumerate()
        .map(|(pane, pair)| {
            let based: Vec<(usize, usize)> = pair
                .iter()
                .filter_map(|row| {
                    row.base
                        .as_ref()
                        .map(|(line, _)| (*line, row.cells[1].range.0))
                })
                .collect();
            let mut k = 0;
            (0..=base_len)
                .map(|anchor| {
                    while based.get(k).is_some_and(|b| b.0 < anchor) {
                        k += 1;
                    }
                    based
                        .get(k)
                        .map(|b| b.1)
                        .unwrap_or(lines[pane].len())
                        .min(lines[pane].len())
                })
                .collect()
        })
        .collect();
    let mut ordered: Vec<Vec<Option<PairCell>>> = Vec::new();
    for anchor in 0..=base_len {
        let mut insertions: Vec<Vec<Option<PairCell>>> = Vec::new();
        let mut bases: Vec<Option<Option<PairCell>>> = Vec::new();
        for pane in 0..pairs.len() {
            let mut inserted = Vec::new();
            let mut base = None;
            for row in &buckets[pane][anchor] {
                if row.base.is_some() {
                    base = Some(row.cells.last().cloned());
                } else {
                    inserted.push(row.cells.last().cloned());
                }
            }
            // Fill absent alignment cells with the next real line boundary.
            while inserted.len() < insertions.iter().map(Vec::len).max().unwrap_or(0) {
                let boundary = boundaries[pane][anchor];
                inserted.push(Some(PairCell {
                    text: None,
                    range: (boundary, boundary),
                }));
            }
            insertions.push(inserted);
            bases.push(base);
        }
        let count = insertions.iter().map(Vec::len).max().unwrap_or(0);
        for ordinal in 0..count {
            let cells = (0..texts.len())
                .map(|pane| {
                    if let Some(cell) = insertions[pane].get(ordinal).cloned().flatten() {
                        return Some(cell);
                    }
                    let boundary = if pane == 0 {
                        anchor
                    } else {
                        boundaries[pane][anchor]
                    };
                    Some(PairCell {
                        text: None,
                        range: (boundary, boundary),
                    })
                })
                .collect();
            ordered.push(cells);
        }
        if bases.iter().any(Option::is_some) {
            let cells = (0..texts.len())
                .map(|pane| {
                    if let Some(cell) = bases[pane].clone().flatten() {
                        return Some(cell);
                    }
                    let boundary = if pane == 0 {
                        anchor
                    } else {
                        boundaries[pane][anchor]
                    };
                    Some(PairCell {
                        text: None,
                        range: (boundary, boundary),
                    })
                })
                .collect();
            ordered.push(cells);
        }
    }
    let mut result = FileComparison {
        original_lines: lines.clone(),
        ..FileComparison::default()
    };
    let mut active: Option<usize> = None;
    for cells in ordered {
        let base = cells[0]
            .as_ref()
            .and_then(|cell| cell.text.as_ref())
            .map(|(_, text)| text.as_str());
        let blank = |text: Option<&str>| text.is_none_or(|t| t.trim().is_empty());
        let changed = (1..texts.len()).any(|pane| {
            let other = cells[pane]
                .as_ref()
                .and_then(|cell| cell.text.as_ref())
                .map(|(_, text)| text.as_str());
            base != other && !(ignore_blank && blank(base) && blank(other))
        });
        let change = if changed {
            match active {
                Some(index) => Some(index),
                None => {
                    result.changes.push(Change {
                        row: result.rows.len(),
                        ranges: vec![(usize::MAX, 0); texts.len()],
                    });
                    let index = result.changes.len() - 1;
                    active = Some(index);
                    Some(index)
                }
            }
        } else {
            active = None;
            None
        };
        let mut row = Vec::new();
        for (pane, cell) in cells.iter().enumerate() {
            let Some(cell) = cell else {
                continue;
            };
            if let Some(change) = change {
                let range = &mut result.changes[change].ranges[pane];
                *range = if range.0 == usize::MAX {
                    cell.range
                } else {
                    (range.0.min(cell.range.0), range.1.max(cell.range.1))
                };
            }
            if let Some((line, text)) = &cell.text {
                let same = base == Some(text.as_str());
                let state = if change.is_none() || same {
                    CellState::Same
                } else if base.is_none() {
                    CellState::Added
                } else {
                    CellState::Modified
                };
                let spans = if change.is_some() && !same {
                    word_spans(base.unwrap_or(""), text)
                } else {
                    Vec::new()
                };
                row.push(Cell {
                    text: Some(text.clone()),
                    line: Some(*line),
                    state,
                    spans,
                });
            } else {
                row.push(Cell {
                    text: None,
                    line: None,
                    state: CellState::Missing,
                    spans: Vec::new(),
                });
            }
        }
        result.rows.push(DiffRow { cells: row, change });
    }
    result
}

fn word_spans(a: &str, b: &str) -> Vec<(usize, usize)> {
    if a == b {
        return Vec::new();
    }
    let diff = TextDiff::from_words(a, b);
    let mut byte = 0;
    let mut spans = Vec::new();
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            ChangeTag::Equal => byte += len,
            ChangeTag::Insert => {
                spans.push((byte, byte + len));
                byte += len;
            }
            ChangeTag::Delete => {}
        }
    }
    spans
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryState {
    Same,
    Modified,
    Added,
    Conflict,
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub relative: String,
    pub directory: bool,
    pub states: Vec<EntryState>,
    pub sizes: Vec<Option<u64>>,
}

pub fn compare_directories(roots: &[PathBuf], ignore_blank: bool) -> io::Result<Vec<Entry>> {
    let mut paths = BTreeMap::<String, Vec<Option<PathBuf>>>::new();
    for (pane, root) in roots.iter().enumerate() {
        walk(root, root, pane, roots.len(), &mut paths)?;
    }
    let mut result = Vec::new();
    for (relative, locations) in paths {
        let full: Vec<PathBuf> = locations
            .iter()
            .enumerate()
            .map(|(p, path)| path.clone().unwrap_or_else(|| roots[p].join(&relative)))
            .collect();
        let present: Vec<bool> = locations.iter().map(Option::is_some).collect();
        let directory = locations.iter().flatten().any(|p| p.is_dir());
        let mut states = Vec::new();
        let mut sizes = Vec::new();
        for (pane, path) in full.iter().enumerate() {
            sizes.push(if present[pane] && !directory {
                fs::metadata(path).ok().map(|m| m.len())
            } else {
                None
            });
            if !present[pane] {
                states.push(EntryState::Added);
                continue;
            }
            if directory {
                states.push(if present.iter().all(|v| *v) {
                    EntryState::Same
                } else {
                    EntryState::Modified
                });
                continue;
            }
            let same = (0..full.len())
                .filter(|other| present[*other])
                .all(|other| files_same(path, &full[other], ignore_blank).unwrap_or(false));
            states.push(if same && present.iter().all(|v| *v) {
                EntryState::Same
            } else if !same && present.iter().all(|v| *v) {
                EntryState::Conflict
            } else {
                EntryState::Modified
            });
        }
        result.push(Entry {
            path: full[0].clone(),
            relative,
            directory,
            states,
            sizes,
        });
    }
    // A folder that contains any difference is itself changed.
    let dirty: std::collections::HashSet<&str> = result
        .iter()
        .filter(|e| !e.directory && e.states.iter().any(|s| *s != EntryState::Same))
        .flat_map(|e| e.relative.match_indices('/').map(|(i, _)| &e.relative[..i]))
        .collect();
    let dirty: std::collections::HashSet<String> = dirty.into_iter().map(str::to_owned).collect();
    for entry in result
        .iter_mut()
        .filter(|e| e.directory && dirty.contains(&e.relative))
    {
        for state in &mut entry.states {
            if *state == EntryState::Same {
                *state = EntryState::Modified;
            }
        }
    }
    // Tree order: each folder directly followed by its contents, folders before files.
    result.sort_by(|a, b| tree_key(a).cmp(&tree_key(b)));
    Ok(result)
}

fn tree_key(entry: &Entry) -> Vec<(bool, &str)> {
    let parts: Vec<&str> = entry.relative.split('/').collect();
    let last = parts.len() - 1;
    parts
        .into_iter()
        .enumerate()
        .map(|(i, part)| (i == last && !entry.directory, part))
        .collect()
}

fn walk(
    root: &Path,
    current: &Path,
    pane: usize,
    roots_len: usize,
    paths: &mut BTreeMap<String, Vec<Option<PathBuf>>>,
) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(current)?.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches!(
            name.as_str(),
            ".git" | ".svn" | ".hg" | "target" | "node_modules" | "__pycache__"
        ) {
            continue;
        }
        let file_type = fs::symlink_metadata(&path)?.file_type();
        if file_type.is_symlink() {
            continue;
        }
        if !file_type.is_dir() && !file_type.is_file() {
            continue;
        }
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let slots = paths.entry(relative).or_default();
        slots.resize(roots_len, None);
        slots[pane] = Some(path.clone());
        if file_type.is_dir() {
            walk(root, &path, pane, roots_len, paths)?;
        }
    }
    Ok(())
}

fn files_same(a: &Path, b: &Path, ignore_blank: bool) -> io::Result<bool> {
    if a == b {
        return Ok(true);
    }
    let (left_meta, right_meta) = (fs::metadata(a)?, fs::metadata(b)?);
    if !left_meta.is_file() || !right_meta.is_file() {
        return Ok(left_meta.is_dir() && right_meta.is_dir());
    }
    if left_meta.len() != right_meta.len() && !ignore_blank {
        return Ok(false);
    }
    let (mut left, mut right) = (fs::File::open(a)?, fs::File::open(b)?);
    let (mut blank_left, mut blank_right) = (String::new(), String::new());
    loop {
        let (mut left_chunk, mut right_chunk) = ([0u8; 4096], [0u8; 4096]);
        let left_count = std::io::Read::read(&mut left, &mut left_chunk)?;
        let right_count = std::io::Read::read(&mut right, &mut right_chunk)?;
        if ignore_blank {
            blank_left.extend(
                left_chunk[..left_count]
                    .iter()
                    .map(|byte| char::from(*byte)),
            );
            blank_right.extend(
                right_chunk[..right_count]
                    .iter()
                    .map(|byte| char::from(*byte)),
            );
        } else if left_chunk[..left_count] != right_chunk[..right_count] {
            return Ok(false);
        }
        if left_count == 0 && right_count == 0 {
            break;
        }
    }
    if ignore_blank {
        let normalize = |text: &str| {
            text.lines()
                .filter(|line| !line.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        };
        Ok(normalize(&blank_left) == normalize(&blank_right))
    } else {
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aligned_replacement_keeps_context() {
        let c = compare(
            &[
                "one\ntwo\nthree".into(),
                "one\nTWO\nTHREE\nextra\nthree".into(),
            ],
            false,
        );
        assert!(!c.changes.is_empty());
        let output = c.replace_block("one\ntwo\nthree", 0, 0, 1);
        assert!(output.contains("TWO"));
        assert!(output.ends_with("three"));
    }
    #[test]
    fn block_can_be_deleted() {
        let c = compare(&["a\nb\nc\n".into(), "a\nX\nY\nc\n".into()], false);
        assert_eq!(c.delete_block("a\nX\nY\nc\n", 1, 0), "a\nc\n");
        assert_eq!(c.delete_block("a\nb\nc\n", 0, 0), "a\nc\n");
    }
    #[test]
    fn blank_lines_can_be_ignored() {
        let c = compare(&["one\n\ntwo\n".into(), "one\ntwo\n".into()], true);
        assert_eq!(c.changes.len(), 0);
    }
    #[test]
    fn four_way_additions_and_modifications() {
        let c = compare(
            &[
                "a\nb\nc".into(),
                "a\nB\nc".into(),
                "a\nb\nc\nd".into(),
                "a\nx\nb\nc".into(),
            ],
            false,
        );
        assert!(!c.rows.is_empty());
        assert!(c.changes.iter().all(|change| change.ranges.len() == 4));
        assert!(c
            .changes
            .iter()
            .all(
                |change| c.original_lines.iter().enumerate().all(|(p, lines)| {
                    let (start, end) = change.ranges[p];
                    start <= end && end <= lines.len()
                })
            ));
        let texts = ["a\nb\nc", "a\nB\nc", "a\nb\nc\nd", "a\nx\nb\nc"];
        for change in 0..c.changes.len() {
            for source in 0..4 {
                for (destination, text) in texts.iter().enumerate() {
                    let applied = c.replace_block(text, destination, change, source);
                    assert!(
                        !applied.is_empty(),
                        "source {source}, destination {destination}, change {change}"
                    );
                }
            }
        }
        let insertion = c
            .rows
            .iter()
            .position(|row| row.cells[3].text.as_deref() == Some("x"))
            .unwrap();
        let base = c
            .rows
            .iter()
            .position(|row| row.cells[0].text.as_deref() == Some("b"))
            .unwrap();
        assert!(
            insertion < base,
            "an insertion must be displayed before its base-line anchor"
        );
    }
    #[test]
    fn insertion_can_be_copied_without_dropping_context() {
        let c = compare(&["start\nend\n".into(), "start\nnew\nend\n".into()], false);
        assert_eq!(
            c.replace_block("start\nend\n", 0, 0, 1),
            "start\nnew\nend\n",
            "rows: {:#?}; changes: {:#?}; original: {:#?}",
            c.rows,
            c.changes,
            c.original_lines
        );
    }
    #[test]
    fn eof_addition_can_be_copied() {
        let c = compare(&["a\nb".into(), "a\nb\nc\nd".into()], false);
        assert_eq!(c.replace_block("a\nb", 0, 0, 1), "a\nb\nc\nd");
    }
    #[test]
    fn deletion_can_be_copied() {
        let c = compare(&["a\nb\nc".into(), "a\nc".into()], false);
        assert_eq!(c.replace_block("a\nb\nc", 0, 0, 1), "a\nc");
    }
    #[test]
    fn multiline_unequal_replacement_preserves_original_indices() {
        let c = compare(
            &[
                "a\nold one\nold two\nz".into(),
                "a\nnew one\nnew two\nextra\nz".into(),
            ],
            false,
        );
        assert_eq!(
            c.replace_block("a\nold one\nold two\nz", 0, 0, 1),
            "a\nnew one\nnew two\nextra\nz",
            "rows: {:#?}; changes: {:#?}",
            c.rows,
            c.changes
        );
    }
    #[test]
    fn crlf_content_is_split_without_carriage_returns() {
        let c = compare(&["a\r\nb\r\n".into(), "a\r\nB\r\n".into()], false);
        assert_eq!(c.replacement_lines(1, 0), vec!["B"]);
        assert_eq!(c.replace_block("a\r\nb\r\n", 0, 0, 1), "a\nB\n");
    }
    #[test]
    fn directory_comparison_tracks_missing_nested_binary_and_normalized_files() {
        let root = std::env::temp_dir().join(format!("qiff-folder-test-{}", std::process::id()));
        let (a, b, c, d) = (
            root.join("a"),
            root.join("b"),
            root.join("c"),
            root.join("d"),
        );
        for folder in [&a, &b, &c, &d] {
            fs::create_dir_all(folder.join("nested")).unwrap();
        }
        for folder in [&a, &b, &c, &d] {
            fs::write(folder.join("same.txt"), b"same\r\n").unwrap();
        }
        fs::write(a.join("nested/changed.txt"), b"old\n").unwrap();
        fs::write(b.join("nested/changed.txt"), b"new\n").unwrap();
        fs::write(c.join("nested/changed.txt"), b"old\n").unwrap();
        fs::write(d.join("nested/changed.txt"), b"other\n").unwrap();
        fs::write(a.join("only-a.txt"), b"a\n").unwrap();
        fs::write(a.join("binary.bin"), [0, 1, 2]).unwrap();
        fs::write(b.join("binary.bin"), [0, 1, 3]).unwrap();
        fs::write(c.join("binary.bin"), [0, 1, 2]).unwrap();
        fs::write(d.join("binary.bin"), [0, 1, 3]).unwrap();
        let entries =
            compare_directories(&[a.clone(), b.clone(), c.clone(), d.clone()], false).unwrap();
        let entry = |name: &str| entries.iter().find(|entry| entry.relative == name).unwrap();
        assert!(entry("same.txt")
            .states
            .iter()
            .all(|state| *state == EntryState::Same));
        assert!(entry("nested/changed.txt")
            .states
            .iter()
            .all(|state| *state == EntryState::Conflict));
        assert_eq!(
            entry("only-a.txt").states,
            vec![
                EntryState::Modified,
                EntryState::Added,
                EntryState::Added,
                EntryState::Added
            ]
        );
        assert_eq!(entry("binary.bin").states[0], EntryState::Conflict);
        assert_eq!(
            entry("nested").states,
            vec![EntryState::Modified; 4],
            "a folder with a changed file is changed"
        );
        let order: Vec<_> = entries.iter().map(|e| e.relative.as_str()).collect();
        assert_eq!(
            order,
            [
                "nested",
                "nested/changed.txt",
                "binary.bin",
                "only-a.txt",
                "same.txt"
            ],
            "tree order, folders first"
        );
        fs::write(root.join("blank-a"), b"a\n\nb\r\n").unwrap();
        fs::write(root.join("blank-b"), b"a\r\nb\n").unwrap();
        assert!(files_same(&root.join("blank-a"), &root.join("blank-b"), true).unwrap());
        assert!(!files_same(&root.join("blank-a"), &root.join("blank-b"), false).unwrap());
        let boundary_left = format!("{}\n\nlast", "x".repeat(4095));
        let boundary_right = format!("{}\nlast", "x".repeat(4095));
        fs::write(root.join("boundary-a"), boundary_left).unwrap();
        fs::write(root.join("boundary-b"), boundary_right).unwrap();
        assert!(files_same(&root.join("boundary-a"), &root.join("boundary-b"), true).unwrap());
        assert!(!files_same(&root.join("boundary-a"), &root.join("boundary-b"), false).unwrap());
        let utf_left = format!("{}é\n\nlast", "x".repeat(4095));
        let utf_right = format!("{}é\nlast", "x".repeat(4095));
        fs::write(root.join("utf-a"), utf_left).unwrap();
        fs::write(root.join("utf-b"), utf_right).unwrap();
        assert!(files_same(&root.join("utf-a"), &root.join("utf-b"), true).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rows_keep_each_panes_lines_in_order() {
        // B01: `similar` reported stale positions here and pane B's rows came out as [1, 0].
        let c = compare(&["a\n\n".into(), "\n\n".into()], false);
        let order: Vec<usize> = c.rows.iter().filter_map(|r| r.cells[1].line).collect();
        assert_eq!(order, [0, 1]);
    }
    #[test]
    fn ignored_blank_lines_still_get_rows() {
        // B10: blank lines used to vanish from the rows, so numbers and highlights drifted.
        let texts = ["one\n\ntwo\n".into(), "one\ntwo\n".into()];
        let c = compare(&texts, true);
        assert!(c.changes.is_empty());
        let a: Vec<usize> = c.rows.iter().filter_map(|r| r.cells[0].line).collect();
        assert_eq!(a, [0, 1, 2], "pane A's blank line keeps its row");
        assert!(c.rows.iter().all(|r| r.change.is_none()));
        let c = compare(&["a\n\nb\n".into(), "a\n\nB\n".into()], true);
        assert_eq!(c.changes.len(), 1, "real differences are still found");
    }
    #[test]
    fn empty_and_single_inputs_are_safe() {
        assert!(compare(&[], false).rows.is_empty());
        assert!(compare(&["one".into()], false).rows.is_empty());
        assert!(compare(&[String::new(), String::new()], false)
            .changes
            .is_empty());
        assert_eq!(
            compare(&[String::new(), "new\nlast".into()], false).replace_block("", 0, 0, 1),
            "new\nlast"
        );
    }

    #[test]
    fn unchanged_four_way_comparison_has_no_changes() {
        let c = compare(
            &["a\nb".into(), "a\nb".into(), "a\nb".into(), "a\nb".into()],
            false,
        );
        assert!(c.changes.is_empty(), "identical rows: {:#?}", c.rows);
        assert_eq!(c.rows_text(0), "a\nb");
    }
}
