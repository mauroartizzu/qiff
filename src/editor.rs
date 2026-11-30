//! Text editing core for a pane (plan 5.1). No drawing here: this module owns the cursor, the
//! selection, the line index and every editing and movement rule, so it can be tested without a
//! window. The text itself stays a `String` owned by the pane; edits are `replace_range` (a memmove,
//! about half a millisecond on a 16 MB file) and the line index is updated incrementally.
//!
//! Offsets are byte offsets that always sit on char boundaries. A line ends with `\n`, `\r\n` or a
//! lone `\r`; the last line may have no ending, and a text that ends with a line ending has one
//! more, empty, line after it (where the caret goes when you press Enter at the end).

use egui::{Event, ImeEvent, Key, Modifiers};
use std::borrow::Cow;

/// Start offset of every line. Updated in place after an edit instead of being rebuilt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineIndex {
    starts: Vec<usize>,
    /// Longest line seen, in bytes (an upper bound for the horizontal scroll width).
    pub max_len: usize,
}

impl LineIndex {
    pub fn build(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut starts = vec![0];
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\n' => starts.push(i + 1),
                b'\r' if bytes.get(i + 1) != Some(&b'\n') => starts.push(i + 1),
                _ => {}
            }
            i += 1;
        }
        let mut index = LineIndex { starts, max_len: 0 };
        index.max_len = (0..index.len())
            .map(|l| index.range(l, text.len()).len())
            .max()
            .unwrap_or(0);
        index
    }

    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    pub fn start(&self, line: usize) -> usize {
        self.starts[line.min(self.starts.len() - 1)]
    }

    /// The line's bytes, including its ending.
    pub fn range(&self, line: usize, text_len: usize) -> std::ops::Range<usize> {
        let line = line.min(self.starts.len() - 1);
        self.starts[line]..self.starts.get(line + 1).copied().unwrap_or(text_len)
    }

    /// The line that contains `offset` (an offset at a line start belongs to that line).
    pub fn line_of(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|s| *s <= offset)
            .saturating_sub(1)
    }

    /// Brings the index up to date after `removed` bytes at `start` were replaced by `inserted`
    /// bytes; `text` is the text after the edit. Only the lines around the edit are rescanned.
    pub fn apply(&mut self, text: &str, start: usize, removed: usize, inserted: usize) {
        let delta = inserted as isize - removed as isize;
        let first = self.line_of(start).saturating_sub(1);
        let old_end = start + removed;
        let after = (self.line_of(old_end) + 2).min(self.starts.len());
        let window_start = self.starts[first];
        let window_end = match self.starts.get(after) {
            Some(s) => (*s as isize + delta) as usize,
            None => text.len(),
        };
        let bytes = text.as_bytes();
        let mut found = Vec::new();
        let mut i = window_start;
        while i < window_end {
            match bytes[i] {
                b'\n' => found.push(i + 1),
                b'\r' if bytes.get(i + 1) != Some(&b'\n') => found.push(i + 1),
                _ => {}
            }
            i += 1;
        }
        // A start at the very end of the window belongs to the untouched lines that follow.
        if self.starts.get(after).is_some() {
            found.retain(|s| *s < window_end);
        }
        let tail: Vec<usize> = self.starts[after.min(self.starts.len())..]
            .iter()
            .map(|s| (*s as isize + delta) as usize)
            .collect();
        self.starts.truncate(first + 1);
        self.starts.extend(found);
        self.starts.extend(tail);
        let mut line = first;
        while line < self.starts.len() && self.starts[line] <= window_end {
            self.max_len = self.max_len.max(self.range(line, text.len()).len());
            line += 1;
        }
    }
}

/// How a line is shown: tabs become spaces up to the next tab stop. `map[i]` is the display column of
/// the line's i-th char (so the caret and selection line up with the drawn text).
pub struct Display<'a> {
    pub text: Cow<'a, str>,
    map: Option<Vec<usize>>,
}

impl<'a> Display<'a> {
    pub fn new(body: &'a str, tab: usize) -> Self {
        if !body.contains('\t') {
            return Display {
                text: Cow::Borrowed(body),
                map: None,
            };
        }
        let tab = tab.max(1);
        let mut text = String::with_capacity(body.len() + 8);
        let mut map = Vec::with_capacity(body.len() + 1);
        let mut col = 0;
        for c in body.chars() {
            map.push(col);
            if c == '\t' {
                let width = tab - col % tab;
                text.extend(std::iter::repeat_n(' ', width));
                col += width;
            } else {
                text.push(c);
                col += 1;
            }
        }
        map.push(col);
        Display {
            text: Cow::Owned(text),
            map: Some(map),
        }
    }

    /// Display column (in chars) of the line's `char_index`-th char.
    pub fn column(&self, char_index: usize) -> usize {
        match &self.map {
            None => char_index,
            Some(map) => map[char_index.min(map.len() - 1)],
        }
    }

    /// Byte offset in `text` of display column `column` (clamped to the end).
    pub fn byte_at_column(&self, column: usize) -> usize {
        self.text
            .char_indices()
            .nth(column)
            .map_or(self.text.len(), |(i, _)| i)
    }

    /// Highlight spans given as byte ranges of the original line, as byte ranges of the displayed text.
    pub fn spans(&self, body: &str, spans: &[(usize, usize)]) -> Vec<(usize, usize)> {
        spans
            .iter()
            .filter(|(a, b)| {
                *a <= *b
                    && *b <= body.len()
                    && body.is_char_boundary(*a)
                    && body.is_char_boundary(*b)
            })
            .map(|(a, b)| {
                let from = self.column(body[..*a].chars().count());
                let to = self.column(body[..*b].chars().count());
                (self.byte_at_column(from), self.byte_at_column(to))
            })
            .collect()
    }

    /// The line char index nearest to a display column.
    pub fn char_at(&self, column: usize) -> usize {
        match &self.map {
            None => column,
            Some(map) => {
                let i = map.partition_point(|c| *c <= column);
                let i = i.saturating_sub(1);
                // Past the middle of a tab, the caret belongs after it.
                match map.get(i + 1) {
                    Some(next) if column * 2 >= map[i] + next && i + 1 < map.len() => i + 1,
                    _ => i,
                }
            }
        }
    }
}

/// An edit that changed how many lines the text has, made after the comparison was computed.
/// Until a fresh comparison arrives, rows still carry the old line numbers; this maps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stale {
    /// First line (in the old numbering) touched by a structural edit.
    pub line: usize,
    /// Lines added (positive) or removed (negative) since.
    pub shift: isize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    pub cursor: usize,
    pub anchor: usize,
    goal_col: Option<usize>,
    pub index: LineIndex,
    /// The pane revision the index was built for.
    pub rev: u64,
    /// Text length at that revision; a different length means the text changed without a new revision.
    len: usize,
    pub stale: Option<Stale>,
    /// Text being composed by an input method, not yet part of the buffer.
    pub preedit: String,
    pub tab_width: usize,
    /// Line ending used for new lines and pasted text.
    pub ending: &'static str,
    /// Time of the last key or click, for the caret blink.
    pub last_input: f64,
}

impl Default for Editor {
    fn default() -> Self {
        Editor {
            cursor: 0,
            anchor: 0,
            goal_col: None,
            index: LineIndex::build(""),
            rev: 0,
            len: 0,
            stale: None,
            preedit: String::new(),
            tab_width: 4,
            ending: "\n",
            last_input: 0.0,
        }
    }
}

/// What an input did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effect {
    pub changed: bool,
    /// The number of lines changed.
    pub structural: bool,
    pub moved: bool,
}

impl Effect {
    fn merge(&mut self, other: Effect) {
        self.changed |= other.changed;
        self.structural |= other.structural;
        self.moved |= other.moved;
    }
}

pub struct Input<'a> {
    pub read_only: bool,
    /// Lines a page up or down moves.
    pub page: usize,
    pub now: f64,
    pub events: &'a [Event],
}

fn is_break(c: char) -> bool {
    c == '\n' || c == '\r'
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punct
    }
}

/// `text` with every line ending replaced by `ending` (pasted text follows the file).
pub fn with_ending(text: &str, ending: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str(ending);
            }
            '\n' => out.push_str(ending),
            c => out.push(c),
        }
    }
    out
}

/// The ending most lines of `text` use, looking at the first lines only.
pub fn detect_ending(text: &str) -> &'static str {
    let head = &text.as_bytes()[..text.len().min(64 * 1024)];
    let (mut crlf, mut lf, mut cr) = (0, 0, 0);
    let mut i = 0;
    while i < head.len() {
        match head[i] {
            b'\r' if head.get(i + 1) == Some(&b'\n') => {
                crlf += 1;
                i += 1;
            }
            b'\r' => cr += 1,
            b'\n' => lf += 1,
            _ => {}
        }
        i += 1;
    }
    if crlf > lf && crlf >= cr {
        "\r\n"
    } else if cr > lf && cr > crlf {
        "\r"
    } else {
        "\n"
    }
}

impl Editor {
    /// Rebuilds the index when the text was changed by something other than this editor.
    pub fn sync(&mut self, text: &str, rev: u64) {
        if self.rev == rev && self.len == text.len() {
            return;
        }
        self.index = LineIndex::build(text);
        self.rev = rev;
        self.len = text.len();
        self.stale = None;
        self.ending = detect_ending(text);
        self.cursor = self.cursor.min(text.len());
        self.anchor = self.anchor.min(text.len());
        while !text.is_char_boundary(self.cursor) {
            self.cursor -= 1;
        }
        while !text.is_char_boundary(self.anchor) {
            self.anchor -= 1;
        }
    }

    pub fn selection(&self) -> (usize, usize) {
        (self.cursor.min(self.anchor), self.cursor.max(self.anchor))
    }

    /// Tells the editor the text it just changed is now at revision `rev` (so `sync` keeps the index).
    pub fn acknowledge(&mut self, rev: u64, text: &str) {
        self.rev = rev;
        self.len = text.len();
    }

    pub fn has_selection(&self) -> bool {
        self.cursor != self.anchor
    }

    pub fn selected<'t>(&self, text: &'t str) -> &'t str {
        let (a, b) = self.selection();
        &text[a..b]
    }

    pub fn line(&self) -> usize {
        self.index.line_of(self.cursor)
    }

    /// The line's text without its ending.
    pub fn body<'t>(&self, text: &'t str, line: usize) -> &'t str {
        let range = self.index.range(line, text.len());
        text[range].trim_end_matches(is_break)
    }

    /// Display column of `offset` (tabs expanded).
    pub fn column_of(&self, text: &str, offset: usize) -> usize {
        let line = self.index.line_of(offset);
        let start = self.index.start(line);
        let body = self.body(text, line);
        let in_line = &text[start..offset.min(start + body.len())];
        Display::new(body, self.tab_width).column(in_line.chars().count())
    }

    fn offset_at_column(&self, text: &str, line: usize, column: usize) -> usize {
        let start = self.index.start(line);
        let body = self.body(text, line);
        let n = Display::new(body, self.tab_width).char_at(column);
        start + body.char_indices().nth(n).map_or(body.len(), |(i, _)| i)
    }

    /// Where a click at (`line`, display `column`) puts the caret.
    pub fn offset_at(&self, text: &str, line: usize, column: usize) -> usize {
        self.offset_at_column(text, line.min(self.index.len() - 1), column)
    }

    fn set(&mut self, offset: usize, extend: bool, keep_goal: bool) -> Effect {
        let moved = self.cursor != offset || (!extend && self.anchor != offset);
        self.cursor = offset;
        if !extend {
            self.anchor = offset;
        }
        if !keep_goal {
            self.goal_col = None;
        }
        Effect {
            moved,
            ..Effect::default()
        }
    }

    pub fn move_to(&mut self, offset: usize, extend: bool) -> Effect {
        self.set(offset, extend, false)
    }

    pub fn select_all(&mut self, text: &str) -> Effect {
        self.anchor = 0;
        self.set(text.len(), true, false)
    }

    fn prev_char(text: &str, offset: usize) -> usize {
        if offset == 0 {
            0
        } else if text[..offset].ends_with("\r\n") {
            offset - 2
        } else {
            offset - text[..offset].chars().next_back().map_or(0, char::len_utf8)
        }
    }

    fn next_char(text: &str, offset: usize) -> usize {
        if offset >= text.len() {
            text.len()
        } else if text[offset..].starts_with("\r\n") {
            offset + 2
        } else {
            offset + text[offset..].chars().next().map_or(0, char::len_utf8)
        }
    }

    /// Start of the word before `offset` (skipping spaces first); crosses to the previous line at a line start.
    pub fn prev_word(text: &str, offset: usize) -> usize {
        let mut i = offset;
        while i > 0 {
            let c = text[..i].chars().next_back().unwrap();
            if is_break(c) {
                // A line break counts as one step, never skipped along with spaces.
                return if i == offset {
                    Self::prev_char(text, i)
                } else {
                    i
                };
            }
            if class(c) != Class::Space {
                break;
            }
            i -= c.len_utf8();
        }
        let Some(first) = text[..i].chars().next_back() else {
            return i;
        };
        let kind = class(first);
        while i > 0 {
            let c = text[..i].chars().next_back().unwrap();
            if class(c) != kind || is_break(c) {
                break;
            }
            i -= c.len_utf8();
        }
        i
    }

    /// End of the word after `offset` (skipping spaces first); crosses to the next line at a line end.
    pub fn next_word(text: &str, offset: usize) -> usize {
        let mut i = offset;
        while i < text.len() {
            let c = text[i..].chars().next().unwrap();
            if is_break(c) {
                return if i == offset {
                    Self::next_char(text, i)
                } else {
                    i
                };
            }
            if class(c) != Class::Space {
                break;
            }
            i += c.len_utf8();
        }
        let Some(first) = text[i..].chars().next() else {
            return i;
        };
        let kind = class(first);
        while i < text.len() {
            let c = text[i..].chars().next().unwrap();
            if class(c) != kind || is_break(c) {
                break;
            }
            i += c.len_utf8();
        }
        i
    }

    /// The word (or run of spaces or punctuation) under `offset`, for a double click.
    pub fn word_range(&self, text: &str, offset: usize) -> (usize, usize) {
        let line = self.index.line_of(offset);
        let start = self.index.start(line);
        let body = self.body(text, line);
        let local = offset.saturating_sub(start).min(body.len());
        let at = body[local..]
            .chars()
            .next()
            .or_else(|| body[..local].chars().next_back());
        let Some(at) = at else {
            return (offset, offset);
        };
        let kind = class(at);
        let mut a = local.min(body.len());
        if body[a..].chars().next().is_none_or(|c| class(c) != kind) {
            // Clicked just after the run: it still belongs to the run before.
            while a > 0 && class(body[..a].chars().next_back().unwrap()) == kind {
                a -= body[..a].chars().next_back().unwrap().len_utf8();
            }
            let mut b = a;
            while b < body.len() && class(body[b..].chars().next().unwrap()) == kind {
                b += body[b..].chars().next().unwrap().len_utf8();
            }
            return (start + a, start + b);
        }
        while a > 0 && class(body[..a].chars().next_back().unwrap()) == kind {
            a -= body[..a].chars().next_back().unwrap().len_utf8();
        }
        let mut b = local;
        while b < body.len() && class(body[b..].chars().next().unwrap()) == kind {
            b += body[b..].chars().next().unwrap().len_utf8();
        }
        (start + a, start + b)
    }

    /// The whole line under `offset` including its ending, for a triple click.
    pub fn line_range(&self, text: &str, offset: usize) -> (usize, usize) {
        let range = self.index.range(self.index.line_of(offset), text.len());
        (range.start, range.end)
    }

    /// Replaces `from..to` with `with` and puts the caret after it.
    fn splice(&mut self, text: &mut String, from: usize, to: usize, with: &str) -> Effect {
        let old_lines = self.index.len();
        let first_line = self.index.line_of(from);
        text.replace_range(from..to, with);
        self.index.apply(text, from, to - from, with.len());
        self.len = text.len();
        let shift = self.index.len() as isize - old_lines as isize;
        if shift != 0 {
            self.stale = Some(match self.stale {
                None => Stale {
                    line: first_line,
                    shift,
                },
                Some(s) => Stale {
                    line: s.line.min(first_line),
                    shift: s.shift + shift,
                },
            });
        }
        self.cursor = from + with.len();
        self.anchor = self.cursor;
        self.goal_col = None;
        Effect {
            changed: true,
            structural: shift != 0,
            moved: true,
        }
    }

    /// Types `s` over the selection.
    pub fn insert(&mut self, text: &mut String, s: &str) -> Effect {
        let (a, b) = self.selection();
        if s.is_empty() && a == b {
            return Effect::default();
        }
        self.splice(text, a, b, s)
    }

    /// Pastes `s`, converting its line endings to the file's.
    pub fn paste(&mut self, text: &mut String, s: &str) -> Effect {
        let converted = with_ending(s, self.ending);
        self.insert(text, &converted)
    }

    fn delete(&mut self, text: &mut String, from: usize, to: usize) -> Effect {
        if from == to {
            return Effect::default();
        }
        self.splice(text, from, to, "")
    }

    fn vertical(&mut self, text: &str, lines: isize, extend: bool) -> Effect {
        let line = self.line();
        let column = self
            .goal_col
            .unwrap_or_else(|| self.column_of(text, self.cursor));
        let target = line as isize + lines;
        let offset = if target < 0 {
            0
        } else if target as usize >= self.index.len() {
            text.len()
        } else {
            self.offset_at_column(text, target as usize, column)
        };
        let keep = target >= 0 && (target as usize) < self.index.len();
        let mut effect = self.set(offset, extend, true);
        if keep {
            self.goal_col = Some(column);
        }
        effect.moved |= lines != 0;
        effect
    }

    fn home(&mut self, text: &str, extend: bool) -> Effect {
        let line = self.line();
        let start = self.index.start(line);
        let body = self.body(text, line);
        let indent = body.len() - body.trim_start_matches([' ', '\t']).len();
        let first = start + indent;
        // First press goes to the first character, the next to the true line start.
        self.set(
            if self.cursor == first { start } else { first },
            extend,
            false,
        )
    }

    fn end(&mut self, text: &str, extend: bool) -> Effect {
        let line = self.line();
        let start = self.index.start(line);
        let end = start + self.body(text, line).len();
        self.set(end, extend, false)
    }

    /// One key press. `mac` selects the platform's word, line and document movement keys.
    fn key(
        &mut self,
        text: &mut String,
        key: Key,
        m: Modifiers,
        input: &Input,
        mac: bool,
    ) -> Effect {
        let extend = m.shift;
        let word = if mac { m.alt } else { m.ctrl };
        let doc = if mac { m.command } else { m.ctrl };
        let line_edge = mac && m.command;
        let editable = !input.read_only;
        match key {
            Key::ArrowLeft => {
                if self.has_selection() && !extend && !word && !line_edge {
                    let a = self.selection().0;
                    return self.set(a, false, false);
                }
                let to = if line_edge {
                    return self.home(text, extend);
                } else if word {
                    Self::prev_word(text, self.cursor)
                } else {
                    Self::prev_char(text, self.cursor)
                };
                self.set(to, extend, false)
            }
            Key::ArrowRight => {
                if self.has_selection() && !extend && !word && !line_edge {
                    let b = self.selection().1;
                    return self.set(b, false, false);
                }
                let to = if line_edge {
                    return self.end(text, extend);
                } else if word {
                    Self::next_word(text, self.cursor)
                } else {
                    Self::next_char(text, self.cursor)
                };
                self.set(to, extend, false)
            }
            Key::ArrowUp if mac && m.command => self.set(0, extend, false),
            Key::ArrowDown if mac && m.command => self.set(text.len(), extend, false),
            Key::ArrowUp => self.vertical(text, -1, extend),
            Key::ArrowDown => self.vertical(text, 1, extend),
            Key::PageUp => self.vertical(text, -(input.page as isize), extend),
            Key::PageDown => self.vertical(text, input.page as isize, extend),
            Key::Home if doc => self.set(0, extend, false),
            Key::End if doc => self.set(text.len(), extend, false),
            Key::Home => self.home(text, extend),
            Key::End => self.end(text, extend),
            Key::A if m.command && !m.alt => self.select_all(text),
            Key::Backspace if editable => {
                let (a, b) = self.selection();
                if a != b {
                    return self.delete(text, a, b);
                }
                let from = if word {
                    Self::prev_word(text, self.cursor)
                } else {
                    Self::prev_char(text, self.cursor)
                };
                self.delete(text, from, self.cursor)
            }
            Key::Delete if editable => {
                let (a, b) = self.selection();
                if a != b {
                    return self.delete(text, a, b);
                }
                let to = if word {
                    Self::next_word(text, self.cursor)
                } else {
                    Self::next_char(text, self.cursor)
                };
                self.delete(text, self.cursor, to)
            }
            Key::Enter if editable && !m.command && !m.alt => {
                let ending = self.ending;
                self.insert(text, ending)
            }
            Key::Tab if editable && !m.shift && !m.command && !m.alt && !m.ctrl => {
                self.insert(text, "\t")
            }
            _ => Effect::default(),
        }
    }

    /// Applies a frame's worth of input events. Returns what changed and, for copy and cut, the
    /// text for the clipboard.
    pub fn handle_events(&mut self, text: &mut String, input: &Input) -> (Effect, Option<String>) {
        let mac = cfg!(target_os = "macos");
        let mut effect = Effect::default();
        let mut clipboard = None;
        for event in input.events {
            let before = effect;
            match event {
                Event::Text(s) if !input.read_only => {
                    if !s.chars().all(char::is_control) {
                        effect.merge(self.insert(text, s));
                    }
                }
                Event::Ime(ImeEvent::Preedit(s)) => self.preedit = s.clone(),
                Event::Ime(ImeEvent::Commit(s)) if !input.read_only => {
                    self.preedit.clear();
                    effect.merge(self.insert(text, s));
                }
                Event::Ime(ImeEvent::Disabled) => self.preedit.clear(),
                Event::Copy if self.has_selection() => {
                    clipboard = Some(self.selected(text).to_owned());
                }
                Event::Cut if self.has_selection() => {
                    clipboard = Some(self.selected(text).to_owned());
                    if !input.read_only {
                        effect.merge(self.insert(text, ""));
                    }
                }
                Event::Paste(s) if !input.read_only => effect.merge(self.paste(text, s)),
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let e = self.key(text, *key, *modifiers, input, mac);
                    effect.merge(e);
                }
                _ => {}
            }
            if effect != before {
                self.last_input = input.now;
            }
        }
        (effect, clipboard)
    }

    /// True when the buffer has the line structure a comparison of `lines` lines was computed for
    /// (the comparison does not count the empty line after a final line ending).
    pub fn matches_line_count(&self, lines: usize) -> bool {
        let n = self.index.len();
        n == lines || n == lines + 1
    }

    /// Maps a line number from the comparison (computed before some structural edits) to the line
    /// of the same text in the buffer now. `None` for lines that were deleted.
    pub fn buffer_line(&self, old: usize) -> Option<usize> {
        match self.stale {
            None => Some(old),
            Some(s) if old <= s.line => Some(old),
            Some(s) => {
                let line = old as isize + s.shift;
                (line > s.line as isize).then_some(line as usize)
            }
        }
    }

    /// The inverse: the comparison's line number a buffer line is drawn at.
    pub fn comparison_line(&self, line: usize) -> usize {
        match self.stale {
            None => line,
            Some(s) if line <= s.line => line,
            Some(s) if s.shift > 0 && line as isize <= s.line as isize + s.shift => s.line,
            Some(s) => (line as isize - s.shift).max(0) as usize,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn press(e: &mut Editor, text: &mut String, key: Key, shift: bool) -> Effect {
        let m = Modifiers {
            shift,
            ..Modifiers::NONE
        };
        let events = [Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: m,
        }];
        e.handle_events(
            text,
            &Input {
                read_only: false,
                page: 3,
                now: 0.0,
                events: &events,
            },
        )
        .0
    }

    fn type_text(e: &mut Editor, text: &mut String, s: &str) -> Effect {
        let events = [Event::Text(s.to_owned())];
        e.handle_events(
            text,
            &Input {
                read_only: false,
                page: 3,
                now: 0.0,
                events: &events,
            },
        )
        .0
    }

    fn fresh(text: &str) -> (Editor, String) {
        let mut e = Editor::default();
        e.sync(text, 1);
        (e, text.to_owned())
    }

    #[test]
    fn index_counts_lf_crlf_cr_and_the_empty_line_after_a_final_ending() {
        for (text, lines) in [
            ("", 1),
            ("a", 1),
            ("a\n", 2),
            ("a\r\nb\r\n", 3),
            ("a\rb\rc", 3),
            ("a\r\n\r\nb", 3),
            ("\n\n", 3),
        ] {
            assert_eq!(LineIndex::build(text).len(), lines, "{text:?}");
        }
        let index = LineIndex::build("ab\r\ncd\nef");
        assert_eq!(index.range(0, 9), 0..4);
        assert_eq!(index.range(1, 9), 4..7);
        assert_eq!(index.range(2, 9), 7..9);
        assert_eq!(index.line_of(4), 1);
        assert_eq!(index.line_of(3), 0);
    }

    #[test]
    fn typing_moving_and_deleting() {
        let (mut e, mut t) = fresh("hello\nworld\n");
        e.move_to(5, false);
        type_text(&mut e, &mut t, "!");
        assert_eq!(t, "hello!\nworld\n");
        press(&mut e, &mut t, Key::Enter, false);
        assert_eq!(t, "hello!\n\nworld\n");
        assert_eq!(e.line(), 1);
        press(&mut e, &mut t, Key::Backspace, false);
        press(&mut e, &mut t, Key::Backspace, false);
        assert_eq!(t, "hello\nworld\n");
        press(&mut e, &mut t, Key::ArrowDown, false);
        assert_eq!(
            e.cursor,
            "hello\nworld".len().min(e.cursor),
            "moved to line 2"
        );
        assert_eq!(e.line(), 1);
        // The caret is at the end of "world": Delete joins the (empty) last line onto it.
        press(&mut e, &mut t, Key::Delete, false);
        assert_eq!(t, "hello\nworld");
    }

    #[test]
    fn enter_uses_the_files_line_ending_and_paste_converts_to_it() {
        let (mut e, mut t) = fresh("a\r\nb\r\n");
        assert_eq!(e.ending, "\r\n");
        e.move_to(1, false);
        press(&mut e, &mut t, Key::Enter, false);
        assert_eq!(t, "a\r\n\r\nb\r\n");
        let events = [Event::Paste("x\ny\rz".into())];
        e.handle_events(
            &mut t,
            &Input {
                read_only: false,
                page: 3,
                now: 0.0,
                events: &events,
            },
        );
        assert_eq!(t, "a\r\nx\r\ny\r\nz\r\nb\r\n");
    }

    #[test]
    fn backspace_and_arrows_treat_crlf_as_one_step() {
        let (mut e, mut t) = fresh("a\r\nb");
        e.move_to(3, false);
        press(&mut e, &mut t, Key::Backspace, false);
        assert_eq!(t, "ab");
        let (mut e, mut t) = fresh("a\r\nb");
        e.move_to(1, false);
        press(&mut e, &mut t, Key::ArrowRight, false);
        assert_eq!(e.cursor, 3, "right arrow steps over CRLF");
        press(&mut e, &mut t, Key::ArrowLeft, false);
        assert_eq!(e.cursor, 1);
        // Unicode: one char at a time, never inside a code point.
        let (mut e, mut t) = fresh("日本語");
        e.move_to(t.len(), false);
        press(&mut e, &mut t, Key::Backspace, false);
        assert_eq!(t, "日本");
    }

    #[test]
    fn selection_extends_copies_cuts_and_collapses() {
        let (mut e, mut t) = fresh("one two three");
        press(&mut e, &mut t, Key::ArrowRight, true);
        press(&mut e, &mut t, Key::ArrowRight, true);
        assert_eq!(e.selected(&t), "on");
        let events = [Event::Cut];
        let (_, clip) = e.handle_events(
            &mut t,
            &Input {
                read_only: false,
                page: 3,
                now: 0.0,
                events: &events,
            },
        );
        assert_eq!(clip.as_deref(), Some("on"));
        assert_eq!(t, "e two three");
        press(&mut e, &mut t, Key::ArrowRight, true);
        press(&mut e, &mut t, Key::ArrowRight, true);
        press(&mut e, &mut t, Key::ArrowLeft, false);
        assert!(
            !e.has_selection() && e.cursor == 0,
            "left collapses to the start"
        );
        e.select_all(&t);
        assert_eq!(e.selected(&t), t);
        type_text(&mut e, &mut t, "x");
        assert_eq!(t, "x");
    }

    #[test]
    fn read_only_panes_move_and_copy_but_never_change() {
        let mut e = Editor::default();
        let mut t = String::from("fixed text");
        e.sync(&t, 1);
        let events = [
            Event::Text("zzz".into()),
            Event::Key {
                key: Key::Backspace,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            Event::Key {
                key: Key::ArrowRight,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            Event::Paste("p".into()),
            Event::Cut,
        ];
        let (effect, _) = e.handle_events(
            &mut t,
            &Input {
                read_only: true,
                page: 3,
                now: 0.0,
                events: &events,
            },
        );
        assert_eq!(t, "fixed text");
        assert!(!effect.changed && effect.moved);
    }

    #[test]
    fn vertical_movement_keeps_the_goal_column_and_expands_tabs() {
        let (mut e, mut t) = fresh("abcdef\nab\nabcdef\n\tx\n");
        e.move_to(5, false);
        press(&mut e, &mut t, Key::ArrowDown, false);
        assert_eq!(e.cursor, "abcdef\nab".len(), "short line: end of it");
        press(&mut e, &mut t, Key::ArrowDown, false);
        assert_eq!(
            e.cursor,
            "abcdef\nab\n".len() + 5,
            "goal column 5 is restored"
        );
        press(&mut e, &mut t, Key::ArrowDown, false);
        // A tab is 4 display columns: column 5 is past the tab and the x.
        assert_eq!(e.body(&t, 3), "\tx");
        assert_eq!(e.cursor, t.find("\tx").unwrap() + 2);
        press(&mut e, &mut t, Key::ArrowUp, false);
        press(&mut e, &mut t, Key::ArrowUp, false);
        press(&mut e, &mut t, Key::ArrowUp, false);
        press(&mut e, &mut t, Key::ArrowUp, false);
        assert_eq!(e.cursor, 0, "up from the first line goes to the start");
    }

    #[test]
    fn home_toggles_between_first_character_and_line_start() {
        let (mut e, mut t) = fresh("    indented\n");
        e.move_to(8, false);
        press(&mut e, &mut t, Key::Home, false);
        assert_eq!(e.cursor, 4);
        press(&mut e, &mut t, Key::Home, false);
        assert_eq!(e.cursor, 0);
        press(&mut e, &mut t, Key::End, false);
        assert_eq!(e.cursor, "    indented".len());
    }

    #[test]
    fn word_movement_and_double_click_ranges() {
        let t = "foo.bar  baz_1 +=";
        assert_eq!(Editor::next_word(t, 0), 3);
        assert_eq!(Editor::next_word(t, 3), 4, "punctuation is its own word");
        assert_eq!(Editor::next_word(t, 4), 7);
        assert_eq!(Editor::next_word(t, 7), 14, "spaces are skipped first");
        assert_eq!(Editor::prev_word(t, 14), 9);
        assert_eq!(Editor::prev_word(t, 9), 4);
        let e = {
            let mut e = Editor::default();
            e.sync(t, 1);
            e
        };
        assert_eq!(e.word_range(t, 10), (9, 14));
        assert_eq!(e.word_range(t, 3), (3, 4));
        assert_eq!(
            e.word_range(t, 14),
            (14, 15),
            "the run of spaces under the pointer"
        );
        assert_eq!(
            e.word_range("foo bar", 7),
            (4, 7),
            "end of line selects the last word"
        );
        // Word movement crosses line ends one step at a time.
        let t = "ab\ncd";
        assert_eq!(Editor::next_word(t, 2), 3);
        assert_eq!(Editor::prev_word(t, 3), 2);
    }

    #[test]
    fn tabs_are_expanded_for_display_and_map_back() {
        let d = Display::new("\tab\tc", 4);
        assert_eq!(d.text, "    ab  c");
        assert_eq!(d.column(0), 0);
        assert_eq!(d.column(1), 4);
        assert_eq!(d.column(3), 6);
        assert_eq!(d.column(4), 8);
        assert_eq!(d.char_at(4), 1);
        assert_eq!(d.char_at(1), 0);
        assert_eq!(d.char_at(3), 1, "past the middle of a tab means after it");
        let plain = Display::new("abc", 4);
        assert!(matches!(plain.text, Cow::Borrowed(_)));
        assert_eq!(plain.char_at(2), 2);
    }

    #[test]
    fn highlight_spans_follow_tab_expansion() {
        // "\tab cd": the span covers "cd" (bytes 4..6); displayed as "    ab cd" it is at 7..9.
        let body = "\tab cd";
        let d = Display::new(body, 4);
        assert_eq!(d.text, "    ab cd");
        assert_eq!(d.spans(body, &[(4, 6)]), vec![(7, 9)]);
        // Multi-byte text: the span is in bytes of the original, chars of the display.
        let body = "é\tx";
        let d = Display::new(body, 4);
        assert_eq!(d.text, "é   x");
        assert_eq!(d.spans(body, &[(3, 4)]), vec![(5, 6)]);
        assert_eq!(
            d.spans("abc", &[(2, 9)]),
            Vec::new(),
            "out of range spans are dropped"
        );
    }

    #[test]
    fn stale_line_mapping_follows_inserted_and_deleted_lines() {
        let (mut e, mut t) = fresh("a\nb\nc\nd\n");
        e.move_to(1, false);
        press(&mut e, &mut t, Key::Enter, false); // "a" | "" | b c d
        assert_eq!(e.stale, Some(Stale { line: 0, shift: 1 }));
        assert_eq!(e.buffer_line(0), Some(0));
        assert_eq!(e.buffer_line(1), Some(2), "old line b is now line 2");
        assert_eq!(e.comparison_line(2), 1);
        assert_eq!(
            e.comparison_line(1),
            0,
            "the new line is drawn at its neighbour's row"
        );
        // Join the two lines again: net shift 0 but still structural history.
        press(&mut e, &mut t, Key::Backspace, false);
        assert_eq!(e.stale.map(|s| s.shift), Some(0));
        // Delete two lines at once.
        let (mut e, mut t) = fresh("a\nb\nc\nd\n");
        e.move_to(2, false);
        e.move_to(6, true);
        press(&mut e, &mut t, Key::Backspace, false);
        assert_eq!(t, "a\nd\n");
        assert_eq!(e.stale, Some(Stale { line: 1, shift: -2 }));
        // The edit started at a line start, so line 1 now holds what was line 3 ("d").
        assert_eq!(e.buffer_line(1), Some(1));
        assert_eq!(e.buffer_line(2), None, "deleted line");
        assert_eq!(
            e.buffer_line(3),
            None,
            "its text moved up into line 1, drawn there"
        );
        assert_eq!(e.buffer_line(4), Some(2), "the empty last line");
        assert_eq!(e.body(&t, 1), "d");
    }

    #[test]
    fn sync_rebuilds_when_the_pane_revision_changes() {
        let (mut e, _) = fresh("a\nb\n");
        e.move_to(3, false);
        let mut t = "a\nb\nc\nd\n".to_owned(); // changed behind the editor's back
        e.sync(&t, 1);
        assert_eq!(
            e.index.len(),
            5,
            "a different length is noticed even without a new revision"
        );
        t.replace_range(0..1, "z"); // same length, same revision: nothing to notice
        e.sync(&t, 1);
        assert_eq!(e.index.len(), 5);
        e.sync(&t, 2);
        assert_eq!(e.index.len(), 5);
        t.truncate(1);
        e.sync(&t, 3);
        assert!(e.cursor <= 1 && e.index.len() == 1);
    }

    #[test]
    fn ime_preedit_is_held_apart_and_commit_inserts() {
        let (mut e, mut t) = fresh("ab");
        e.move_to(1, false);
        let events = [Event::Ime(ImeEvent::Preedit("に".into()))];
        e.handle_events(
            &mut t,
            &Input {
                read_only: false,
                page: 3,
                now: 0.0,
                events: &events,
            },
        );
        assert_eq!((e.preedit.as_str(), t.as_str()), ("に", "ab"));
        let events = [Event::Ime(ImeEvent::Commit("日本".into()))];
        e.handle_events(
            &mut t,
            &Input {
                read_only: false,
                page: 3,
                now: 0.0,
                events: &events,
            },
        );
        assert!(e.preedit.is_empty());
        assert_eq!(t, "a日本b");
    }

    proptest! {
        /// The incremental index equals a full rebuild after any edit, including edits that join or
        /// split CRLF pairs.
        #[test]
        fn incremental_index_matches_rebuild(
            start in "[ab\r\n]{0,30}",
            edits in prop::collection::vec((0usize..40, 0usize..10, "[ab\r\n]{0,6}"), 1..8),
        ) {
            let mut text = start;
            let mut index = LineIndex::build(&text);
            for (at, remove, with) in edits {
                let at = at.min(text.len());
                let end = (at + remove).min(text.len());
                text.replace_range(at..end, &with);
                index.apply(&text, at, end - at, with.len());
                let fresh = LineIndex::build(&text);
                prop_assert_eq!(&index.starts, &fresh.starts, "{:?}", text);
            }
        }

        /// Random typing never leaves the caret off a char boundary or out of range.
        #[test]
        fn random_input_keeps_the_caret_valid(
            start in "[a-c日\r\n\t ]{0,20}",
            keys in prop::collection::vec(0usize..14, 1..30),
            texts in prop::collection::vec("[a-c日\n]{0,3}", 30),
        ) {
            let (mut e, mut t) = fresh(&start);
            for (n, k) in keys.iter().enumerate() {
                match k {
                    0 => { press(&mut e, &mut t, Key::ArrowLeft, n % 2 == 0); }
                    1 => { press(&mut e, &mut t, Key::ArrowRight, n % 2 == 0); }
                    2 => { press(&mut e, &mut t, Key::ArrowUp, n % 2 == 0); }
                    3 => { press(&mut e, &mut t, Key::ArrowDown, n % 2 == 0); }
                    4 => { press(&mut e, &mut t, Key::Home, false); }
                    5 => { press(&mut e, &mut t, Key::End, false); }
                    6 => { press(&mut e, &mut t, Key::Backspace, false); }
                    7 => { press(&mut e, &mut t, Key::Delete, false); }
                    8 => { press(&mut e, &mut t, Key::Enter, false); }
                    9 => { press(&mut e, &mut t, Key::Tab, false); }
                    10 => { press(&mut e, &mut t, Key::PageDown, false); }
                    11 => { press(&mut e, &mut t, Key::PageUp, true); }
                    _ => { type_text(&mut e, &mut t, &texts[n]); }
                }
                prop_assert!(e.cursor <= t.len() && t.is_char_boundary(e.cursor));
                prop_assert!(e.anchor <= t.len() && t.is_char_boundary(e.anchor));
                prop_assert_eq!(&e.index.starts, &LineIndex::build(&t).starts);
            }
        }
    }
}
