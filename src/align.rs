//! N-way line alignment (plan section 4.1/4.2). No GUI dependency.
//!
//! The result is a list of rows; each row holds, per pane, the index of the line that sits there
//! (or nothing). Every pane's lines appear exactly once and in order. Which panes are *different*
//! in a row is decided later, by the comparison mode; alignment does not depend on a reference.
//!
//! Method: panes are added one at a time to a profile that starts as the first pane. A new line
//! matches a row if it equals *any* line already in that row. Unique lines anchor first (patience),
//! then gaps are solved by dynamic programming that prefers exact matches over merely similar
//! lines, with a size cap and a Myers fallback. Unmatched lines in a gap are paired by position so
//! a rewritten block shows side by side.

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Instant,
};

/// Stops a comparison that is no longer wanted (`cancelled`) or has run too long (`out_of_time`).
/// After the deadline the aligner finishes with cheap positional pairing instead of failing.
#[derive(Clone, Default)]
pub struct Cancel {
    flag: Option<Arc<AtomicBool>>,
    deadline: Option<Instant>,
}

impl Cancel {
    pub fn none() -> Self {
        Cancel::default()
    }
    pub fn new(flag: Arc<AtomicBool>, deadline: Option<Instant>) -> Self {
        Cancel {
            flag: Some(flag),
            deadline,
        }
    }
    pub fn cancelled(&self) -> bool {
        self.flag
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Relaxed))
    }
    pub fn out_of_time(&self) -> bool {
        self.deadline.is_some_and(|d| Instant::now() >= d)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Per pane: the index of its line in this row.
    pub lines: Vec<Option<u32>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Alignment {
    pub rows: Vec<Row>,
}

/// Largest gap (profile rows x new lines) solved with the similarity-aware DP.
const DP_CELLS: usize = 1_500_000;
/// Lines whose token overlap reaches this are treated as "the same line, edited".
const SIMILAR: f32 = 0.5;
const EXACT_SCORE: i32 = 4;
const SIMILAR_SCORE: i32 = 2;
/// Refinement re-aligns each pane once; skip it for very large inputs.
const REFINE_LINES: usize = 60_000;

/// Aligns the panes. `keys[p][i]` is the (already normalised) text of line `i` of pane `p`;
/// `order` is the sequence in which panes join the profile (it must list every pane once); `refine`
/// adds the realign-each-pane pass for three or more panes.
/// Returns `None` only when cancelled.
pub fn align(
    keys: &[Vec<String>],
    order: &[usize],
    refine: bool,
    cancel: &Cancel,
) -> Option<Alignment> {
    let panes = keys.len();
    let mut ctx = Context::new(keys);
    let first = *order.first()?;
    let mut rows: Vec<PRow> = (0..keys[first].len())
        .map(|i| {
            let mut lines = vec![None; panes];
            lines[first] = Some(i as u32);
            PRow {
                lines,
                ids: vec![ctx.ids[first][i]],
            }
        })
        .collect();
    for &pane in &order[1..] {
        if cancel.cancelled() {
            return None;
        }
        rows = ctx.add_pane(rows, pane, cancel);
    }
    let total: usize = keys.iter().map(Vec::len).sum();
    // Refinement may change how the first panes line up with each other, so a pair comparison,
    // which must equal a plain two-file diff, skips it.
    if refine && panes >= 3 && total <= REFINE_LINES {
        for &pane in order {
            if cancel.cancelled() {
                return None;
            }
            if cancel.out_of_time() {
                break;
            }
            let without = ctx.remove_pane(&rows, pane);
            let again = ctx.add_pane(without, pane, cancel);
            if ctx.score(&again) > ctx.score(&rows) {
                rows = again;
            }
        }
    }
    if cancel.cancelled() {
        return None;
    }
    Some(Alignment {
        rows: rows.into_iter().map(|r| Row { lines: r.lines }).collect(),
    })
}

/// A profile row: where each pane's line is, plus the distinct line ids it contains.
#[derive(Clone)]
struct PRow {
    lines: Vec<Option<u32>>,
    ids: Vec<u32>,
}

enum Op {
    Pair(usize, usize),
    Del(usize),
    Ins(usize),
}

struct Context<'a> {
    /// Interned id of every line, per pane.
    ids: Vec<Vec<u32>>,
    texts: Vec<&'a str>,
    tokens: Vec<Option<Vec<u32>>>,
    token_ids: HashMap<&'a str, u32>,
}

impl<'a> Context<'a> {
    fn new(keys: &'a [Vec<String>]) -> Self {
        let mut interned: HashMap<&str, u32> = HashMap::new();
        let mut texts: Vec<&str> = Vec::new();
        let ids = keys
            .iter()
            .map(|pane| {
                pane.iter()
                    .map(|line| {
                        *interned.entry(line.as_str()).or_insert_with(|| {
                            texts.push(line.as_str());
                            (texts.len() - 1) as u32
                        })
                    })
                    .collect()
            })
            .collect();
        let tokens = vec![None; texts.len()];
        Context {
            ids,
            texts,
            tokens,
            token_ids: HashMap::new(),
        }
    }

    /// Sorted distinct tokens of a line: words and single punctuation marks.
    fn tokens_of(&mut self, id: u32) -> &[u32] {
        if self.tokens[id as usize].is_none() {
            // Anything after \u{1} (the line ending) is for exact matching only, not similarity.
            let text = self.texts[id as usize].split('\u{1}').next().unwrap_or("");
            let mut found: Vec<u32> = Vec::new();
            let mut start = None;
            let mut push = |token: &'a str, ids: &mut HashMap<&'a str, u32>| {
                let next = ids.len() as u32;
                found.push(*ids.entry(token).or_insert(next));
            };
            for (i, c) in text.char_indices() {
                if c.is_alphanumeric() || c == '_' {
                    start.get_or_insert(i);
                } else {
                    if let Some(s) = start.take() {
                        push(&text[s..i], &mut self.token_ids);
                    }
                    if !c.is_whitespace() {
                        push(&text[i..i + c.len_utf8()], &mut self.token_ids);
                    }
                }
            }
            if let Some(s) = start {
                push(&text[s..], &mut self.token_ids);
            }
            found.sort_unstable();
            found.dedup();
            self.tokens[id as usize] = Some(found);
        }
        self.tokens[id as usize].as_deref().unwrap_or(&[])
    }

    /// Jaccard overlap of two lines' tokens, 0..=1.
    fn similarity(&mut self, a: u32, b: u32) -> f32 {
        if a == b {
            return 1.0;
        }
        self.tokens_of(a);
        self.tokens_of(b);
        let (x, y) = (
            self.tokens[a as usize].as_deref().unwrap_or(&[]),
            self.tokens[b as usize].as_deref().unwrap_or(&[]),
        );
        if x.is_empty() || y.is_empty() {
            return 0.0;
        }
        let (mut i, mut j, mut shared) = (0, 0, 0usize);
        while i < x.len() && j < y.len() {
            match x[i].cmp(&y[j]) {
                std::cmp::Ordering::Equal => {
                    shared += 1;
                    i += 1;
                    j += 1;
                }
                std::cmp::Ordering::Less => i += 1,
                std::cmp::Ordering::Greater => j += 1,
            }
        }
        shared as f32 / (x.len() + y.len() - shared) as f32
    }

    fn row_similarity(&mut self, row: &PRow, id: u32) -> f32 {
        let ids = row.ids.clone();
        ids.into_iter()
            .map(|r| self.similarity(r, id))
            .fold(0.0, f32::max)
    }

    /// Joins `pane` to the profile.
    fn add_pane(&mut self, profile: Vec<PRow>, pane: usize, cancel: &Cancel) -> Vec<PRow> {
        let seq: Vec<u32> = self.ids[pane].clone();
        let mut ops = Vec::new();
        self.solve(
            &profile,
            &seq,
            (0, profile.len()),
            (0, seq.len()),
            &mut ops,
            cancel,
        );
        let ops = pair_runs(ops);
        let mut out: Vec<PRow> = Vec::with_capacity(ops.len());
        let width = profile
            .first()
            .map_or_else(|| self.ids.len(), |r| r.lines.len());
        let mut rows: Vec<Option<PRow>> = profile.into_iter().map(Some).collect();
        for op in ops {
            match op {
                Op::Pair(r, s) => {
                    let mut row = rows[r].take().expect("each row once");
                    row.lines[pane] = Some(s as u32);
                    if !row.ids.contains(&seq[s]) {
                        row.ids.push(seq[s]);
                    }
                    out.push(row);
                }
                Op::Del(r) => out.push(rows[r].take().expect("each row once")),
                Op::Ins(s) => {
                    let mut lines = vec![None; width];
                    lines[pane] = Some(s as u32);
                    out.push(PRow {
                        lines,
                        ids: vec![seq[s]],
                    });
                }
            }
        }
        out
    }

    /// The profile without `pane`; rows that held only its lines disappear.
    fn remove_pane(&self, rows: &[PRow], pane: usize) -> Vec<PRow> {
        rows.iter()
            .filter_map(|row| {
                let mut lines = row.lines.clone();
                lines[pane] = None;
                let ids: Vec<u32> = {
                    let mut ids: Vec<u32> = Vec::new();
                    for (p, line) in lines.iter().enumerate() {
                        if let Some(i) = line {
                            let id = self.ids[p][*i as usize];
                            if !ids.contains(&id) {
                                ids.push(id);
                            }
                        }
                    }
                    ids
                };
                (!ids.is_empty()).then_some(PRow { lines, ids })
            })
            .collect()
    }

    /// How well the rows line up: exact matches count most, similar lines a little.
    fn score(&mut self, rows: &[PRow]) -> i64 {
        let mut total = 0i64;
        for row in rows {
            let present: Vec<u32> = row
                .lines
                .iter()
                .enumerate()
                .filter_map(|(p, l)| l.map(|i| self.ids[p][i as usize]))
                .collect();
            for (i, a) in present.iter().enumerate() {
                for b in &present[i + 1..] {
                    total += if a == b {
                        EXACT_SCORE as i64
                    } else if self.similarity(*a, *b) >= SIMILAR {
                        SIMILAR_SCORE as i64
                    } else {
                        0
                    };
                }
            }
        }
        total
    }

    fn solve(
        &mut self,
        profile: &[PRow],
        seq: &[u32],
        (mut r0, mut r1): (usize, usize),
        (mut s0, mut s1): (usize, usize),
        ops: &mut Vec<Op>,
        cancel: &Cancel,
    ) {
        while r0 < r1 && s0 < s1 && profile[r0].ids.contains(&seq[s0]) {
            ops.push(Op::Pair(r0, s0));
            r0 += 1;
            s0 += 1;
        }
        let mut tail = Vec::new();
        while r0 < r1 && s0 < s1 && profile[r1 - 1].ids.contains(&seq[s1 - 1]) {
            r1 -= 1;
            s1 -= 1;
            tail.push(Op::Pair(r1, s1));
        }
        if r0 == r1 {
            ops.extend((s0..s1).map(Op::Ins));
        } else if s0 == s1 {
            ops.extend((r0..r1).map(Op::Del));
        } else {
            let anchors = anchors(profile, seq, (r0, r1), (s0, s1));
            if anchors.is_empty() {
                self.solve_gap(profile, seq, (r0, r1), (s0, s1), ops, cancel);
            } else {
                let (mut r, mut s) = (r0, s0);
                for (ar, a_s) in anchors {
                    self.solve(profile, seq, (r, ar), (s, a_s), ops, cancel);
                    ops.push(Op::Pair(ar, a_s));
                    r = ar + 1;
                    s = a_s + 1;
                }
                self.solve(profile, seq, (r, r1), (s, s1), ops, cancel);
            }
        }
        ops.extend(tail.into_iter().rev());
    }

    /// A gap with no unique anchors: dynamic programming when small, otherwise Myers on exact ids.
    fn solve_gap(
        &mut self,
        profile: &[PRow],
        seq: &[u32],
        (r0, r1): (usize, usize),
        (s0, s1): (usize, usize),
        ops: &mut Vec<Op>,
        cancel: &Cancel,
    ) {
        let (m, n) = (r1 - r0, s1 - s0);
        if m * n > DP_CELLS || cancel.out_of_time() {
            let shared: std::collections::HashSet<u32> = seq[s0..s1].iter().copied().collect();
            if !profile[r0..r1]
                .iter()
                .any(|r| r.ids.iter().any(|id| shared.contains(id)))
            {
                // Nothing in common: no diff to compute, pairing by position happens afterwards.
                ops.extend((r0..r1).map(Op::Del));
                ops.extend((s0..s1).map(Op::Ins));
                return;
            }
            let old: Vec<u32> = profile[r0..r1].iter().map(|r| r.ids[0]).collect();
            let limit = Instant::now() + std::time::Duration::from_secs(2);
            for op in similar::capture_diff_slices_deadline(
                similar::Algorithm::Myers,
                &old,
                &seq[s0..s1],
                Some(cancel.deadline.map_or(limit, |d| d.min(limit))),
            ) {
                match op {
                    similar::DiffOp::Equal {
                        old_index,
                        new_index,
                        len,
                    } => ops
                        .extend((0..len).map(|k| Op::Pair(r0 + old_index + k, s0 + new_index + k))),
                    similar::DiffOp::Delete {
                        old_index, old_len, ..
                    } => ops.extend((0..old_len).map(|k| Op::Del(r0 + old_index + k))),
                    similar::DiffOp::Insert {
                        new_index, new_len, ..
                    } => ops.extend((0..new_len).map(|k| Op::Ins(s0 + new_index + k))),
                    similar::DiffOp::Replace {
                        old_index,
                        old_len,
                        new_index,
                        new_len,
                    } => {
                        ops.extend((0..old_len).map(|k| Op::Del(r0 + old_index + k)));
                        ops.extend((0..new_len).map(|k| Op::Ins(s0 + new_index + k)));
                    }
                }
            }
            return;
        }
        // weight[i][j]: what pairing row i with line j is worth.
        let mut weight = vec![0i32; m * n];
        for i in 0..m {
            let row = &profile[r0 + i];
            for j in 0..n {
                let id = seq[s0 + j];
                weight[i * n + j] = if row.ids.contains(&id) {
                    EXACT_SCORE
                } else if self.row_similarity(row, id) >= SIMILAR {
                    SIMILAR_SCORE
                } else {
                    0
                };
            }
        }
        let width = n + 1;
        let mut best = vec![0i32; (m + 1) * width];
        for i in 1..=m {
            for j in 1..=n {
                let paired = best[(i - 1) * width + j - 1] + weight[(i - 1) * n + j - 1];
                best[i * width + j] = paired
                    .max(best[(i - 1) * width + j])
                    .max(best[i * width + j - 1]);
            }
        }
        let (mut i, mut j) = (m, n);
        let mut reversed = Vec::new();
        while i > 0 || j > 0 {
            let here = best[i * width + j];
            if i > 0 && j > 0 {
                let w = weight[(i - 1) * n + j - 1];
                if w > 0 && here == best[(i - 1) * width + j - 1] + w {
                    reversed.push(Op::Pair(r0 + i - 1, s0 + j - 1));
                    i -= 1;
                    j -= 1;
                    continue;
                }
            }
            if i > 0 && here == best[(i - 1) * width + j] {
                reversed.push(Op::Del(r0 + i - 1));
                i -= 1;
            } else {
                reversed.push(Op::Ins(s0 + j - 1));
                j -= 1;
            }
        }
        ops.extend(reversed.into_iter().rev());
    }
}

/// Lines that occur exactly once on each side of the gap, in the longest consistent order.
fn anchors(
    profile: &[PRow],
    seq: &[u32],
    (r0, r1): (usize, usize),
    (s0, s1): (usize, usize),
) -> Vec<(usize, usize)> {
    let mut in_profile: HashMap<u32, (u32, usize)> = HashMap::new();
    for (r, row) in profile.iter().enumerate().take(r1).skip(r0) {
        for id in &row.ids {
            let entry = in_profile.entry(*id).or_insert((0, r));
            entry.0 += 1;
        }
    }
    let mut in_seq: HashMap<u32, (u32, usize)> = HashMap::new();
    for (s, id) in seq.iter().enumerate().take(s1).skip(s0) {
        let entry = in_seq.entry(*id).or_insert((0, s));
        entry.0 += 1;
    }
    let mut pairs: Vec<(usize, usize)> = in_profile
        .iter()
        .filter(|(_, (count, _))| *count == 1)
        .filter_map(|(id, (_, r))| match in_seq.get(id) {
            Some((1, s)) => Some((*r, *s)),
            _ => None,
        })
        .collect();
    pairs.sort_unstable();
    // Longest strictly increasing run of `s` (patience sorting).
    let mut tails: Vec<usize> = Vec::new(); // index into pairs of the best tail per length
    let mut previous: Vec<Option<usize>> = vec![None; pairs.len()];
    for (k, (_, s)) in pairs.iter().enumerate() {
        let at = tails.partition_point(|t| pairs[*t].1 < *s);
        if at > 0 {
            previous[k] = Some(tails[at - 1]);
        }
        if at == tails.len() {
            tails.push(k);
        } else {
            tails[at] = k;
        }
    }
    let mut result = Vec::new();
    let mut cursor = tails.last().copied();
    while let Some(k) = cursor {
        result.push(pairs[k]);
        cursor = previous[k];
    }
    result.reverse();
    // Rows must also strictly increase (two ids of one row can anchor to different lines).
    result.dedup_by_key(|(r, _)| *r);
    result
}

/// Between matches, pair the i-th unmatched row with the i-th unmatched line, so a rewritten block
/// shows side by side; leftovers stay as deletions or insertions.
fn pair_runs(ops: Vec<Op>) -> Vec<Op> {
    let mut out = Vec::with_capacity(ops.len());
    let (mut dels, mut inss): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let flush = |dels: &mut Vec<usize>, inss: &mut Vec<usize>, out: &mut Vec<Op>| {
        let common = dels.len().min(inss.len());
        for k in 0..common {
            out.push(Op::Pair(dels[k], inss[k]));
        }
        out.extend(dels.drain(..).skip(common).map(Op::Del));
        out.extend(inss.drain(..).skip(common).map(Op::Ins));
        dels.clear();
        inss.clear();
    };
    for op in ops {
        match op {
            Op::Del(r) => dels.push(r),
            Op::Ins(s) => inss.push(s),
            pair => {
                flush(&mut dels, &mut inss, &mut out);
                out.push(pair);
            }
        }
    }
    flush(&mut dels, &mut inss, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(panes: &[&str]) -> Vec<Vec<String>> {
        panes
            .iter()
            .map(|p| {
                p.split('/')
                    .filter(|s| !s.is_empty())
                    .map(|s| s.trim().to_owned())
                    .collect()
            })
            .collect()
    }

    fn run(panes: &[&str]) -> (Vec<Vec<String>>, Alignment) {
        let k = keys(panes);
        let order: Vec<usize> = (0..k.len()).collect();
        let a = align(&k, &order, true, &Cancel::none()).unwrap();
        (k, a)
    }

    /// The text in each pane of each row, `-` where the pane has no line.
    fn show(k: &[Vec<String>], a: &Alignment) -> Vec<Vec<String>> {
        a.rows
            .iter()
            .map(|row| {
                row.lines
                    .iter()
                    .enumerate()
                    .map(|(p, l)| l.map_or("-".to_owned(), |i| k[p][i as usize].clone()))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_plans_four_version_fixture_aligns_bar_and_mode_across_panes() {
        let (k, a) = run(&[
            "start / mode = 1 / end",
            "start / foo / bar / mode = 2 / end",
            "start / bar / mode = 2 / end",
            "start / mode = 3 / end",
        ]);
        let rows = show(&k, &a);
        let row_of = |pane: usize, text: &str| rows.iter().position(|r| r[pane] == text).unwrap();
        assert_eq!(
            row_of(1, "bar"),
            row_of(2, "bar"),
            "B and C share the bar row: {rows:#?}"
        );
        assert_eq!(
            row_of(1, "mode = 2"),
            row_of(2, "mode = 2"),
            "and the mode = 2 row"
        );
        assert_eq!(
            row_of(3, "mode = 3"),
            row_of(0, "mode = 1"),
            "D's mode = 3 sits on the mode row"
        );
        assert_eq!(row_of(0, "mode = 1"), row_of(1, "mode = 2"));
        assert_ne!(row_of(1, "foo"), row_of(1, "bar"));
        assert_eq!(rows.iter().filter(|r| r[0] == "start").count(), 1);
    }

    #[test]
    fn identical_additions_in_c_and_d_share_rows() {
        let (k, a) = run(&[
            "a / z",
            "a / z",
            "a / new one / new two / z",
            "a / new one / new two / z",
        ]);
        let rows = show(&k, &a);
        for text in ["new one", "new two"] {
            let c = rows.iter().position(|r| r[2] == text).unwrap();
            let d = rows.iter().position(|r| r[3] == text).unwrap();
            assert_eq!(c, d, "{text}: {rows:#?}");
        }
    }

    #[test]
    fn the_order_panes_join_does_not_change_exact_groupings() {
        let panes = [
            "start / mode = 1 / end",
            "start / foo / bar / mode = 2 / end",
            "start / bar / mode = 2 / end",
            "start / mode = 3 / end",
        ];
        let k = keys(&panes);
        for order in [[0, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2]] {
            let a = align(&k, &order, true, &Cancel::none()).unwrap();
            let rows = show(&k, &a);
            let row_of =
                |pane: usize, text: &str| rows.iter().position(|r| r[pane] == text).unwrap();
            assert_eq!(row_of(1, "bar"), row_of(2, "bar"), "{order:?}");
            assert_eq!(row_of(1, "mode = 2"), row_of(2, "mode = 2"), "{order:?}");
        }
    }

    #[test]
    fn every_line_appears_once_and_in_order() {
        let (k, a) = run(&["x / y / x / y", "y / x / y", "x / x / y / y / x", ""]);
        for (p, lines) in k.iter().enumerate() {
            let seen: Vec<u32> = a.rows.iter().filter_map(|r| r.lines[p]).collect();
            assert_eq!(seen, (0..lines.len() as u32).collect::<Vec<_>>());
        }
    }

    #[test]
    fn rewritten_blocks_pair_by_position_and_extra_lines_stay_unpaired() {
        let (k, a) = run(&[
            "keep / old one / old two / end",
            "keep / zzz / yyy / xxx / end",
        ]);
        let rows = show(&k, &a);
        assert_eq!(rows[1], ["old one", "zzz"], "{rows:#?}");
        assert_eq!(rows[2], ["old two", "yyy"]);
        assert_eq!(rows[3], ["-", "xxx"]);
    }

    #[test]
    fn cancelling_stops_and_a_passed_deadline_still_gives_a_valid_alignment() {
        let k = keys(&["a / b / c", "a / c / b"]);
        let flag = Arc::new(AtomicBool::new(true));
        assert!(align(&k, &[0, 1], true, &Cancel::new(flag, None)).is_none());
        let late = Cancel::new(Arc::new(AtomicBool::new(false)), Some(Instant::now()));
        let a = align(&k, &[0, 1], true, &late).unwrap();
        for p in 0..2 {
            let seen: Vec<u32> = a.rows.iter().filter_map(|r| r.lines[p]).collect();
            assert_eq!(seen, vec![0, 1, 2]);
        }
    }

    #[test]
    fn large_unrelated_inputs_finish_quickly_and_stay_valid() {
        let make =
            |tag: &str| -> Vec<String> { (0..20_000).map(|i| format!("{tag} line {i}")).collect() };
        let k = vec![make("left"), make("right")];
        let start = Instant::now();
        let a = align(&k, &[0, 1], true, &Cancel::none()).unwrap();
        assert!(start.elapsed().as_secs_f32() < 5.0, "{:?}", start.elapsed());
        for p in 0..2 {
            let seen: Vec<u32> = a.rows.iter().filter_map(|r| r.lines[p]).collect();
            assert_eq!(seen.len(), 20_000);
            assert!(seen.windows(2).all(|w| w[0] < w[1]));
        }
    }
}
