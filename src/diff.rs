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
    /// Changes with every comparison computed; lets callers cache what they derive from it (B20).
    pub revision: u64,
}

static REVISIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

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
        let mut lines = inclusive_lines(text);
        let mut replacement = self.replacement_lines(source, change);
        let (start, end) = (start.min(lines.len()), end.min(lines.len()));
        if !replacement.is_empty() {
            let dominant = dominant_ending(&lines);
            // A final line without an ending cannot be followed by more lines, nor precede them.
            if start > 0 && ending_of(&lines[start - 1]) == Ending::None {
                lines[start - 1].push_str(dominant.as_str());
            }
            let last = replacement.last_mut().expect("not empty");
            if ending_of(last) == Ending::None && end < lines.len() {
                last.push_str(dominant.as_str());
            }
        }
        lines.splice(start..end, replacement);
        lines.concat()
    }

    /// Removes this pane's lines for a change (meld's "delete chunk").
    pub fn delete_block(&self, text: &str, pane: usize, change: usize) -> String {
        if !self.replace_range_is_valid(pane, change) {
            return text.to_owned();
        }
        let (start, end) = self.changes[change].ranges[pane];
        let mut lines = inclusive_lines(text);
        let len = lines.len();
        lines.drain(start.min(len)..end.min(len));
        lines.concat()
    }

    pub fn replace_range_is_valid(&self, pane: usize, change: usize) -> bool {
        let Some(range) = self.changes.get(change).and_then(|c| c.ranges.get(pane)) else {
            return false;
        };
        self.original_lines.get(pane).is_some_and(|lines| {
            range.0 != usize::MAX && range.0 <= range.1 && range.1 <= lines.len()
        })
    }

    /// True when this comparison was built from exactly these pane texts. Block actions use its
    /// line ranges, so they must never run against a comparison of different text (B06).
    pub fn matches_texts(&self, texts: &[&str]) -> bool {
        texts.len() == self.original_lines.len()
            && texts.iter().zip(&self.original_lines).all(|(text, lines)| {
                let mut rest = *text;
                for line in lines {
                    match rest.strip_prefix(line.as_str()) {
                        Some(tail) => rest = tail,
                        None => return false,
                    }
                }
                rest.is_empty()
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

/// How a line ends. A document's last line may have no ending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Lf,
    CrLf,
    Cr,
    None,
}

impl Ending {
    pub fn as_str(self) -> &'static str {
        match self {
            Ending::Lf => "\n",
            Ending::CrLf => "\r\n",
            Ending::Cr => "\r",
            Ending::None => "",
        }
    }
}

/// Splits into (content, ending) pairs without losing a byte: `content + ending` over all
/// pairs is the original text. `\n`, `\r\n` and a lone `\r` end a line.
pub fn split_with_endings(text: &str) -> Vec<(&str, Ending)> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let (mut start, mut i) = (0, 0);
    while i < bytes.len() {
        let (ending, width) = match bytes[i] {
            b'\n' => (Ending::Lf, 1),
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => (Ending::CrLf, 2),
            b'\r' => (Ending::Cr, 1),
            _ => {
                i += 1;
                continue;
            }
        };
        lines.push((&text[start..i], ending));
        i += width;
        start = i;
    }
    if start < bytes.len() {
        lines.push((&text[start..], Ending::None));
    }
    lines
}

/// Line contents without their endings.
pub fn split_lines(text: &str) -> Vec<String> {
    split_with_endings(text)
        .into_iter()
        .map(|(content, _)| content.to_owned())
        .collect()
}

/// Whole lines, endings included.
fn inclusive_lines(text: &str) -> Vec<String> {
    split_with_endings(text)
        .into_iter()
        .map(|(content, ending)| format!("{content}{}", ending.as_str()))
        .collect()
}

fn ending_of(line: &str) -> Ending {
    split_with_endings(line)
        .last()
        .map_or(Ending::None, |(_, ending)| *ending)
}

/// The most common line ending in `lines`; LF when there is none.
fn dominant_ending(lines: &[String]) -> Ending {
    let mut counts = [0usize; 3];
    for line in lines {
        match ending_of(line) {
            Ending::Lf => counts[0] += 1,
            Ending::CrLf => counts[1] += 1,
            Ending::Cr => counts[2] += 1,
            Ending::None => {}
        }
    }
    match counts {
        [lf, crlf, cr] if crlf > lf && crlf >= cr => Ending::CrLf,
        [lf, _, cr] if cr > lf => Ending::Cr,
        _ => Ending::Lf,
    }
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
    compare_with(
        texts,
        &Options {
            ignore_blank,
            ignore_eol: false,
        },
    )
}

/// What counts as a difference. Options only classify rows; every line always keeps its row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub ignore_blank: bool,
    /// Treat `\n`, `\r\n` and `\r` (and a missing final newline) as equal.
    pub ignore_eol: bool,
}

pub fn compare_with(texts: &[String], options: &Options) -> FileComparison {
    let ignore_blank = options.ignore_blank;
    if texts.len() < 2 {
        return FileComparison::default();
    }
    let parsed: Vec<Vec<(&str, Ending)>> = texts.iter().map(|t| split_with_endings(t)).collect();
    let contents: Vec<Vec<String>> = parsed
        .iter()
        .map(|l| l.iter().map(|(c, _)| (*c).to_owned()).collect())
        .collect();
    // What is compared: the content, plus the ending unless line endings are ignored.
    let keys: Vec<Vec<String>> = parsed
        .iter()
        .map(|l| {
            l.iter()
                .map(|(c, e)| match options.ignore_eol {
                    true => (*c).to_owned(),
                    false => format!("{c}\u{1}{e:?}"),
                })
                .collect()
        })
        .collect();
    let lines: Vec<Vec<String>> = parsed
        .iter()
        .map(|l| {
            l.iter()
                .map(|(c, e)| format!("{c}{}", e.as_str()))
                .collect()
        })
        .collect();
    let pairs: Vec<Vec<PairRow>> = (0..texts.len())
        .map(|p| align_pair(&keys[0], &keys[p]))
        .collect();
    let base_len = keys[0].len();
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
        revision: REVISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        ..FileComparison::default()
    };
    let mut active: Option<usize> = None;
    for cells in ordered {
        let line_of = |pane: usize| {
            cells[pane]
                .as_ref()
                .and_then(|c| c.text.as_ref())
                .map(|(l, _)| *l)
        };
        let base_key = line_of(0).map(|l| keys[0][l].as_str());
        let base = line_of(0).map(|l| contents[0][l].as_str());
        let blank = |text: Option<&str>| text.is_none_or(|t| t.trim().is_empty());
        let changed = (1..texts.len()).any(|pane| {
            let other_key = line_of(pane).map(|l| keys[pane][l].as_str());
            let other = line_of(pane).map(|l| contents[pane][l].as_str());
            base_key != other_key && !(ignore_blank && blank(base) && blank(other))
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
            if let Some((line, _)) = &cell.text {
                let text = &contents[pane][*line];
                let same = base_key == Some(keys[pane][*line].as_str());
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
    /// This path is a file in one input and a folder (or link) in another.
    TypeMismatch,
    /// The entry could not be read; see [`Scan::errors`].
    Unreadable,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub relative: String,
    pub directory: bool,
    pub states: Vec<EntryState>,
    pub sizes: Vec<Option<u64>>,
    /// Which inputs have identical content: equal ids agree, `None` where the entry is missing,
    /// is a folder, or could not be read.
    pub groups: Vec<Option<u8>>,
    /// Where a symbolic link points, per input (links are listed, never followed).
    pub links: Vec<Option<String>>,
}

impl Entry {
    /// One line saying which inputs agree: "All equal", "D differs", "Two variants: A B | C D",
    /// "Only in C", "Type mismatch"... `labels` names the inputs (A, B, C, D).
    pub fn summary(&self, labels: &[String]) -> String {
        let name = |i: usize| labels.get(i).cloned().unwrap_or_else(|| i.to_string());
        let list = |ids: &[usize]| ids.iter().map(|i| name(*i)).collect::<Vec<_>>().join(" ");
        let present: Vec<usize> = (0..self.states.len())
            .filter(|i| self.states[*i] != EntryState::Added)
            .collect();
        let missing: Vec<usize> = (0..self.states.len())
            .filter(|i| self.states[*i] == EntryState::Added)
            .collect();
        if self.states.contains(&EntryState::TypeMismatch) {
            return "Type mismatch".into();
        }
        if self.states.contains(&EntryState::Unreadable) {
            return "Unreadable".into();
        }
        if present.len() == 1 && !missing.is_empty() {
            return format!("Only in {}", name(present[0]));
        }
        let variants = if self.directory {
            let dirty = self.states.contains(&EntryState::Modified);
            if missing.is_empty() && !dirty {
                "Identical".to_owned()
            } else if missing.is_empty() {
                "Contains changes".to_owned()
            } else {
                String::new()
            }
        } else {
            let mut classes: Vec<(u8, Vec<usize>)> = Vec::new();
            for i in &present {
                let Some(g) = self.groups[*i] else { continue };
                match classes.iter_mut().find(|(id, _)| *id == g) {
                    Some((_, members)) => members.push(*i),
                    None => classes.push((g, vec![*i])),
                }
            }
            match classes.len() {
                0 | 1 => {
                    if missing.is_empty() {
                        "All equal".to_owned()
                    } else {
                        format!("Equal in {}", list(&present))
                    }
                }
                2 if classes.iter().any(|(_, m)| m.len() == 1) && present.len() > 2 => {
                    let odd = classes
                        .iter()
                        .find(|(_, m)| m.len() == 1)
                        .map(|(_, m)| m[0])
                        .unwrap_or(0);
                    format!("{} differs", name(odd))
                }
                n => {
                    let words = ["Two", "Three", "Four"];
                    let groups = classes
                        .iter()
                        .map(|(_, m)| list(m))
                        .collect::<Vec<_>>()
                        .join(" | ");
                    format!(
                        "{} variants: {groups}",
                        words.get(n - 2).copied().unwrap_or("Many")
                    )
                }
            }
        };
        if missing.is_empty() || variants.is_empty() {
            if variants.is_empty() {
                format!("Missing in {}", list(&missing))
            } else {
                variants
            }
        } else {
            format!("{variants}; missing in {}", list(&missing))
        }
    }
}

/// Folder names left out of a scan unless the user changes the list.
pub const DEFAULT_HIDDEN_DIRS: [&str; 6] = [
    ".git",
    ".svn",
    ".hg",
    "target",
    "node_modules",
    "__pycache__",
];

#[derive(Clone, Debug)]
pub struct ScanOptions {
    pub ignore_blank: bool,
    /// Folders with these names are skipped. Files with these names are still listed.
    pub hidden_dirs: Vec<String>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            ignore_blank: false,
            hidden_dirs: DEFAULT_HIDDEN_DIRS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        }
    }
}

/// The result of scanning folders: entries in tree order, what was left out, and what failed.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub entries: Vec<Entry>,
    /// Folders skipped because of [`ScanOptions::hidden_dirs`].
    pub hidden: usize,
    /// One message per entry that could not be read; the scan carries on without it.
    pub errors: Vec<String>,
}

pub fn compare_directories(roots: &[PathBuf], ignore_blank: bool) -> io::Result<Vec<Entry>> {
    Ok(scan_directories(
        roots,
        &ScanOptions {
            ignore_blank,
            ..ScanOptions::default()
        },
    )
    .entries)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Dir,
    File,
    Link(String),
}

pub fn scan_directories(roots: &[PathBuf], options: &ScanOptions) -> Scan {
    let mut scan = Scan::default();
    let mut paths = BTreeMap::<String, Vec<Option<(PathBuf, Kind)>>>::new();
    for (pane, root) in roots.iter().enumerate() {
        walk(
            root,
            root,
            pane,
            roots.len(),
            options,
            &mut paths,
            &mut scan,
        );
    }
    let mut result = Vec::new();
    for (relative, locations) in paths {
        let present: Vec<bool> = locations.iter().map(Option::is_some).collect();
        let all_present = present.iter().all(|v| *v);
        let full: Vec<PathBuf> = locations
            .iter()
            .enumerate()
            .map(|(p, loc)| {
                loc.as_ref()
                    .map_or_else(|| roots[p].join(&relative), |(path, _)| path.clone())
            })
            .collect();
        let kinds: Vec<Option<&Kind>> = locations
            .iter()
            .map(|l| l.as_ref().map(|(_, k)| k))
            .collect();
        let first = kinds.iter().flatten().next().copied();
        let directory = kinds.iter().flatten().any(|k| **k == Kind::Dir);
        let links: Vec<Option<String>> = kinds
            .iter()
            .map(|k| match k {
                Some(Kind::Link(t)) => Some(t.clone()),
                _ => None,
            })
            .collect();
        let n = roots.len();
        let mut states = vec![EntryState::Added; n];
        let mut sizes = vec![None; n];
        let mut groups: Vec<Option<u8>> = vec![None; n];
        let same_kind = |a: &Kind, b: &Kind| {
            matches!(
                (a, b),
                (Kind::Dir, Kind::Dir) | (Kind::File, Kind::File) | (Kind::Link(_), Kind::Link(_))
            )
        };
        if kinds
            .iter()
            .flatten()
            .any(|k| !same_kind(k, first.expect("at least one is present")))
        {
            for pane in (0..n).filter(|p| present[*p]) {
                states[pane] = EntryState::TypeMismatch;
            }
        } else if directory {
            for pane in (0..n).filter(|p| present[*p]) {
                states[pane] = if all_present {
                    EntryState::Same
                } else {
                    EntryState::Modified
                };
            }
        } else {
            let mut next_group = 0u8;
            let mut unreadable = vec![false; n];
            for pane in (0..n).filter(|p| present[*p]) {
                if matches!(kinds[pane], Some(Kind::File)) {
                    sizes[pane] = fs::metadata(&full[pane]).ok().map(|m| m.len());
                }
                // Join the group of the first earlier input with equal content.
                let mut joined = None;
                for other in (0..pane).filter(|o| present[*o] && !unreadable[*o]) {
                    let equal = match (kinds[pane], kinds[other]) {
                        (Some(Kind::Link(a)), Some(Kind::Link(b))) => Ok(a == b),
                        _ => files_same(&full[pane], &full[other], options.ignore_blank),
                    };
                    match equal {
                        Ok(true) => {
                            joined = groups[other];
                            break;
                        }
                        Ok(false) => {}
                        Err(e) => {
                            scan.errors.push(format!("{}: {e}", full[pane].display()));
                            unreadable[pane] = true;
                            break;
                        }
                    }
                }
                if unreadable[pane] {
                    states[pane] = EntryState::Unreadable;
                } else {
                    groups[pane] = Some(joined.unwrap_or_else(|| {
                        next_group += 1;
                        next_group - 1
                    }));
                }
            }
            let classes: std::collections::HashSet<u8> = groups.iter().flatten().copied().collect();
            for pane in 0..n {
                if !present[pane] || states[pane] != EntryState::Added {
                    continue;
                }
                states[pane] = if classes.len() <= 1 && all_present {
                    EntryState::Same
                } else if classes.len() > 1 && all_present {
                    EntryState::Conflict
                } else {
                    EntryState::Modified
                };
            }
        }
        result.push(Entry {
            path: full[0].clone(),
            relative,
            directory,
            states,
            sizes,
            groups,
            links,
        });
    }
    // A folder that contains any difference is itself changed.
    let dirty: std::collections::HashSet<String> = result
        .iter()
        .filter(|e| !e.directory && e.states.iter().any(|s| *s != EntryState::Same))
        .flat_map(|e| {
            e.relative
                .match_indices('/')
                .map(|(i, _)| e.relative[..i].to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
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
    scan.entries = result;
    scan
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
    options: &ScanOptions,
    paths: &mut BTreeMap<String, Vec<Option<(PathBuf, Kind)>>>,
    scan: &mut Scan,
) {
    let listing = match fs::read_dir(current) {
        Ok(listing) => listing,
        Err(e) => {
            scan.errors.push(format!("{}: {e}", current.display()));
            return;
        }
    };
    let mut entries = Vec::new();
    for entry in listing {
        match entry {
            Ok(entry) => entries.push(entry),
            Err(e) => scan.errors.push(format!("{}: {e}", current.display())),
        }
    }
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = match fs::symlink_metadata(&path) {
            Ok(m) => m.file_type(),
            Err(e) => {
                scan.errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let kind = if file_type.is_symlink() {
            let target = fs::read_link(&path).map_or_else(
                |e| format!("(unreadable: {e})"),
                |t| t.display().to_string(),
            );
            Kind::Link(target)
        } else if file_type.is_dir() {
            // Name rules only hide folders: a plain file called `target` is still compared.
            if options.hidden_dirs.contains(&name) {
                scan.hidden += 1;
                continue;
            }
            Kind::Dir
        } else if file_type.is_file() {
            Kind::File
        } else {
            continue;
        };
        let relative = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let slots = paths.entry(relative).or_default();
        slots.resize(roots_len, None);
        let descend = kind == Kind::Dir;
        slots[pane] = Some((path.clone(), kind));
        if descend {
            walk(root, &path, pane, roots_len, options, paths, scan);
        }
    }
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
    fn copying_a_block_keeps_its_line_endings() {
        // B02: this used to give "a\nB\n".
        let c = compare(&["a\r\nb\r\n".into(), "a\r\nB\r\n".into()], false);
        assert_eq!(c.replacement_lines(1, 0), vec!["B\r\n"]);
        assert_eq!(c.replace_block("a\r\nb\r\n", 0, 0, 1), "a\r\nB\r\n");
        // Untouched lines keep their own endings in a mixed file.
        let c = compare(&["a\r\nb\nc\r".into(), "a\r\nB\nc\r".into()], false);
        assert_eq!(c.replace_block("a\r\nb\nc\r", 0, 0, 1), "a\r\nB\nc\r");
    }

    #[test]
    fn line_ending_only_differences_are_reported() {
        // B02: these all used to show "No differences".
        assert_eq!(
            compare(&["a\r\n".into(), "a\n".into()], false)
                .changes
                .len(),
            1
        );
        assert_eq!(compare(&["a\n".into(), "a".into()], false).changes.len(), 1);
        assert_eq!(
            compare(&["a\r".into(), "a\n".into()], false).changes.len(),
            1
        );
        let ignoring = Options {
            ignore_eol: true,
            ..Options::default()
        };
        for pair in [["a\r\n", "a\n"], ["a\n", "a"], ["a\r", "a\n"]] {
            let texts = [pair[0].to_owned(), pair[1].to_owned()];
            assert!(
                compare_with(&texts, &ignoring).changes.is_empty(),
                "{pair:?}"
            );
        }
    }

    #[test]
    fn copying_a_newline_into_an_empty_file_works() {
        // B02: A="", B="\n", copy B to A used to leave A empty.
        let c = compare(&["".into(), "\n".into()], false);
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.replace_block("", 0, 0, 1), "\n");
    }

    #[test]
    fn appending_after_a_last_line_without_ending_adds_the_destination_ending() {
        let c = compare(&["a\r\nb".into(), "a\r\nb\r\nc\r\n".into()], false);
        assert_eq!(c.replace_block("a\r\nb", 0, 0, 1), "a\r\nb\r\nc\r\n");
        // A source line with no ending placed before other lines takes the destination's ending.
        let c = compare(&["x\r\ny\r\n".into(), "q".into()], false);
        assert_eq!(c.replace_block("x\r\ny\r\n", 0, 0, 1), "q");
        let c = compare(&["one\r\ntwo\r\n".into(), "one\r\nnew".into()], false);
        let out = c.replace_block("one\r\ntwo\r\n", 0, 0, 1);
        assert_eq!(out, "one\r\nnew");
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
    fn a_comparison_knows_which_texts_it_was_built_from() {
        let texts = ["a\r\nb\n".to_owned(), "a\nb".to_owned()];
        let c = compare(&texts, false);
        assert!(c.matches_texts(&["a\r\nb\n", "a\nb"]));
        assert!(!c.matches_texts(&["a\r\nb\n", "a\nb\n"]), "extra text");
        assert!(!c.matches_texts(&["a\r\n", "a\nb"]), "missing text");
        assert!(!c.matches_texts(&["a\r\nb\n"]), "wrong pane count");
        assert!(compare(&["".into(), "".into()], false).matches_texts(&["", ""]));
        assert!(!FileComparison::default().matches_texts(&["x", "y"]));
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("qiff-scan-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn four(root: &Path) -> Vec<PathBuf> {
        let roots: Vec<PathBuf> = ["a", "b", "c", "d"].iter().map(|n| root.join(n)).collect();
        for r in &roots {
            fs::create_dir_all(r).unwrap();
        }
        roots
    }

    fn letters() -> Vec<String> {
        ["A", "B", "C", "D"].iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_file_and_a_folder_with_the_same_name_are_a_type_mismatch() {
        // B11: this used to read "Same".
        let root = scratch("mismatch");
        let roots = four(&root);
        fs::write(roots[0].join("x"), "file").unwrap();
        fs::create_dir(roots[1].join("x")).unwrap();
        let scan = scan_directories(&roots, &ScanOptions::default());
        let entry = scan.entries.iter().find(|e| e.relative == "x").unwrap();
        assert_eq!(entry.states[..2], [EntryState::TypeMismatch; 2]);
        assert_eq!(entry.states[2], EntryState::Added);
        assert_eq!(entry.summary(&letters()), "Type mismatch");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn status_says_which_versions_agree() {
        // B12: three equal and one different used to read "Differs" for all four.
        let root = scratch("groups");
        let roots = four(&root);
        let write = |name: &str, texts: [&str; 4]| {
            for (r, t) in roots.iter().zip(texts) {
                fs::write(r.join(name), t).unwrap();
            }
        };
        write("equal", ["x", "x", "x", "x"]);
        write("odd", ["x", "x", "x", "y"]);
        write("pairs", ["x", "x", "y", "y"]);
        write("three", ["x", "y", "z", "x"]);
        fs::write(roots[2].join("solo"), "x").unwrap();
        let scan = scan_directories(&roots, &ScanOptions::default());
        let say = |n: &str| {
            scan.entries
                .iter()
                .find(|e| e.relative == n)
                .unwrap()
                .summary(&letters())
        };
        assert_eq!(say("equal"), "All equal");
        assert_eq!(say("odd"), "D differs");
        assert_eq!(say("pairs"), "Two variants: A B | C D");
        assert_eq!(say("three"), "Three variants: A D | B | C");
        assert_eq!(say("solo"), "Only in C");
        let odd = scan.entries.iter().find(|e| e.relative == "odd").unwrap();
        assert_eq!(odd.groups, [Some(0), Some(0), Some(0), Some(1)]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn name_rules_hide_folders_only_and_are_counted() {
        // B13: a plain file called `target` was skipped too, silently.
        let root = scratch("hidden");
        let roots = four(&root);
        for r in &roots {
            fs::write(r.join("target"), "a file").unwrap();
            fs::create_dir(r.join("node_modules")).unwrap();
            fs::write(r.join("node_modules/dep.js"), "x").unwrap();
            fs::create_dir(r.join("src")).unwrap();
        }
        let scan = scan_directories(&roots, &ScanOptions::default());
        let names: Vec<_> = scan.entries.iter().map(|e| e.relative.as_str()).collect();
        assert_eq!(
            names,
            ["src", "target"],
            "the file named target is listed, the folder is not"
        );
        assert_eq!(scan.hidden, 4);
        let all = scan_directories(
            &roots,
            &ScanOptions {
                hidden_dirs: vec![],
                ..ScanOptions::default()
            },
        );
        assert!(all
            .entries
            .iter()
            .any(|e| e.relative == "node_modules/dep.js"));
        assert_eq!(all.hidden, 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_listed_with_their_targets_and_loops_are_not_followed() {
        use std::os::unix::fs::symlink;
        let root = scratch("links");
        let roots = four(&root);
        for r in &roots {
            fs::create_dir(r.join("dir")).unwrap();
            symlink(r.join("dir"), r.join("dir/loop")).unwrap(); // points at its own parent
            symlink("shared-target", r.join("link")).unwrap();
        }
        symlink("different", roots[3].join("link2")).unwrap();
        let scan = scan_directories(&roots, &ScanOptions::default());
        let link = scan.entries.iter().find(|e| e.relative == "link").unwrap();
        assert_eq!(link.links[0].as_deref(), Some("shared-target"));
        assert_eq!(link.summary(&letters()), "All equal");
        assert!(
            scan.entries.iter().any(|e| e.relative == "dir/loop"),
            "the loop is a leaf entry"
        );
        assert!(scan.errors.is_empty(), "{:?}", scan.errors);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn one_unreadable_entry_does_not_abort_the_scan() {
        // B14: `?` used to end the whole scan at the first error.
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("unreadable");
        let roots = four(&root);
        for r in &roots {
            fs::write(r.join("ok.txt"), "fine").unwrap();
        }
        let locked = roots[0].join("locked");
        fs::create_dir(&locked).unwrap();
        fs::write(locked.join("inside"), "x").unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        let scan = scan_directories(&roots, &ScanOptions::default());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if fs::read_dir(&locked).is_ok() && scan.errors.is_empty() {
            // Running as root: permissions are not enforced, nothing to check.
            fs::remove_dir_all(root).unwrap();
            return;
        }
        assert_eq!(scan.errors.len(), 1, "{:?}", scan.errors);
        assert!(
            scan.entries.iter().any(|e| e.relative == "ok.txt"),
            "the rest is still listed"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn every_comparison_has_its_own_revision() {
        let texts = ["a".to_owned(), "b".to_owned()];
        let (one, two) = (compare(&texts, false), compare(&texts, false));
        assert_ne!(one.revision, two.revision);
        assert_eq!(FileComparison::default().revision, 0);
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
