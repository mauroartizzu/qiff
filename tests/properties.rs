//! Property tests over 2-4 small random files (invariants I1-I5 of QIFF_PLAN.md).
//!
//! All five properties run on every `cargo test`. They were first written as `#[ignore]`d tests that
//! failed on the 0.2.5 baseline (B01, B02, B10); the commits that fixed those bugs enabled them.

use proptest::prelude::*;
use qiff::{
    diff::{compare, FileComparison},
    model::{Pane, View, Workspace},
};

/// Small alphabet that includes blank lines and a repeated line, so alignment is ambiguous.
const LINES: [&str; 5] = ["a", "b", "c", "", "a b"];

const ENDINGS: [&str; 3] = ["\n", "\r\n", "\r"];

fn text() -> impl Strategy<Value = String> {
    // Each line gets its own ending, so mixed files are common; the last line may have none.
    let line = (0..LINES.len(), 0..ENDINGS.len());
    (prop::collection::vec(line, 0..7), any::<bool>()).prop_map(|(picks, final_ending)| {
        let mut text = String::new();
        for (n, (line, ending)) in picks.iter().enumerate() {
            text.push_str(LINES[*line]);
            if final_ending || n + 1 < picks.len() {
                text.push_str(ENDINGS[*ending]);
            }
        }
        text
    })
}

fn texts() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec(text(), 2..=4)
}

fn line_count(text: &str) -> usize {
    qiff::diff::split_lines(text).len()
}

/// The pane's line indices in row order.
fn row_order(c: &FileComparison, pane: usize) -> Vec<usize> {
    c.rows.iter().filter_map(|r| r.cells[pane].line).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// I1: every pane's lines appear in the rows exactly once, in order.
    #[test]
    fn i1_rows_cover_every_line_in_order(texts in texts()) {
        let c = compare(&texts, false);
        for (pane, text) in texts.iter().enumerate() {
            prop_assert_eq!(row_order(&c, pane), (0..line_count(text)).collect::<Vec<_>>());
        }
    }

    /// I1 with "ignore blank lines" on (every line must still have a row).
    #[test]
    fn i1_rows_cover_every_line_when_ignoring_blanks(texts in texts()) {
        let c = compare(&texts, true);
        for (pane, text) in texts.iter().enumerate() {
            prop_assert_eq!(row_order(&c, pane), (0..line_count(text)).collect::<Vec<_>>());
        }
    }

    /// I2: identical inputs have no hunks.
    #[test]
    fn i2_identical_inputs_have_no_changes(one in text(), count in 2usize..=4) {
        let c = compare(&vec![one; count], false);
        prop_assert!(c.changes.is_empty());
    }

    /// I3: copying every differing hunk from S to D makes D equal S.
    /// The comparison is recomputed after each copy because ranges go stale. This holds for two
    /// inputs (either one may be the reference). With three or four inputs, hunks are defined
    /// against pane A, so a copy between two other panes may realign and never converge (found by
    /// this test). The 3-4 input version is `i3_pair_mode_converges_...` in tests/modes.rs.
    #[test]
    fn i3_copying_all_hunks_makes_destination_equal_source(
        source_text in text(), destination_text in text(), source_first in any::<bool>(),
    ) {
        let (mut destination_text, source_text) = (destination_text, source_text);
        for _ in 0..64 {
            let (texts, source, destination) = if source_first {
                ([source_text.clone(), destination_text.clone()], 0, 1)
            } else {
                ([destination_text.clone(), source_text.clone()], 1, 0)
            };
            let c = compare(&texts, false);
            let range = |pane: usize, change: usize| {
                let (start, end) = c.changes[change].ranges[pane];
                c.original_lines[pane][start..end].to_vec()
            };
            let Some(change) = (0..c.changes.len()).find(|i| range(source, *i) != range(destination, *i)) else { break };
            destination_text = c.replace_block(&destination_text, destination, change, source);
        }
        prop_assert_eq!(&destination_text, &source_text);
    }

    /// I4: a copy changes no byte outside the replaced range.
    #[test]
    fn i4_copy_changes_nothing_outside_the_range(
        texts in texts(), source in 0usize..4, destination in 0usize..4, pick in 0usize..8,
    ) {
        let n = texts.len();
        let (source, destination) = (source % n, (source + 1 + destination % (n - 1)) % n);
        let c = compare(&texts, false);
        prop_assume!(!c.changes.is_empty());
        let change = pick % c.changes.len();
        let (start, end) = c.changes[change].ranges[destination];
        let before = &texts[destination];
        let after = c.replace_block(before, destination, change, source);
        let lines: Vec<String> = qiff::diff::split_with_endings(before)
            .into_iter()
            .map(|(content, ending)| format!("{content}{}", ending.as_str()))
            .collect();
        let head: String = lines[..start].concat();
        let tail: String = lines[end..].concat();
        prop_assert!(after.starts_with(&head), "head changed: {before:?} -> {after:?}");
        prop_assert!(after.ends_with(&tail), "tail changed: {before:?} -> {after:?}");
    }

    /// I5 (model level): undoing every recorded step restores the exact original bytes.
    #[test]
    fn i5_undo_restores_exact_bytes(
        texts in texts(), steps in prop::collection::vec((0usize..4, 0usize..4, 0usize..8), 1..6),
    ) {
        let mut w = Workspace::demo(1);
        let View::Files { panes, .. } = &mut w.view else { unreachable!() };
        *panes = texts.iter().map(|t| Pane::new(None, "p".into(), t.clone())).collect();
        for (source, destination, pick) in steps {
            let View::Files { panes, .. } = &mut w.view else { unreachable!() };
            let (source, destination) = (source % panes.len(), destination % panes.len());
            let current: Vec<String> = panes.iter().map(|p| p.text.clone()).collect();
            let c = compare(&current, false);
            if c.changes.is_empty() { continue; }
            let before = std::mem::take(&mut panes[destination].text);
            panes[destination].text = c.replace_block(&before, destination, pick % c.changes.len(), source);
            w.record(destination, before, "copy".into());
        }
        while w.undo().is_some() {}
        let View::Files { panes, .. } = &w.view else { unreachable!() };
        let restored: Vec<&String> = panes.iter().map(|p| &p.text).collect();
        prop_assert_eq!(restored, texts.iter().collect::<Vec<_>>());
    }
}
