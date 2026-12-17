//! Key names the command grammar accepts, normalized like `Keys.swift` and
//! `freefall/act/keys.py`: one canonical name per key ("control", "option",
//! "cmd", "return", "escape", "delete" for Backspace, "forwarddelete", ...).
//! The OS crates map these names to their own key codes.

/// Canonical key names (the keys of the Swift `Keys.codes` table).
pub const KEYS: &[&str] = &[
    // letters
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v",
    "w", "x", "y", "z", //
    // digits
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", //
    // punctuation
    "=", "+", "-", "]", "[", "'", ";", "\\", ",", "/", ".", "`", //
    // named keys
    "return", "tab", "space", "delete", "escape", "forwarddelete", "home", "end", "pageup", "pagedown", "left",
    "right", "down", "up", "help", "capslock", "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11",
    "f12", "volumeup", "volumedown", "mute", //
    // modifiers
    "cmd", "shift", "option", "control", "fn", "rightcmd", "rightshift", "rightoption", "rightcontrol",
];

/// Modifier keys (held while the main key of a combo is pressed).
pub const MODIFIERS: &[&str] =
    &["shift", "control", "option", "cmd", "fn", "rightshift", "rightcontrol", "rightoption", "rightcmd"];

const ALIASES: &[(&str, &str)] = &[
    ("command", "cmd"), ("meta", "cmd"), ("super", "cmd"), ("win", "cmd"), ("⌘", "cmd"),
    ("alt", "option"), ("opt", "option"), ("⌥", "option"),
    ("ctrl", "control"), ("ctl", "control"), ("⌃", "control"),
    ("⇧", "shift"),
    ("enter", "return"), ("ret", "return"), ("↩", "return"),
    ("esc", "escape"),
    ("backspace", "delete"), ("bksp", "delete"), ("del", "forwarddelete"),
    ("pgup", "pageup"), ("pgdn", "pagedown"), ("page_up", "pageup"), ("page_down", "pagedown"),
    ("arrowleft", "left"), ("arrowright", "right"), ("arrowup", "up"), ("arrowdown", "down"),
    ("spacebar", "space"), ("minus", "-"), ("equal", "="), ("equals", "="), ("comma", ","),
    ("period", "."), ("slash", "/"), ("backslash", "\\"), ("semicolon", ";"), ("quote", "'"),
    ("backtick", "`"), ("grave", "`"), ("plus", "+"),
];

pub fn is_modifier(key: &str) -> bool {
    MODIFIERS.contains(&key)
}

/// The canonical name of `name`, or None for an unknown key.
pub fn normalize(name: &str) -> Option<String> {
    let k = name.trim().to_lowercase();
    if k.is_empty() {
        return None;
    }
    if k.chars().count() == 1 && KEYS.contains(&k.as_str()) {
        return Some(k);
    }
    let a = ALIASES.iter().find(|(from, _)| *from == k).map(|(_, to)| to.to_string()).unwrap_or(k);
    KEYS.contains(&a.as_str()).then_some(a)
}

/// "cmd+shift+t" -> ["cmd", "shift", "t"]; None if any key is unknown.
/// "cmd++" is cmd and the plus key.
pub fn parse_combo(combo: &str) -> Option<Vec<String>> {
    let text = combo.trim();
    if text == "+" {
        return None;
    }
    let squashed: String = text.chars().filter(|c| *c != ' ').collect();
    let mut parts: Vec<String> = squashed.split('+').map(str::to_string).collect();
    if parts.len() >= 2 && parts.last().is_some_and(String::is_empty) && text.ends_with("++") {
        parts.truncate(parts.len() - 2);
        parts.push("+".into());
    }
    let mut keys = Vec::new();
    for p in parts {
        if p.is_empty() {
            return None;
        }
        keys.push(normalize(&p)?);
    }
    (!keys.is_empty()).then_some(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_aliases_and_rejects_unknown_keys() {
        assert_eq!(normalize("Ctrl").as_deref(), Some("control"));
        assert_eq!(normalize("ENTER").as_deref(), Some("return"));
        assert_eq!(normalize("esc").as_deref(), Some("escape"));
        assert_eq!(normalize("backspace").as_deref(), Some("delete"));
        assert_eq!(normalize("⌘").as_deref(), Some("cmd"));
        assert_eq!(normalize("A").as_deref(), Some("a"));
        assert_eq!(normalize("f12").as_deref(), Some("f12"));
        assert_eq!(normalize("hyper"), None);
        assert_eq!(normalize(""), None);
    }

    #[test]
    fn parses_combos_like_swift() {
        assert_eq!(parse_combo("cmd+shift+t").unwrap(), ["cmd", "shift", "t"]);
        assert_eq!(parse_combo("ctrl + alt + delete").unwrap(), ["control", "option", "delete"]);
        assert_eq!(parse_combo("cmd++").unwrap(), ["cmd", "+"]);
        assert_eq!(parse_combo("+"), None);
        assert_eq!(parse_combo("a++b"), None);
        assert_eq!(parse_combo("cmd+nope"), None);
        assert!(is_modifier("rightcmd") && !is_modifier("a"));
    }
}
