//! Every keyboard shortcut in one table. Modifiers match exactly (so Ctrl+Shift+S is never also
//! Ctrl+S), and the command key is Cmd on macOS and Ctrl elsewhere.

use crate::app::*;
use eframe::egui::{self, Key, Modifiers};
use qiff::diff::CompareMode;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    Do(Action),
    Find,
    CopyLeft,
    CopyRight,
    Mode(qiff::diff::CompareMode),
    LeavePair,
    Zoom(i8),
}

pub(crate) struct Binding {
    pub(crate) key: Key,
    pub(crate) modifiers: Modifiers,
    pub(crate) command: Command,
}

const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::COMMAND
};

const ALT_SHIFT: Modifiers = Modifiers {
    alt: true,
    shift: true,
    ..Modifiers::NONE
};

const fn bind(key: Key, modifiers: Modifiers, command: Command) -> Binding {
    Binding {
        key,
        modifiers,
        command,
    }
}

pub(crate) const BINDINGS: &[Binding] = &[
    bind(Key::ArrowDown, Modifiers::ALT, Command::Do(Action::Next)),
    bind(Key::ArrowUp, Modifiers::ALT, Command::Do(Action::Previous)),
    bind(Key::F3, Modifiers::NONE, Command::Do(Action::Next)),
    bind(Key::F3, Modifiers::SHIFT, Command::Do(Action::Previous)),
    bind(Key::N, CMD, Command::Do(Action::NewComparison)),
    bind(Key::S, CMD, Command::Do(Action::Save)),
    bind(Key::S, CMD_SHIFT, Command::Do(Action::SaveAs)),
    bind(Key::R, CMD, Command::Do(Action::Reload)),
    bind(Key::F5, Modifiers::NONE, Command::Do(Action::Reload)),
    bind(Key::F, CMD, Command::Find),
    bind(Key::F9, Modifiers::NONE, Command::Do(Action::ToggleMap)),
    bind(Key::PageDown, Modifiers::ALT, Command::Do(Action::NextPane)),
    bind(Key::PageUp, Modifiers::ALT, Command::Do(Action::PrevPane)),
    bind(Key::ArrowLeft, Modifiers::ALT, Command::CopyLeft),
    bind(Key::ArrowRight, Modifiers::ALT, Command::CopyRight),
    bind(Key::W, CMD, Command::Do(Action::Close)),
    // One history for block actions and typing, taken before a focused pane editor sees the keys.
    bind(Key::Z, CMD_SHIFT, Command::Do(Action::Redo)),
    bind(Key::Y, CMD, Command::Do(Action::Redo)),
    bind(Key::Z, CMD, Command::Do(Action::Undo)),
    // Comparison modes (plan 4.3).
    bind(
        Key::Num1,
        ALT_SHIFT,
        Command::Mode(CompareMode::Reference(0)),
    ),
    bind(
        Key::Num2,
        ALT_SHIFT,
        Command::Mode(CompareMode::Reference(1)),
    ),
    bind(
        Key::Num3,
        ALT_SHIFT,
        Command::Mode(CompareMode::Reference(2)),
    ),
    bind(
        Key::Num4,
        ALT_SHIFT,
        Command::Mode(CompareMode::Reference(3)),
    ),
    bind(Key::Num0, ALT_SHIFT, Command::Mode(CompareMode::Chain)),
    bind(Key::G, ALT_SHIFT, Command::Mode(CompareMode::Groups)),
    bind(Key::Escape, Modifiers::NONE, Command::LeavePair),
    bind(Key::Equals, CMD, Command::Zoom(1)),
    bind(Key::Plus, CMD, Command::Zoom(1)),
    bind(Key::Plus, CMD_SHIFT, Command::Zoom(1)),
    bind(Key::Equals, CMD_SHIFT, Command::Zoom(1)),
    bind(Key::Minus, CMD, Command::Zoom(-1)),
    bind(Key::Num0, CMD, Command::Zoom(0)),
];

/// Consumes and returns the commands whose keys were pressed. Undo and redo are left alone while
/// a text field other than a pane editor has focus, so that field keeps its own undo.
pub(crate) fn take_commands(input: &mut egui::InputState, other_text_field: bool) -> Vec<Command> {
    let mut found = Vec::new();
    for binding in BINDINGS {
        let history = matches!(
            binding.command,
            Command::Do(Action::Undo) | Command::Do(Action::Redo)
        );
        // Match the modifiers the key event itself carried, exactly.
        let pressed = input.events.iter().any(|event| {
            matches!(event, egui::Event::Key { key, pressed: true, modifiers, .. }
                if *key == binding.key && modifiers.matches_exact(binding.modifiers))
        });
        if (history && other_text_field) || !pressed {
            continue;
        }
        if input.consume_key(binding.modifiers, binding.key) {
            found.push(binding.command);
        }
    }
    found
}

impl QiffApp {
    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        // A dialog that asks a question owns the keyboard.
        if self.pending.is_some() || self.conflict.is_some() {
            return;
        }
        let other_text_field = ctx.wants_keyboard_input() && !self.editor_focused;
        let commands = ctx.input_mut(|i| take_commands(i, other_text_field));
        for command in commands {
            match command {
                Command::Do(action) => self.action(action, ctx),
                Command::Find => self.find_open = true,
                Command::CopyLeft => {
                    let focus = self.workspace().focused_pane;
                    if focus > 0 {
                        self.replace(focus, focus - 1);
                    }
                }
                Command::Mode(mode) => self.set_mode(mode),
                Command::LeavePair => self.leave_pair(),
                Command::Zoom(step) => self.zoom(ctx, step),
                Command::CopyRight => {
                    let focus = self.workspace().focused_pane;
                    if focus + 1 < self.workspace().pane_count() {
                        self.replace(focus, focus + 1);
                    }
                }
            }
        }
        // The pane editors set this again while they are drawn.
        self.editor_focused = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `take_commands` returns when exactly this key and these modifiers are pressed.
    fn press(key: Key, modifiers: Modifiers, other_text_field: bool) -> Vec<Command> {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            modifiers,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let mut found = Vec::new();
        let _ = ctx.run(input, |ctx| {
            found = ctx.input_mut(|i| take_commands(i, other_text_field));
        });
        found
    }

    #[test]
    fn every_binding_triggers_only_its_own_command() {
        for binding in BINDINGS {
            let found = press(binding.key, binding.modifiers, false);
            assert_eq!(
                found,
                vec![binding.command],
                "{:?} {:?}",
                binding.modifiers,
                binding.key
            );
        }
    }

    #[test]
    fn no_two_bindings_share_a_key_and_modifiers() {
        for (i, a) in BINDINGS.iter().enumerate() {
            for b in &BINDINGS[i + 1..] {
                assert!(
                    a.key != b.key || a.modifiers != b.modifiers,
                    "duplicate binding for {:?}",
                    a.key
                );
            }
        }
    }

    #[test]
    fn save_as_does_not_also_save_and_redo_does_not_also_undo() {
        // B05: Ctrl+Shift+S used to fire Save first and overwrite the original.
        assert_eq!(
            press(Key::S, CMD_SHIFT, false),
            vec![Command::Do(Action::SaveAs)]
        );
        assert_eq!(
            press(Key::Z, CMD_SHIFT, false),
            vec![Command::Do(Action::Redo)]
        );
        // Extra modifiers match nothing.
        let alt_save = Modifiers { alt: true, ..CMD };
        assert!(press(Key::S, alt_save, false).is_empty());
    }

    #[test]
    fn undo_and_redo_are_left_to_other_text_fields() {
        // B17: the Find box keeps its own Ctrl+Z.
        assert!(press(Key::Z, CMD, true).is_empty());
        assert!(press(Key::Z, CMD_SHIFT, true).is_empty());
        assert_eq!(press(Key::S, CMD, true), vec![Command::Do(Action::Save)]);
    }
}
