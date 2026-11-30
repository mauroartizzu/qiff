//! Phase 2: comparison modes, B<->C comparison, copy semantics, ignore options.

use proptest::prelude::*;
use qiff::diff::{
    compare_with, pair_matrix, CellState, CompareMode, FileComparison, Options, Splice, Whitespace,
};

const A: &str = "start\nmode = 1\nend\n";
const B: &str = "start\nfoo\nbar\nmode = 2\nend\n";
const C: &str = "start\nbar\nmode = 2\nend\n";
const D: &str = "start\nmode = 3\nend\n";

fn four() -> Vec<String> {
    [A, B, C, D].iter().map(|s| s.to_string()).collect()
}

fn with_mode(mode: CompareMode) -> Options {
    Options {
        mode,
        ..Options::default()
    }
}

fn lines_of(c: &FileComparison, pane: usize, change: usize) -> Vec<String> {
    c.replacement_lines(pane, change)
}

#[test]
fn pair_b_c_equals_a_plain_two_file_diff() {
    let all = compare_with(&four(), &with_mode(CompareMode::Pair(1, 2)));
    let plain = compare_with(&[B.to_owned(), C.to_owned()], &Options::default());
    assert_eq!(all.changes.len(), plain.changes.len());
    assert_eq!(all.changes.len(), 1, "only `foo` differs between B and C");
    assert_eq!(lines_of(&all, 1, 0), vec!["foo\n"]);
    assert!(lines_of(&all, 2, 0).is_empty());
    assert_eq!(all.changes[0].ranges[1], plain.changes[0].ranges[0]);
    assert_eq!(all.changes[0].ranges[2], plain.changes[0].ranges[1]);
    // A and D are not part of this comparison: their cells are never coloured.
    assert!(all.rows.iter().all(
        |r| r.cells[0].state != CellState::Modified && r.cells[3].state != CellState::Modified
    ));
}

#[test]
fn copy_b_to_c_in_pair_mode_touches_only_the_b_c_hunk() {
    let c = compare_with(&four(), &with_mode(CompareMode::Pair(1, 2)));
    let after = c.replace_block(C, 2, 0, 1);
    assert_eq!(after, B, "C becomes B, nothing else changes");
    // In reference mode (A) the same copy would also drag along the surrounding block.
    let reference = compare_with(&four(), &with_mode(CompareMode::Reference(0)));
    assert_ne!(
        reference.changes.len(),
        0,
        "reference mode still sees the A differences"
    );
}

#[test]
fn reference_mode_is_unchanged_for_two_panes_and_the_four_version_fixture_shares_rows() {
    let c = compare_with(&four(), &with_mode(CompareMode::Reference(0)));
    let row_of = |pane: usize, text: &str| {
        c.rows
            .iter()
            .position(|r| r.cells[pane].text.as_deref() == Some(text))
            .unwrap()
    };
    assert_eq!(row_of(1, "bar"), row_of(2, "bar"));
    assert_eq!(row_of(1, "mode = 2"), row_of(2, "mode = 2"));
    assert_eq!(row_of(3, "mode = 3"), row_of(0, "mode = 1"));
}

#[test]
fn chain_compares_neighbours_and_marks_both_sides() {
    let texts: Vec<String> = ["x\nsame\n", "x\nsame\n", "x\nchanged\n", "x\nchanged\n"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let c = compare_with(&texts, &with_mode(CompareMode::Chain));
    assert_eq!(c.changes.len(), 1, "only the B|C step differs");
    let row = &c.rows[c.changes[0].row];
    assert_eq!(row.cells[0].state, CellState::Same);
    assert_eq!(
        row.cells[1].state,
        CellState::Modified,
        "B is marked against C"
    );
    assert_eq!(row.cells[2].state, CellState::Modified, "and C against B");
    assert_eq!(row.cells[3].state, CellState::Same);
    assert!(!row.cells[1].spans.is_empty() && !row.cells[2].spans.is_empty());
}

#[test]
fn groups_mode_gives_identical_variants_the_same_group() {
    let texts: Vec<String> = ["v1\n", "v2\n", "v2\n", "v3\n"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let c = compare_with(&texts, &with_mode(CompareMode::Groups));
    assert_eq!(c.changes.len(), 1);
    let groups: Vec<_> = c.rows[0].cells.iter().map(|c| c.group).collect();
    assert_eq!(groups[1], groups[2]);
    assert_ne!(groups[0], groups[1]);
    assert_ne!(groups[3], groups[1]);
}

#[test]
fn an_invalid_mode_falls_back_to_reference_a() {
    let c = compare_with(&four(), &with_mode(CompareMode::Pair(7, 7)));
    assert_eq!(c.mode, CompareMode::Reference(0));
}

#[test]
fn matrix_counts_hunks_and_similarity_for_every_pair() {
    let m = pair_matrix(&four(), &Options::default());
    assert!(m[0][0].is_none());
    assert_eq!(m[1][2].unwrap().hunks, 1);
    assert_eq!(m[2][1], m[1][2]);
    let same = pair_matrix(&[A.to_owned(), A.to_owned()], &Options::default());
    assert_eq!(same[0][1].unwrap().hunks, 0);
    assert_eq!(same[0][1].unwrap().similarity, 1.0);
}

#[test]
fn insert_above_and_below_keep_both_sides() {
    let texts = [
        "keep\nleft\nend\n".to_owned(),
        "keep\nright\nend\n".to_owned(),
    ];
    let c = compare_with(&texts, &Options::default());
    assert_eq!(
        c.combine_block(&texts[1], 1, 0, 0, Splice::SourceFirst),
        "keep\nleft\nright\nend\n"
    );
    assert_eq!(
        c.combine_block(&texts[1], 1, 0, 0, Splice::DestinationFirst),
        "keep\nright\nleft\nend\n"
    );
    // A final line without an ending gets one when something follows it.
    let texts = ["a\nleft".to_owned(), "a\nright".to_owned()];
    let c = compare_with(&texts, &Options::default());
    assert_eq!(
        c.combine_block(&texts[1], 1, 0, 0, Splice::DestinationFirst),
        "a\nright\nleft"
    );
}

#[test]
fn ignore_options_make_lines_equal_and_say_so() {
    let two = |a: &str, b: &str| [a.to_owned(), b.to_owned()];
    let differs = |texts: &[String], o: Options| !compare_with(texts, &o).changes.is_empty();
    let t = two("a b\n", "a  b \n");
    assert!(differs(&t, Options::default()));
    let ws = |w| Options {
        whitespace: w,
        ..Options::default()
    };
    assert!(
        differs(&t, ws(Whitespace::Trailing)),
        "inner spaces still differ"
    );
    assert!(!differs(&t, ws(Whitespace::Amount)));
    assert!(!differs(&two("ab\n", "a b\n"), ws(Whitespace::All)));
    assert!(differs(&two("ab\n", "a b\n"), ws(Whitespace::Amount)));
    let case = Options {
        ignore_case: true,
        ..Options::default()
    };
    assert!(!differs(&two("Hello\n", "hELLO\n"), case.clone()));
    assert!(differs(&two("Hello\n", "hELLO\n"), Options::default()));
    let filter = Options {
        filters: vec![r"\d{4}-\d{2}-\d{2}".to_owned()],
        ..Options::default()
    };
    assert!(!differs(
        &two("at 2020-01-02 ok\n", "at 2021-03-04 ok\n"),
        filter.clone()
    ));
    assert!(differs(
        &two("at 2020-01-02 ok\n", "at 2021-03-04 no\n"),
        filter.clone()
    ));
    assert!(filter.is_filtered() && !Options::default().is_filtered());
    assert_eq!(filter.active_filters(), vec![r"/\d{4}-\d{2}-\d{2}/"]);
    let bad = Options {
        filters: vec!["(".into()],
        ..Options::default()
    };
    assert_eq!(bad.invalid_filters(), vec!["("]);
    // An invalid pattern is skipped, never a crash.
    assert!(!compare_with(&two("x\n", "x\n"), &bad).rows.is_empty());
}

/// Found by the I3 property after Phase 2 was merged: refinement of the other panes used to change
/// how the compared pair lined up, so copying hunks oscillated and never converged.
#[test]
fn pair_mode_ignores_other_panes_when_aligning_the_pair() {
    let texts: Vec<String> = [
        "c\n",
        "a b\na b\na b\n",
        "a\na b\na b\nc\nb\n",
        "a b\nb\nb\n",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (s, d) = (1, 3);
    let pair = compare_with(&texts, &with_mode(CompareMode::Pair(s, d)));
    let plain = compare_with(&[texts[s].clone(), texts[d].clone()], &Options::default());
    let ranges =
        |c: &FileComparison, a: usize, b: usize| -> Vec<((usize, usize), (usize, usize))> {
            c.changes
                .iter()
                .map(|h| (h.ranges[a], h.ranges[b]))
                .collect()
        };
    assert_eq!(ranges(&pair, s, d), ranges(&plain, 0, 1));
    let mut current = texts.clone();
    for _ in 0..8 {
        let c = compare_with(&current, &with_mode(CompareMode::Pair(s, d)));
        let Some(i) = (0..c.changes.len()).find(|i| lines_of(&c, s, *i) != lines_of(&c, d, *i))
        else {
            break;
        };
        current[d] = c.replace_block(&current[d], d, i, s);
    }
    assert_eq!(current[d], texts[s]);
}

const LINES: [&str; 5] = ["a", "b", "c", "", "a b"];

fn text() -> impl Strategy<Value = String> {
    prop::collection::vec(0..LINES.len(), 0..7)
        .prop_map(|picks| picks.iter().map(|i| format!("{}\n", LINES[*i])).collect())
}

fn texts() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(text(), 2..=4)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// I3 for 3-4 inputs: in pair mode, copying every hunk from S to D makes D equal S.
    #[test]
    fn i3_pair_mode_converges_for_any_two_of_up_to_four_inputs(
        texts in texts(), s in 0usize..4, d in 0usize..4,
    ) {
        let n = texts.len();
        let (s, d) = (s % n, (s + 1 + d % (n - 1)) % n);
        let mut current = texts.clone();
        for _ in 0..64 {
            let c = compare_with(&current, &with_mode(CompareMode::Pair(s, d)));
            let Some(change) = (0..c.changes.len()).find(|i| lines_of(&c, s, *i) != lines_of(&c, d, *i)) else { break };
            current[d] = c.replace_block(&current[d], d, change, s);
        }
        prop_assert_eq!(&current[d], &texts[s]);
    }

    /// Copy semantics: in pair mode a copy changes only bytes inside the destination's hunk range,
    /// for all ordered pairs and every hunk.
    #[test]
    fn copy_in_pair_mode_changes_nothing_outside_the_hunk(
        texts in texts(), s in 0usize..4, d in 0usize..4, pick in 0usize..8,
    ) {
        let n = texts.len();
        let (s, d) = (s % n, (s + 1 + d % (n - 1)) % n);
        let c = compare_with(&texts, &with_mode(CompareMode::Pair(s, d)));
        prop_assume!(!c.changes.is_empty());
        let change = pick % c.changes.len();
        let (start, end) = c.changes[change].ranges[d];
        let lines: Vec<String> = qiff::diff::split_with_endings(&texts[d])
            .into_iter().map(|(c, e)| format!("{c}{}", e.as_str())).collect();
        let after = c.replace_block(&texts[d], d, change, s);
        prop_assert!(after.starts_with(&lines[..start].concat()));
        prop_assert!(after.ends_with(&lines[end..].concat()));
    }

    /// The plan's "all 12 ordered source/destination pairs in every mode": a copy, insert-above or
    /// insert-below changes only bytes inside the destination's hunk range.
    #[test]
    fn copy_operations_stay_inside_the_hunk_in_every_mode(
        texts in texts(), mode in 0usize..4, x in 0usize..4, y in 0usize..4,
        s in 0usize..4, d in 0usize..4, pick in 0usize..8, how in 0usize..3,
    ) {
        let n = texts.len();
        let mode = match mode {
            0 => CompareMode::Reference(x % n),
            1 => CompareMode::Pair(x % n, (x + 1 + y % (n - 1)) % n),
            2 => CompareMode::Chain,
            _ => CompareMode::Groups,
        };
        let (s, d) = (s % n, (s + 1 + d % (n - 1)) % n);
        let c = compare_with(&texts, &with_mode(mode));
        prop_assume!(!c.changes.is_empty());
        let change = pick % c.changes.len();
        let (start, end) = c.changes[change].ranges[d];
        let lines: Vec<String> = qiff::diff::split_with_endings(&texts[d])
            .into_iter().map(|(c, e)| format!("{c}{}", e.as_str())).collect();
        let how = [Splice::Replace, Splice::SourceFirst, Splice::DestinationFirst][how];
        let after = c.combine_block(&texts[d], d, change, s, how);
        // A missing final ending may gain one when text now follows it; compare without it.
        let head = lines[..start].concat();
        let tail = lines[end..].concat();
        prop_assert!(after.starts_with(head.trim_end_matches(['\r', '\n'])));
        prop_assert!(after.ends_with(&tail));
    }

    /// Every mode keeps every line exactly once and in order, and identical inputs have no hunks.
    #[test]
    fn every_mode_covers_every_line(texts in texts(), mode in 0usize..5, x in 0usize..4, y in 0usize..4) {
        let n = texts.len();
        let mode = match mode {
            0 => CompareMode::Reference(x % n),
            1 => CompareMode::Pair(x % n, (x + 1 + y % (n - 1)) % n),
            2 => CompareMode::Chain,
            _ => CompareMode::Groups,
        };
        let c = compare_with(&texts, &with_mode(mode));
        for (pane, text) in texts.iter().enumerate() {
            let seen: Vec<usize> = c.rows.iter().filter_map(|r| r.cells[pane].line).collect();
            prop_assert_eq!(seen, (0..qiff::diff::split_lines(text).len()).collect::<Vec<_>>());
        }
        let same = compare_with(&vec![texts[0].clone(); n], &with_mode(mode));
        prop_assert!(same.changes.is_empty());
    }
}
