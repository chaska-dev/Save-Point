//! Global shortcuts as the user sees them ("Ctrl+Alt+O") and as Windows
//! registers them (modifier flags plus a virtual-key code).

use std::fmt;

/// A key that can end a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `A`-`Z` or `0`-`9`, stored uppercase.
    Char(char),
    /// `F1`-`F24`.
    Function(u8),
}

/// One or more modifiers plus a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: Key,
}

impl Shortcut {
    /// Builds a shortcut from a key pressed in Settings: `text` is what
    /// Slint reports for the key. Needs a modifier, except for F keys
    /// (Shift alone is not enough: Shift+A types a letter).
    pub fn from_press(text: &str, ctrl: bool, alt: bool, shift: bool, win: bool) -> Option<Self> {
        let key = key_from_text(text)?;
        let shortcut = Self {
            ctrl,
            alt,
            shift,
            win,
            key,
        };
        shortcut.is_usable().then_some(shortcut)
    }

    /// Reads the saved form, such as `Ctrl+Alt+O` (case and spaces do not
    /// matter).
    pub fn parse(text: &str) -> Option<Self> {
        let (mut ctrl, mut alt, mut shift, mut win) = (false, false, false, false);
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" => alt = true,
                "shift" => shift = true,
                "win" | "super" | "meta" => win = true,
                other => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(key_from_name(other)?);
                }
            }
        }
        let shortcut = Self {
            ctrl,
            alt,
            shift,
            win,
            key: key?,
        };
        shortcut.is_usable().then_some(shortcut)
    }

    fn is_usable(&self) -> bool {
        match self.key {
            Key::Function(_) => true,
            Key::Char(_) => self.ctrl || self.alt || self.win,
        }
    }

    /// Windows `MOD_*` flags (without `MOD_NOREPEAT`).
    pub fn modifiers(&self) -> u32 {
        const MOD_ALT: u32 = 0x1;
        const MOD_CONTROL: u32 = 0x2;
        const MOD_SHIFT: u32 = 0x4;
        const MOD_WIN: u32 = 0x8;
        let flag = |on: bool, bit: u32| if on { bit } else { 0 };
        flag(self.alt, MOD_ALT)
            | flag(self.ctrl, MOD_CONTROL)
            | flag(self.shift, MOD_SHIFT)
            | flag(self.win, MOD_WIN)
    }

    /// Windows virtual-key code.
    pub fn virtual_key(&self) -> u32 {
        const VK_F1: u32 = 0x70;
        match self.key {
            // Letters and digits share their ASCII code.
            Key::Char(c) => c as u32,
            Key::Function(n) => VK_F1 + u32::from(n) - 1,
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.win, "Win+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        match self.key {
            Key::Char(c) => write!(f, "{c}"),
            Key::Function(n) => write!(f, "F{n}"),
        }
    }
}

fn key_from_name(name: &str) -> Option<Key> {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => char_key(c),
        _ => {
            let number: u8 = name.strip_prefix(['f', 'F'])?.parse().ok()?;
            (1..=24).contains(&number).then_some(Key::Function(number))
        }
    }
}

/// Slint sends F keys as private-use characters (U+F704 is F1).
fn key_from_text(text: &str) -> Option<Key> {
    const SLINT_F1: u32 = 0xF704;
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let code = u32::from(c);
    if (SLINT_F1..SLINT_F1 + 24).contains(&code) {
        return Some(Key::Function((code - SLINT_F1 + 1) as u8));
    }
    char_key(c)
}

fn char_key(c: char) -> Option<Key> {
    let c = c.to_ascii_uppercase();
    (c.is_ascii_uppercase() || c.is_ascii_digit()).then_some(Key::Char(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_prints_the_saved_form() {
        let shortcut = Shortcut::parse("ctrl + alt + o").expect("parse");
        assert_eq!(shortcut.to_string(), "Ctrl+Alt+O");
        assert_eq!(shortcut.modifiers(), 0x3);
        assert_eq!(shortcut.virtual_key(), u32::from(b'O'));
        let f = Shortcut::parse("Shift+F9").expect("parse");
        assert_eq!(f.to_string(), "Shift+F9");
        assert_eq!(f.virtual_key(), 0x78);
    }

    #[test]
    fn rejects_what_cannot_be_a_shortcut() {
        for text in [
            "",
            "O",
            "Shift+O",
            "Ctrl",
            "Ctrl+Alt",
            "Ctrl+O+P",
            "Ctrl+F25",
            "Ctrl+Space",
            "Ctrl+é",
        ] {
            assert_eq!(Shortcut::parse(text), None, "{text}");
        }
        assert!(Shortcut::parse("F7").is_some());
    }

    #[test]
    fn builds_from_a_key_press() {
        let shortcut = Shortcut::from_press("p", true, false, true, false).expect("press");
        assert_eq!(shortcut.to_string(), "Ctrl+Shift+P");
        let f1 = Shortcut::from_press("\u{F704}", false, false, false, false).expect("f1");
        assert_eq!(f1.to_string(), "F1");
        assert_eq!(Shortcut::from_press("p", false, false, false, false), None);
        assert_eq!(
            Shortcut::from_press("\u{1b}", true, false, false, false),
            None
        );
    }
}
