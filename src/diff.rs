use crate::align;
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
    /// Which variant of this row's text the pane has: equal ids hold equal text; `None` when missing.
    pub group: Option<u8>,
}

#[derive(Clone, Debug)]
pub struct DiffRow {
    pub cells: Vec<Cell>,
    pub change: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Change {
    pub row: usize,
    /// One past the last row of the hunk.
    pub row_end: usize,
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
    /// The mode this comparison was computed for.
    pub mode: CompareMode,
}

static REVISIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// How a hunk's source lines are combined with the destination's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Splice {
    /// The destination's lines are replaced.
    Replace,
    /// Source first, then the destination's own lines (insert above).
    SourceFirst,
    /// The destination's own lines, then the source's (insert below).
    DestinationFirst,
}

/// How two inputs relate: hunks that differ, and the share of lines that are equal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PairStat {
    pub hunks: usize,
    pub similarity: f32,
}

/// Every pair of inputs compared on its own (a plain two-way diff), for the A..D matrix.
pub fn pair_matrix(texts: &[String], options: &Options) -> Vec<Vec<Option<PairStat>>> {
    let n = texts.len();
    let mut matrix = vec![vec![None; n]; n];
    for i in 0..n {
        for j in 0..n {
            if i == j {
                continue;
            }
            if j < i {
                matrix[i][j] = matrix[j][i];
                continue;
            }
            let pair = [texts[i].clone(), texts[j].clone()];
            let c = compare_with(
                &pair,
                &Options {
                    mode: CompareMode::Reference(0),
                    ..options.clone()
                },
            );
            let rows = c.rows.len().max(1);
            let same = c.rows.iter().filter(|r| r.change.is_none()).count();
            matrix[i][j] = Some(PairStat {
                hunks: c.changes.len(),
                similarity: same as f32 / rows as f32,
            });
        }
    }
    matrix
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
        self.splice(text, destination, change, source, Splice::Replace)
    }

    /// Puts the source's lines of this hunk next to the destination's and keeps both
    /// (`SourceFirst` = insert above, `DestinationFirst` = insert below).
    pub fn combine_block(
        &self,
        text: &str,
        destination: usize,
        change: usize,
        source: usize,
        order: Splice,
    ) -> String {
        self.splice(text, destination, change, source, order)
    }

    fn splice(
        &self,
        text: &str,
        destination: usize,
        change: usize,
        source: usize,
        how: Splice,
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
        let (start, end) = (start.min(lines.len()), end.min(lines.len()));
        let mut replacement = self.replacement_lines(source, change);
        let own: Vec<String> = lines[start..end].to_vec();
        match how {
            Splice::Replace => {}
            Splice::SourceFirst => replacement.extend(own),
            Splice::DestinationFirst => {
                let mut both = own;
                both.append(&mut replacement);
                replacement = both;
            }
        }
        if !replacement.is_empty() {
            let dominant = dominant_ending(&lines);
            // A final line without an ending cannot be followed by more lines, nor precede them.
            if start > 0 && ending_of(&lines[start - 1]) == Ending::None {
                lines[start - 1].push_str(dominant.as_str());
            }
            // Inside the replacement too: a kept line without an ending that now has more after it.
            let last_index = replacement.len() - 1;
            for (i, line) in replacement.iter_mut().enumerate() {
                if ending_of(line) == Ending::None && (i < last_index || end < lines.len()) {
                    line.push_str(dominant.as_str());
                }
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

/// How whitespace is treated when lines are compared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whitespace {
    #[default]
    Exact,
    /// Ignore whitespace at the end of a line.
    Trailing,
    /// Treat any run of whitespace as one space; ignore trailing whitespace.
    Amount,
    /// Ignore every whitespace character.
    All,
}

/// Which panes are coloured against which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareMode {
    /// Every pane against the chosen one.
    Reference(usize),
    /// Exactly two panes; the others are carried along but not compared.
    Pair(usize, usize),
    /// Each pane against its neighbours (A-B-C-D).
    Chain,
    /// Identical variants share a group (`A | B C | D`).
    Groups,
}

impl Default for CompareMode {
    fn default() -> Self {
        CompareMode::Reference(0)
    }
}

impl CompareMode {
    /// A mode that is valid for `panes` inputs (indices in range, a pair of two different panes).
    pub fn clamped(self, panes: usize) -> CompareMode {
        match self {
            CompareMode::Reference(r) if r < panes => self,
            CompareMode::Pair(a, b) if a < panes && b < panes && a != b => self,
            CompareMode::Chain | CompareMode::Groups => self,
            _ => CompareMode::Reference(0),
        }
    }

    /// The panes a pane is compared with, in order of preference.
    fn candidates(self, pane: usize, panes: usize) -> Vec<usize> {
        match self {
            CompareMode::Reference(r) => {
                if pane == r {
                    Vec::new()
                } else {
                    vec![r]
                }
            }
            CompareMode::Pair(a, b) => {
                if pane == a {
                    vec![b]
                } else if pane == b {
                    vec![a]
                } else {
                    Vec::new()
                }
            }
            CompareMode::Chain => {
                let mut v = Vec::new();
                if pane > 0 {
                    v.push(pane - 1);
                }
                if pane + 1 < panes {
                    v.push(pane + 1);
                }
                v
            }
            CompareMode::Groups => (0..panes).filter(|p| *p != pane).collect(),
        }
    }

    /// Panes in the order they join the alignment: the ones being compared first.
    fn order(self, panes: usize) -> Vec<usize> {
        let first: Vec<usize> = match self {
            CompareMode::Reference(r) => vec![r],
            CompareMode::Pair(a, b) => vec![a, b],
            _ => Vec::new(),
        };
        first
            .iter()
            .copied()
            .chain((0..panes).filter(|p| !first.contains(p)))
            .collect()
    }

    /// Every pair of panes this mode compares.
    fn pairs(self, panes: usize) -> Vec<(usize, usize)> {
        match self {
            CompareMode::Reference(r) => (0..panes).filter(|p| *p != r).map(|p| (r, p)).collect(),
            CompareMode::Pair(a, b) => vec![(a, b)],
            CompareMode::Chain => (1..panes).map(|p| (p - 1, p)).collect(),
            CompareMode::Groups => (0..panes)
                .flat_map(|i| (i + 1..panes).map(move |j| (i, j)))
                .collect(),
        }
    }
}

/// Align every pane with the others and colour against pane A.
pub fn compare(texts: &[String], ignore_blank: bool) -> FileComparison {
    compare_with(
        texts,
        &Options {
            ignore_blank,
            ..Options::default()
        },
    )
}

/// What counts as a difference. Options only classify rows; every line always keeps its row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub ignore_blank: bool,
    /// Treat `\n`, `\r\n` and `\r` (and a missing final newline) as equal.
    pub ignore_eol: bool,
    pub whitespace: Whitespace,
    pub ignore_case: bool,
    /// Regular expressions; text they match is ignored (removed before comparing).
    pub filters: Vec<String>,
    pub mode: CompareMode,
}

impl Options {
    /// True when anything makes the comparison looser than exact.
    pub fn is_filtered(&self) -> bool {
        self.ignore_blank
            || self.ignore_eol
            || self.whitespace != Whitespace::Exact
            || self.ignore_case
            || !self.filters.is_empty()
    }

    /// Short names of the active filters, for the status bar.
    pub fn active_filters(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.ignore_eol {
            v.push("line endings".to_owned());
        }
        match self.whitespace {
            Whitespace::Exact => {}
            Whitespace::Trailing => v.push("trailing whitespace".to_owned()),
            Whitespace::Amount => v.push("amount of whitespace".to_owned()),
            Whitespace::All => v.push("all whitespace".to_owned()),
        }
        if self.ignore_blank {
            v.push("blank lines".to_owned());
        }
        if self.ignore_case {
            v.push("case".to_owned());
        }
        for f in &self.filters {
            v.push(format!("/{f}/"));
        }
        v
    }

    /// Patterns that are not valid regular expressions.
    pub fn invalid_filters(&self) -> Vec<String> {
        self.filters
            .iter()
            .filter(|f| regex::Regex::new(f).is_err())
            .cloned()
            .collect()
    }
}

/// What a line is compared as, once the ignore options are applied.
fn normalise(content: &str, ending: Ending, options: &Options, filters: &[regex::Regex]) -> String {
    let mut text = std::borrow::Cow::Borrowed(content);
    for filter in filters {
        if filter.is_match(&text) {
            text = std::borrow::Cow::Owned(filter.replace_all(&text, "").into_owned());
        }
    }
    let mut text = match options.whitespace {
        Whitespace::Exact => text.into_owned(),
        Whitespace::Trailing => text.trim_end().to_owned(),
        Whitespace::Amount => text.split_whitespace().collect::<Vec<_>>().join(" "),
        Whitespace::All => text.chars().filter(|c| !c.is_whitespace()).collect(),
    };
    if options.ignore_case {
        text = text.to_lowercase();
    }
    // The ending comes after a separator the aligner's similarity ignores.
    if !options.ignore_eol {
        text.push('\u{1}');
        text.push_str(&format!("{ending:?}"));
    }
    text
}

pub fn compare_with(texts: &[String], options: &Options) -> FileComparison {
    let cancel = align::Cancel::new(
        std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        Some(std::time::Instant::now() + std::time::Duration::from_secs(10)),
    );
    compare_cancellable(texts, options, &cancel).unwrap_or_default()
}

/// Like [`compare_with`], but stops early (returning `None`) when `cancel` is cancelled.
pub fn compare_cancellable(
    texts: &[String],
    options: &Options,
    cancel: &align::Cancel,
) -> Option<FileComparison> {
    let panes = texts.len();
    if panes < 2 {
        return Some(FileComparison::default());
    }
    let mode = options.mode.clamped(panes);
    let parsed: Vec<Vec<(&str, Ending)>> = texts.iter().map(|t| split_with_endings(t)).collect();
    let contents: Vec<Vec<&str>> = parsed
        .iter()
        .map(|l| l.iter().map(|(c, _)| *c).collect())
        .collect();
    let filters: Vec<regex::Regex> = options
        .filters
        .iter()
        .filter_map(|f| regex::Regex::new(f).ok())
        .collect();
    let keys: Vec<Vec<String>> = parsed
        .iter()
        .map(|l| {
            l.iter()
                .map(|(c, e)| normalise(c, *e, options, &filters))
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
    // A pair comparison must equal a plain two-file diff, so it skips the refinement pass.
    let refine = !matches!(mode, CompareMode::Pair(..));
    let alignment = align::align(&keys, &mode.order(panes), refine, cancel)?;
    let key_at =
        |pane: usize, row: &align::Row| row.lines[pane].map(|i| keys[pane][i as usize].as_str());
    let blank = |pane: usize, row: &align::Row| {
        row.lines[pane].is_none_or(|i| contents[pane][i as usize].trim().is_empty())
    };
    let differ = |a: usize, b: usize, row: &align::Row| {
        key_at(a, row) != key_at(b, row)
            && !(options.ignore_blank && blank(a, row) && blank(b, row))
    };
    let pairs = mode.pairs(panes);
    let mut differing: Vec<bool> = alignment
        .rows
        .iter()
        .map(|row| pairs.iter().any(|(a, b)| differ(*a, *b, row)))
        .collect();
    // Rows holding none of the compared panes' lines (other panes' extras in a pair comparison)
    // belong to a hunk only when it continues on both sides of them.
    if let CompareMode::Pair(a, b) = mode {
        let neutral = |row: &align::Row| row.lines[a].is_none() && row.lines[b].is_none();
        let mut previous: Option<bool> = None;
        let mut pending: Vec<usize> = Vec::new();
        for (index, row) in alignment.rows.iter().enumerate() {
            if neutral(row) {
                pending.push(index);
                continue;
            }
            if previous == Some(true) && differing[index] {
                for held in pending.drain(..) {
                    differing[held] = true;
                }
            }
            pending.clear();
            previous = Some(differing[index]);
        }
    }
    let mut result = FileComparison {
        original_lines: lines,
        revision: REVISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        mode,
        ..FileComparison::default()
    };
    let candidates: Vec<Vec<usize>> = (0..panes).map(|p| mode.candidates(p, panes)).collect();
    // Lines of each pane seen so far: a hunk's range for a pane starts here, even when it is empty.
    let mut seen = vec![0usize; panes];
    let mut open: Option<usize> = None;
    for (index, row) in alignment.rows.iter().enumerate() {
        let change = if differing[index] {
            if open.is_none() {
                result.changes.push(Change {
                    row: index,
                    row_end: index,
                    ranges: seen.iter().map(|s| (*s, *s)).collect(),
                });
                open = Some(result.changes.len() - 1);
            }
            open
        } else {
            open = None;
            None
        };
        // Variant groups among the panes that have a line here.
        let mut group_keys: Vec<&str> = Vec::new();
        let groups: Vec<Option<u8>> = (0..panes)
            .map(|p| {
                key_at(p, row).map(|k| match group_keys.iter().position(|g| *g == k) {
                    Some(i) => i as u8,
                    None => {
                        group_keys.push(k);
                        (group_keys.len() - 1) as u8
                    }
                })
            })
            .collect();
        let mut cells = Vec::with_capacity(panes);
        for pane in 0..panes {
            let group = groups[pane];
            let Some(line) = row.lines[pane] else {
                cells.push(Cell {
                    text: None,
                    line: None,
                    state: CellState::Missing,
                    spans: Vec::new(),
                    group,
                });
                continue;
            };
            let text = contents[pane][line as usize];
            let partner = change.and_then(|_| {
                candidates[pane]
                    .iter()
                    .copied()
                    .find(|q| differ(pane, *q, row))
            });
            let (state, spans) = match partner {
                None => (CellState::Same, Vec::new()),
                Some(q) => match row.lines[q] {
                    None => (CellState::Added, Vec::new()),
                    Some(other) => (
                        CellState::Modified,
                        word_spans(contents[q][other as usize], text),
                    ),
                },
            };
            cells.push(Cell {
                text: Some(text.to_owned()),
                line: Some(line as usize),
                state,
                spans,
                group,
            });
        }
        for pane in 0..panes {
            if row.lines[pane].is_some() {
                seen[pane] += 1;
            }
        }
        if let Some(c) = change {
            let hunk = &mut result.changes[c];
            hunk.row_end = index + 1;
            for pane in 0..panes {
                hunk.ranges[pane].1 = seen[pane];
            }
        }
        result.rows.push(DiffRow { cells, change });
    }
    Some(result)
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
