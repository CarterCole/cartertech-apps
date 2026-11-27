//! The keyboard shortcuts: which key does what, and when it does nothing. They can be
//! turned off (WCAG 2.1 success criterion 2.1.4), and the single characters never act
//! while the person is typing.

/// What a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// `c`
    Compose,
    /// `r`
    Reply,
    /// `a`
    ReplyAll,
    /// `f`
    Forward,
    /// Control or Command with Enter, in the compose screen.
    Send,
}

/// A key pressed.
#[derive(Debug, Clone, Copy, Default)]
pub struct Key<'a> {
    /// `KeyboardEvent.key`.
    pub key: &'a str,
    /// Control or Command is held.
    pub command: bool,
    /// Alt is held.
    pub alt: bool,
    /// The focus is where text is typed or chosen.
    pub typing: bool,
    /// The key repeats, or is part of composing a character.
    pub held: bool,
}

/// The shortcuts and what the app says about them.
pub const HELP: [(&str, &str); 5] = [
    ("c", "Compose a new message"),
    ("r", "Reply"),
    ("a", "Reply to all"),
    ("f", "Forward"),
    ("Ctrl or ⌘ + Enter", "Send"),
];

/// The shortcut `key` is, if any.
pub fn shortcut(key: Key<'_>, enabled: bool) -> Option<Shortcut> {
    if !enabled || key.alt || key.held {
        return None;
    }
    if key.command {
        return (key.key == "Enter").then_some(Shortcut::Send);
    }
    if key.typing {
        return None;
    }
    match key.key {
        "c" => Some(Shortcut::Compose),
        "r" => Some(Shortcut::Reply),
        "a" => Some(Shortcut::ReplyAll),
        "f" => Some(Shortcut::Forward),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_characters_act_only_outside_text_and_all_can_be_turned_off() {
        let key = |key| Key {
            key,
            ..Key::default()
        };
        assert_eq!(shortcut(key("c"), true), Some(Shortcut::Compose));
        assert_eq!(shortcut(key("r"), true), Some(Shortcut::Reply));
        assert_eq!(shortcut(key("a"), true), Some(Shortcut::ReplyAll));
        assert_eq!(shortcut(key("f"), true), Some(Shortcut::Forward));
        for k in ["C", "x", "Enter"] {
            assert_eq!(shortcut(key(k), true), None, "{k}");
        }
        for k in ["c", "r", "a", "f"] {
            assert_eq!(shortcut(key(k), false), None);
            for silent in [
                Key {
                    typing: true,
                    ..key(k)
                },
                Key {
                    command: true,
                    ..key(k)
                },
                Key {
                    alt: true,
                    ..key(k)
                },
                Key {
                    held: true,
                    ..key(k)
                },
            ] {
                assert_eq!(shortcut(silent, true), None, "{silent:?}");
            }
        }
        let send = Key {
            command: true,
            typing: true,
            ..key("Enter")
        };
        assert_eq!(shortcut(send, true), Some(Shortcut::Send));
        assert_eq!(shortcut(send, false), None);
    }
}
