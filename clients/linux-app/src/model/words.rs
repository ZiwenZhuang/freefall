//! Plain-English phrasing for action lines (`Step.words` in `AppState.swift:525-553`).

/// Turn a protocol action line (e.g. `click 712 116`, `type "Jev"`) into human words.
pub fn step_words(raw: &str) -> String {
    let cleaned = clean_line(raw);
    if cleaned.is_empty() {
        return raw.to_string();
    }
    let cleaned = cleaned.strip_prefix("ink ").unwrap_or(&cleaned).trim();
    let (verb, rest) = split_verb(cleaned);
    let verb_lc = verb.to_ascii_lowercase();

    match verb_lc.as_str() {
        "type" | "write" => {
            let text = if let Some(after_ref) = strip_element_ref(rest) {
                extract_quoted_or_rest(after_ref)
            } else {
                extract_quoted_or_rest(rest)
            };
            if text.is_empty() {
                "Typed".to_string()
            } else {
                format!("Typed \"{text}\"")
            }
        }
        "click" | "rightclick" | "right_click" | "right-click" => "Clicked".to_string(),
        "double" | "doubleclick" | "double_click" | "double-click" => "Double-clicked".to_string(),
        "press" | "key" | "hotkey" => {
            if strip_element_ref(rest).is_some() {
                "Pressed".to_string()
            } else {
                let keys = format_keys(rest);
                if keys.is_empty() {
                    "Pressed".to_string()
                } else {
                    format!("Pressed {keys}")
                }
            }
        }
        "scroll" => "Scrolled".to_string(),
        "drag" => "Dragged".to_string(),
        "move" => "Moved".to_string(),
        "wait" | "sleep" => {
            let ms = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.trim_end_matches("ms").parse::<u64>().ok());
            match ms {
                Some(n) => format!("Waited {n} ms"),
                None => raw.to_string(),
            }
        }
        "say" => {
            let text = extract_quoted_or_rest(rest);
            format!("Said \"{text}\"")
        }
        "done" | "finish" => {
            let text = extract_quoted_or_rest(rest);
            if text.is_empty() {
                "Done".to_string()
            } else {
                text
            }
        }
        "inspect" => "Looked closer".to_string(),
        "focus" => "Focused".to_string(),
        "open" => {
            let name = extract_quoted_or_rest(rest);
            if name.is_empty() {
                "Opened".to_string()
            } else {
                format!("Opened {name}")
            }
        }
        "point" => {
            let label = extract_quoted_only(rest);
            if label.is_empty() {
                "Pointed".to_string()
            } else {
                format!("Pointed at \"{label}\"")
            }
        }
        "circle" => "Circled".to_string(),
        "arrow" => "Drew an arrow".to_string(),
        "highlight" => "Highlighted".to_string(),
        "clear" => "Cleared the drawings".to_string(),
        _ => raw.to_string(),
    }
}

fn clean_line(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Strip leading bullets.
    for prefix in ["- ", "* ", "• "] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim().to_string();
            break;
        }
    }
    // Strip wrapping backticks.
    s = s.trim_matches('`').trim().to_string();
    // Normalize smart quotes.
    s = s
        .replace(['\u{201C}', '\u{201D}'], "\"")
        .replace(['\u{2018}', '\u{2019}'], "'");
    // Normalize `verb(a, b)` -> `verb a b`.
    if let Some(open) = s.find('(')
        && s.ends_with(')')
        && !s[..open].contains(' ')
    {
        let head = &s[..open];
        let inner = &s[open + 1..s.len() - 1];
        s = format!("{head} {}", inner.replace(',', " "));
    }
    s
}

fn split_verb(s: &str) -> (&str, &str) {
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], s[i..].trim()),
        None => (s, ""),
    }
}

fn strip_element_ref(rest: &str) -> Option<&str> {
    let r = rest.trim_start();
    let after_hash = r.strip_prefix('#')?;
    let digits = after_hash
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digits == 0 {
        return None;
    }
    Some(after_hash[digits..].trim_start())
}

fn extract_quoted_only(s: &str) -> String {
    let s = s.trim();
    let Some(start) = s.find('"') else {
        return String::new();
    };
    let rest = &s[start + 1..];
    let mut out = String::new();
    let mut esc = false;
    for ch in rest.chars() {
        if esc {
            out.push(ch);
            esc = false;
        } else if ch == '\\' {
            esc = true;
        } else if ch == '"' {
            return out;
        } else {
            out.push(ch);
        }
    }
    out
}

fn extract_quoted_or_rest(s: &str) -> String {
    let quoted = extract_quoted_only(s);
    if !quoted.is_empty() || s.contains('"') {
        return quoted;
    }
    s.trim().to_string()
}

fn format_keys(rest: &str) -> String {
    let parts: Vec<&str> = rest
        .split(|c: char| c.is_whitespace() || c == '+')
        .filter(|p| !p.is_empty())
        .collect();
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_spec_verbs() {
        assert_eq!(step_words(r#"type "Jev""#), r#"Typed "Jev""#);
        assert_eq!(step_words(r#"type #3 "hello""#), r#"Typed "hello""#);
        assert_eq!(step_words("click 712 116"), "Clicked");
        assert_eq!(step_words("double 100 200"), "Double-clicked");
        assert_eq!(step_words("press ctrl c"), "Pressed ctrl+c");
        assert_eq!(step_words("press #5"), "Pressed");
        assert_eq!(step_words("scroll 100 100 0 -3"), "Scrolled");
        assert_eq!(step_words("drag 1 2 3 4"), "Dragged");
        assert_eq!(step_words("move 10 20"), "Moved");
        assert_eq!(step_words("wait 500"), "Waited 500 ms");
        assert_eq!(step_words(r#"say "hi""#), r#"Said "hi""#);
        assert_eq!(step_words(r#"done "All set""#), "All set");
        assert_eq!(step_words("done"), "Done");
        assert_eq!(step_words("inspect 10 20 30 40"), "Looked closer");
        assert_eq!(step_words("focus #1"), "Focused");
        assert_eq!(step_words(r#"open "Firefox""#), "Opened Firefox");
        assert_eq!(step_words("point 100 200"), "Pointed");
        assert_eq!(step_words(r#"point 100 200 "Search here""#), r#"Pointed at "Search here""#);
        assert_eq!(step_words("ink circle 10 20 30"), "Circled");
        assert_eq!(step_words("arrow 1 2 3 4"), "Drew an arrow");
        assert_eq!(step_words("highlight 1 2 3 4"), "Highlighted");
        assert_eq!(step_words("clear"), "Cleared the drawings");
        assert_eq!(step_words("unknown_op 123"), "unknown_op 123");
    }
}
