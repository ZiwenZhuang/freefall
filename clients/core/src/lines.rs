//! The command lines the brain sends in `computer.commands`, mirroring
//! `app/Sources/FreefallCore/Commands.swift` and `freefall/commands.py`:
//!
//! ```text
//! move X Y            click X Y [left|right|middle] [xN]    double X Y
//! drag X1 Y1 X2 Y2    scroll X Y DX DY                       type "text"
//! press KEY[+KEY]     hold KEY | release KEY                 wait MS
//! hold mouse [left|right|middle] | release mouse
//! inspect X Y W H     say "short spoken reply"               done "summary"
//! task add "..." | task activate ID | task done ID | note "..."
//! press #N | click #N    type #N "text"    focus #N
//! open "Safari" | open "Downloads"
//! point X Y ["label"] | point #N ["label"]
//! circle X Y R    arrow X1 Y1 X2 Y2    highlight X Y W H    clear
//! (also accepts `ink ` prefix, bullets, numbering, backticks, `click(10, 20)`,
//!  smart quotes, and verb aliases)
//! ```

use crate::keys;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

impl Button {
    pub fn parse(s: &str) -> Option<Button> {
        match s {
            "left" => Some(Button::Left),
            "right" => Some(Button::Right),
            "middle" => Some(Button::Middle),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Button::Left => "left",
            Button::Right => "right",
            Button::Middle => "middle",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Move { x: i64, y: i64 },
    Click { x: i64, y: i64, button: Button, count: u32 },
    Double { x: i64, y: i64 },
    Drag { x1: i64, y1: i64, x2: i64, y2: i64 },
    Scroll { x: i64, y: i64, dx: i64, dy: i64 },
    Type { text: String },
    Press { keys: Vec<String> },
    Hold { key: String },
    /// `"all"` releases every held key and mouse button.
    Release { key: String },
    HoldMouse { button: Button },
    ReleaseMouse,
    Wait { ms: u64 },
    Inspect { x: i64, y: i64, w: i64, h: i64 },
    Say { text: String },
    Done { text: String },
    Note { text: String },
    TaskAdd { text: String },
    TaskActivate { id: i64 },
    TaskDone { id: i64 },
    PressElement { n: u32 },
    TypeElement { n: u32, text: String },
    FocusElement { n: u32 },
    Open { target: String },
    PointAt { x: i64, y: i64, label: String },
    PointElement { n: u32, label: String },
    Circle { x: i64, y: i64, r: i64 },
    Arrow { x1: i64, y1: i64, x2: i64, y2: i64 },
    Highlight { x: i64, y: i64, w: i64, h: i64 },
    ClearInk,
}

pub const MAX_TYPE_CHARS: usize = 2_000;
pub const MAX_WAIT_MS: u64 = 10_000;
pub const MAX_ELEMENT_ID: u32 = 100_000;
pub const MAX_OPEN_CHARS: usize = 200;
pub const MAX_LABEL_CHARS: usize = 120;

const INK_VERBS: &[&str] = &["circle", "arrow", "highlight", "clear"];
const VERBS: &[&str] = &[
    "move", "click", "double", "drag", "scroll", "type", "press", "hold", "release", "wait",
    "inspect", "say", "done", "task", "note", "focus", "open", "point", "ink", "circle", "arrow",
    "highlight", "clear",
];

fn verb_alias(v: &str) -> &str {
    match v {
        "doubleclick" | "double_click" | "dblclick" => "double",
        "rightclick" | "right_click" => "click",
        "mouse_move" | "hover" => "move",
        "key" | "hotkey" | "keypress" => "press",
        "sleep" => "wait",
        "finish" => "done",
        "write" => "type",
        other => other,
    }
}

impl Line {
    /// The element id for element commands (`press #N`, `type #N`, `focus #N`, `point #N`).
    pub fn element(&self) -> Option<u32> {
        match *self {
            Line::PressElement { n }
            | Line::TypeElement { n, .. }
            | Line::FocusElement { n }
            | Line::PointElement { n, .. } => Some(n),
            _ => None,
        }
    }

    pub fn is_element(&self) -> bool {
        self.element().is_some()
    }

    /// What Guide mode lets through: speech, notes, waits, a look, points and ink.
    /// Everything else would post input or change an app and is refused in Guide.
    pub fn is_guide_safe(&self) -> bool {
        matches!(
            self,
            Line::Say { .. }
                | Line::Done { .. }
                | Line::Note { .. }
                | Line::TaskAdd { .. }
                | Line::TaskActivate { .. }
                | Line::TaskDone { .. }
                | Line::Wait { .. }
                | Line::Inspect { .. }
                | Line::PointAt { .. }
                | Line::PointElement { .. }
                | Line::Circle { .. }
                | Line::Arrow { .. }
                | Line::Highlight { .. }
                | Line::ClearInk
        )
    }

    /// Point and ink lines: drawn on the overlay, nothing else.
    pub fn is_show(&self) -> bool {
        matches!(
            self,
            Line::PointAt { .. }
                | Line::PointElement { .. }
                | Line::Circle { .. }
                | Line::Arrow { .. }
                | Line::Highlight { .. }
                | Line::ClearInk
        )
    }

    pub fn verb(&self) -> &'static str {
        match self {
            Line::Move { .. } => "move",
            Line::Click { .. } => "click",
            Line::Double { .. } => "double",
            Line::Drag { .. } => "drag",
            Line::Scroll { .. } => "scroll",
            Line::Type { .. } | Line::TypeElement { .. } => "type",
            Line::Press { .. } | Line::PressElement { .. } => "press",
            Line::Hold { .. } | Line::HoldMouse { .. } => "hold",
            Line::Release { .. } | Line::ReleaseMouse => "release",
            Line::Wait { .. } => "wait",
            Line::Inspect { .. } => "inspect",
            Line::Say { .. } => "say",
            Line::Done { .. } => "done",
            Line::Note { .. } => "note",
            Line::TaskAdd { .. } | Line::TaskActivate { .. } | Line::TaskDone { .. } => "task",
            Line::FocusElement { .. } => "focus",
            Line::Open { .. } => "open",
            Line::PointAt { .. } | Line::PointElement { .. } => "point",
            Line::Circle { .. } => "circle",
            Line::Arrow { .. } => "arrow",
            Line::Highlight { .. } => "highlight",
            Line::ClearInk => "clear",
        }
    }

    /// Commands that change the outside world.
    pub fn is_mutating(&self) -> bool {
        matches!(
            self.verb(),
            "click" | "double" | "drag" | "type" | "press" | "hold" | "scroll" | "focus" | "open"
        )
    }

    /// The frame-pixel point a pointer line acts on (first point for drag, center for inspect).
    pub fn point(&self) -> Option<(i64, i64)> {
        match *self {
            Line::Move { x, y }
            | Line::Click { x, y, .. }
            | Line::Double { x, y }
            | Line::Scroll { x, y, .. }
            | Line::PointAt { x, y, .. } => Some((x, y)),
            Line::Drag { x1, y1, .. } => Some((x1, y1)),
            Line::Inspect { x, y, w, h } => Some((x + w / 2, y + h / 2)),
            _ => None,
        }
    }

    pub fn posts_input(&self) -> bool {
        !matches!(
            self,
            Line::Say { .. }
                | Line::Done { .. }
                | Line::Note { .. }
                | Line::TaskAdd { .. }
                | Line::TaskActivate { .. }
                | Line::TaskDone { .. }
                | Line::Wait { .. }
                | Line::Inspect { .. }
                | Line::PointAt { .. }
                | Line::PointElement { .. }
                | Line::Circle { .. }
                | Line::Arrow { .. }
                | Line::Highlight { .. }
                | Line::ClearInk
        )
    }
}

/// Unquote a single- or double-quoted string with `\n \t \" \' \\` escapes.
/// If not enclosed in matching quotes, returns the trimmed text as-is.
fn unquote_lenient(text: &str) -> String {
    let s = text.trim();
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    if !matches!(first, '"' | '\'') || s.len() < 2 || !s.ends_with(first) {
        return s.to_string();
    }
    let inner = &s[first.len_utf8()..s.len() - first.len_utf8()];
    let mut out = String::with_capacity(inner.len());
    let mut it = inner.chars();
    while let Some(ch) = it.next() {
        if ch == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(c @ ('"' | '\'' | '\\')) => out.push(c),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Parse one double-quoted string with `\\ \" \n \t` escapes. Returns `(text, rest)`.
pub fn unquote(s: &str) -> Result<(String, &str), String> {
    let s = s.trim_start();
    let mut chars = s.char_indices();
    if !matches!(chars.next(), Some((_, '"'))) {
        return Err("expected a quoted string".into());
    }
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Ok((out, &s[i + 1..])),
            '\\' => match chars.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, c @ ('"' | '\\'))) => out.push(c),
                _ => return Err("bad escape".into()),
            },
            c => out.push(c),
        }
    }
    Err("unterminated string".into())
}

fn is_quoted(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    matches!(first, '"' | '\'') && s.len() >= 2 && s.ends_with(first)
}

fn clean(line: &str) -> String {
    let mut s = line
        .replace(['\u{201C}', '\u{201D}', '\u{201E}'], "\"")
        .replace(['\u{2018}', '\u{2019}'], "'");
    s = s.trim().to_string();

    // Strip one prefix: bullets `[-*•>]+ \s*`, numbered list `\d+[.)]\s+`, or leading backticks `` `+ ``
    let bytes = s.as_bytes();
    if !bytes.is_empty() {
        let first_ch = s.chars().next().unwrap();
        if matches!(first_ch, '-' | '*' | '\u{2022}' | '>') {
            let mut idx = 0;
            for (i, c) in s.char_indices() {
                if matches!(c, '-' | '*' | '\u{2022}' | '>') {
                    idx = i + c.len_utf8();
                } else {
                    break;
                }
            }
            s = s[idx..].trim_start().to_string();
        } else if first_ch == '`' {
            s = s.trim_start_matches('`').to_string();
        } else if first_ch.is_ascii_digit() {
            let mut idx = 0;
            for (i, c) in s.char_indices() {
                if c.is_ascii_digit() {
                    idx = i + 1;
                } else {
                    break;
                }
            }
            let after = &s[idx..];
            if (after.starts_with('.') || after.starts_with(')'))
                && after[1..].starts_with(char::is_whitespace)
            {
                s = after[1..].trim_start().to_string();
            }
        }
    }
    while s.ends_with('`') {
        s.pop();
    }
    s = s.trim().to_string();

    // `click(10, 20)` or `click(10, 20);` -> `click 10, 20`
    let no_semi = s.strip_suffix(';').unwrap_or(&s).trim_end();
    if let Some(open) = no_semi.find('(')
        && no_semi.ends_with(')')
        && open > 0
        && no_semi[..open].chars().all(|c| c.is_ascii_alphabetic() || c == '_')
    {
        let inner = &no_semi[open + 1..no_semi.len() - 1];
        s = format!("{} {}", &no_semi[..open], inner);
    }
    s
}

fn is_number(t: &str) -> bool {
    let s = t.strip_prefix('-').unwrap_or(t);
    if s.is_empty() {
        return false;
    }
    let mut parts = s.split('.');
    let Some(int_part) = parts.next() else {
        return false;
    };
    if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    match parts.next() {
        None => true,
        Some(frac) => {
            !frac.is_empty() && frac.bytes().all(|b| b.is_ascii_digit()) && parts.next().is_none()
        }
    }
}

fn nums(tokens: &[&str], n: usize) -> Option<Vec<i64>> {
    if tokens.len() < n {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for &t in &tokens[..n] {
        if !is_number(t) {
            return None;
        }
        let d: f64 = t.parse().ok()?;
        if !d.is_finite() || d < i32::MIN as f64 || d > i32::MAX as f64 {
            return None;
        }
        out.push(d.round_ties_even() as i64);
    }
    Some(out)
}

fn split_tokens(s: &str) -> Vec<&str> {
    s.split(|c| matches!(c, ' ' | ',' | '\t'))
        .filter(|t| !t.is_empty())
        .collect()
}

fn parse_label(raw: &str) -> Option<String> {
    let mut tail = raw.trim();
    if let Some(rest) = tail.strip_prefix(':') {
        tail = rest.trim();
    }
    if tail.is_empty() {
        return Some(String::new());
    }
    if !is_quoted(tail) {
        return None;
    }
    let text: String = unquote_lenient(tail)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().count() > MAX_LABEL_CHARS || text.chars().any(char::is_control) {
        return None;
    }
    Some(text)
}

fn leading_word(s: &str) -> Option<(&str, &str)> {
    let end = s
        .char_indices()
        .take_while(|(_, c)| c.is_ascii_alphabetic() || *c == '_')
        .map(|(i, c)| i + c.len_utf8())
        .last()?;
    let rest = &s[end..];
    if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((&s[..end], rest))
}

fn in_bounds(x: i64, y: i64, width: Option<i64>, height: Option<i64>) -> bool {
    match (width, height) {
        (Some(w), Some(h)) => x >= 0 && x < w && y >= 0 && y < h,
        _ => x >= 0 && y >= 0,
    }
}

/// Lenient parser mirroring `CommandParser.parse` in Swift.
/// Returns `None` for blank lines, comments, and prose; `Some(Ok(line))` for valid commands;
/// `Some(Err(reason))` for rejected command lines.
pub fn parse_lenient(
    line: &str,
    width: Option<i64>,
    height: Option<i64>,
) -> Option<Result<Line, String>> {
    let s = clean(line);
    if s.is_empty() || s.starts_with('#') || s.starts_with("//") {
        return None;
    }
    let (verb_word, rest_raw) = leading_word(&s)?;
    let mut rest = rest_raw.trim();
    let verb_raw = verb_word.to_ascii_lowercase();
    let mut verb = verb_alias(&verb_raw).to_string();
    if !VERBS.contains(&verb.as_str()) {
        return None;
    }
    let starts_upper = verb_word.chars().next().is_some_and(char::is_uppercase);

    if verb == "ink" {
        if let Some((sub_word, sub_rest)) = leading_word(rest) {
            let sub = sub_word.to_ascii_lowercase();
            if INK_VERBS.contains(&sub.as_str())
                && sub_rest
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric())
            {
                verb = sub;
                rest = sub_rest.trim();
            } else {
                return if starts_upper {
                    None
                } else {
                    Some(Err("ink needs circle, arrow, highlight or clear".into()))
                };
            }
        } else {
            return if starts_upper {
                None
            } else {
                Some(Err("ink needs circle, arrow, highlight or clear".into()))
            };
        }
    }

    if verb == "focus"
        || (matches!(verb.as_str(), "press" | "click" | "type" | "point") && rest.starts_with('#'))
    {
        return parse_element(&verb, &verb_raw, starts_upper, rest);
    }

    if verb == "point" {
        return parse_point(rest, starts_upper, width, height);
    }

    if INK_VERBS.contains(&verb.as_str()) {
        return parse_ink(&verb, rest, width, height);
    }

    if matches!(verb.as_str(), "type" | "say" | "done" | "note" | "open") {
        let mut r = rest;
        let quoted = is_quoted(r);
        if !quoted && starts_upper {
            return None;
        }
        if let Some(after_colon) = r.strip_prefix(':') {
            r = after_colon.trim();
        }
        let text = unquote_lenient(r);
        return Some(match verb.as_str() {
            "type" => {
                if text.is_empty() {
                    Err("type needs text".into())
                } else if text.chars().count() > MAX_TYPE_CHARS {
                    Err(format!("type text longer than {MAX_TYPE_CHARS} chars"))
                } else {
                    Ok(Line::Type { text })
                }
            }
            "open" => {
                let printable = !text.chars().any(char::is_control);
                if text.trim().is_empty() || text.chars().count() > MAX_OPEN_CHARS || !printable {
                    Err(format!(
                        "open needs an app or folder name (1-{MAX_OPEN_CHARS} printable chars)"
                    ))
                } else {
                    Ok(Line::Open { target: text })
                }
            }
            "say" => Ok(Line::Say { text }),
            "done" => Ok(Line::Done { text }),
            _ => Ok(Line::Note { text }),
        });
    }

    let tokens = split_tokens(rest);
    let first_is_num = tokens.first().is_some_and(|t| {
        let s = t.strip_prefix('-').unwrap_or(t);
        s.starts_with(|c: char| c.is_ascii_digit())
    });

    match verb.as_str() {
        "move" | "double" => {
            let Some(xy) = nums(&tokens, 2) else {
                return first_is_num.then(|| Err(format!("{verb} needs X Y")));
            };
            if tokens.len() > 2 {
                return Some(Err("too many arguments".into()));
            }
            if !in_bounds(xy[0], xy[1], width, height) {
                return Some(Err(format!("point {},{} outside screenshot", xy[0], xy[1])));
            }
            Some(Ok(if verb == "move" {
                Line::Move { x: xy[0], y: xy[1] }
            } else {
                Line::Double { x: xy[0], y: xy[1] }
            }))
        }
        "click" => {
            let Some(xy) = nums(&tokens, 2) else {
                return first_is_num.then(|| Err("click needs X Y".into()));
            };
            if !in_bounds(xy[0], xy[1], width, height) {
                return Some(Err(format!("point {},{} outside screenshot", xy[0], xy[1])));
            }
            let mut button = if matches!(verb_raw.as_str(), "rightclick" | "right_click") {
                Button::Right
            } else {
                Button::Left
            };
            let mut count = 1u32;
            for &t in &tokens[2..] {
                let tl = t.to_ascii_lowercase();
                if let Some(b) = Button::parse(&tl) {
                    button = b;
                } else if let Some(digits) = tl.strip_prefix('x')
                    && !digits.is_empty()
                    && digits.bytes().all(|b| b.is_ascii_digit())
                    && let Ok(n) = digits.parse::<u32>()
                {
                    count = n;
                } else {
                    return Some(Err(format!("unknown click option '{t}'")));
                }
            }
            if !(1..=3).contains(&count) {
                return Some(Err("click count must be 1-3".into()));
            }
            Some(Ok(Line::Click { x: xy[0], y: xy[1], button, count }))
        }
        "drag" => {
            let Some(v) = nums(&tokens, 4) else {
                return Some(Err("drag needs X1 Y1 X2 Y2".into()));
            };
            if tokens.len() > 4 {
                return Some(Err("too many arguments".into()));
            }
            if !(in_bounds(v[0], v[1], width, height) && in_bounds(v[2], v[3], width, height)) {
                return Some(Err("drag point outside screenshot".into()));
            }
            Some(Ok(Line::Drag { x1: v[0], y1: v[1], x2: v[2], y2: v[3] }))
        }
        "scroll" => {
            let Some(v) = nums(&tokens, 4) else {
                return Some(Err("scroll needs X Y DX DY".into()));
            };
            if tokens.len() > 4 {
                return Some(Err("too many arguments".into()));
            }
            if !in_bounds(v[0], v[1], width, height) {
                return Some(Err("scroll point outside screenshot".into()));
            }
            Some(Ok(Line::Scroll { x: v[0], y: v[1], dx: v[2], dy: v[3] }))
        }
        "inspect" => {
            let Some(v) = nums(&tokens, 4) else {
                return Some(Err("inspect needs X Y W H".into()));
            };
            if tokens.len() > 4 {
                return Some(Err("too many arguments".into()));
            }
            if v[2] <= 0 || v[3] <= 0 {
                return Some(Err("inspect needs positive W H".into()));
            }
            Some(Ok(Line::Inspect { x: v[0], y: v[1], w: v[2], h: v[3] }))
        }
        "press" => {
            let Some(&first) = tokens.first() else {
                return Some(Err("press needs KEY[+KEY]".into()));
            };
            let combo = if rest.contains('+') {
                keys::parse_combo(rest)
            } else {
                keys::parse_combo(first)
            };
            match combo {
                Some(keys) => Some(Ok(Line::Press { keys })),
                None => Some(Err(format!("unknown key in '{rest}'"))),
            }
        }
        "hold" | "release" => {
            let Some(&first) = tokens.first() else {
                return Some(Err(format!("{verb} needs KEY")));
            };
            let fl = first.to_ascii_lowercase();
            if fl == "mouse" {
                if verb == "release" {
                    return Some(Ok(Line::ReleaseMouse));
                }
                let b = tokens.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "left".into());
                return match Button::parse(&b) {
                    Some(button) => Some(Ok(Line::HoldMouse { button })),
                    None => Some(Err(format!("unknown mouse button '{}'", tokens[1]))),
                };
            }
            if verb == "release" && fl == "all" {
                return Some(Ok(Line::Release { key: "all".into() }));
            }
            match keys::normalize(first) {
                Some(key) => Some(Ok(if verb == "hold" {
                    Line::Hold { key }
                } else {
                    Line::Release { key }
                })),
                None => Some(Err(format!("unknown key '{first}'"))),
            }
        }
        "wait" => {
            let Some(v) = nums(&tokens, 1) else {
                return Some(Err("wait needs MS".into()));
            };
            if !(0..=MAX_WAIT_MS as i64).contains(&v[0]) {
                return Some(Err(format!("wait must be 0-{MAX_WAIT_MS} ms")));
            }
            Some(Ok(Line::Wait { ms: v[0] as u64 }))
        }
        "task" => {
            let mut parts = rest.splitn(2, char::is_whitespace);
            let sub = parts.next().unwrap_or("").to_ascii_lowercase();
            let tail = parts.next().unwrap_or("").trim();
            match sub.as_str() {
                "add" => {
                    let text = unquote_lenient(tail);
                    if text.is_empty() {
                        Some(Err("task add needs text".into()))
                    } else {
                        Some(Ok(Line::TaskAdd { text }))
                    }
                }
                "activate" | "done" => {
                    let tid = tail.trim().trim_matches('"');
                    match tid.parse::<i64>() {
                        Ok(id) if id >= 0 => Some(Ok(if sub == "activate" {
                            Line::TaskActivate { id }
                        } else {
                            Line::TaskDone { id }
                        })),
                        _ => Some(Err(format!("task {sub} needs a numeric ID"))),
                    }
                }
                _ => Some(Err("task needs add|activate|done".into())),
            }
        }
        _ => None,
    }
}

fn scan_number(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && bytes[i] == b'-' {
        i += 1;
    }
    let int_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == int_start {
        return None;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        let dot = i;
        i += 1;
        let frac_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == frac_start {
            i = dot;
        }
    }
    Some((&s[..i], &s[i..]))
}

fn parse_point(
    rest: &str,
    starts_upper: bool,
    width: Option<i64>,
    height: Option<i64>,
) -> Option<Result<Line, String>> {
    // Match leading `X` followed by spaces/commas/tabs followed by `Y`, mirroring Swift's regex.
    let Some((x_tok, after_x)) = scan_number(rest) else {
        return if starts_upper { None } else { Some(Err("point needs X Y or #N".into())) };
    };
    let sep_len = after_x
        .bytes()
        .take_while(|b| matches!(b, b' ' | b',' | b'\t'))
        .count();
    if sep_len == 0 {
        return if starts_upper { None } else { Some(Err("point needs X Y or #N".into())) };
    }
    let Some((y_tok, tail)) = scan_number(&after_x[sep_len..]) else {
        return if starts_upper { None } else { Some(Err("point needs X Y or #N".into())) };
    };
    let Some(xy) = nums(&[x_tok, y_tok], 2) else {
        return Some(Err("point needs X Y".into()));
    };
    if !in_bounds(xy[0], xy[1], width, height) {
        return Some(Err(format!("point {},{} outside screenshot", xy[0], xy[1])));
    }
    let Some(label) = parse_label(tail) else {
        return Some(Err(
            "point X Y takes an optional quoted label: point X Y \"label\"".into(),
        ));
    };
    Some(Ok(Line::PointAt { x: xy[0], y: xy[1], label }))
}

fn parse_ink(
    verb: &str,
    rest: &str,
    width: Option<i64>,
    height: Option<i64>,
) -> Option<Result<Line, String>> {
    if verb == "clear" {
        return if rest.is_empty() {
            Some(Ok(Line::ClearInk))
        } else {
            None
        };
    }
    let tokens = split_tokens(rest);
    let first = *tokens.first()?;
    let f = first.strip_prefix('-').unwrap_or(first);
    if !f.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let expected = if verb == "circle" { 3 } else { 4 };
    if tokens.len() != expected {
        return Some(Err(match verb {
            "circle" => "circle needs X Y R",
            "arrow" => "arrow needs X1 Y1 X2 Y2",
            _ => "highlight needs X Y W H",
        }
        .into()));
    }
    let Some(v) = nums(&tokens, expected) else {
        return Some(Err(match verb {
            "circle" => "circle needs X Y R",
            "arrow" => "arrow needs X1 Y1 X2 Y2",
            _ => "highlight needs X Y W H",
        }
        .into()));
    };
    Some(match verb {
        "circle" => {
            if !in_bounds(v[0], v[1], width, height) {
                Err(format!("circle centre {},{} outside screenshot", v[0], v[1]))
            } else if v[2] <= 0 {
                Err("circle needs a positive R".into())
            } else {
                Ok(Line::Circle { x: v[0], y: v[1], r: v[2] })
            }
        }
        "arrow" => {
            if !(in_bounds(v[0], v[1], width, height) && in_bounds(v[2], v[3], width, height)) {
                Err("arrow point outside screenshot".into())
            } else if v[0] == v[2] && v[1] == v[3] {
                Err("arrow needs two different points".into())
            } else {
                Ok(Line::Arrow { x1: v[0], y1: v[1], x2: v[2], y2: v[3] })
            }
        }
        _ => {
            if !in_bounds(v[0], v[1], width, height) {
                Err(format!("highlight corner {},{} outside screenshot", v[0], v[1]))
            } else if v[2] <= 0 || v[3] <= 0 {
                Err("highlight needs positive W H".into())
            } else {
                Ok(Line::Highlight { x: v[0], y: v[1], w: v[2], h: v[3] })
            }
        }
    })
}

fn parse_element(
    verb: &str,
    verb_raw: &str,
    starts_upper: bool,
    rest: &str,
) -> Option<Result<Line, String>> {
    let Some(after_hash) = rest.strip_prefix('#') else {
        return if starts_upper {
            None
        } else {
            Some(Err(format!("{verb} needs #N (an element id from the table)")))
        };
    };
    let digit_len = after_hash
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .count();
    if digit_len == 0 || digit_len > 6 {
        return if starts_upper {
            None
        } else {
            Some(Err(format!("{verb} needs #N (an element id from the table)")))
        };
    }
    let after_digits = &after_hash[digit_len..];
    if after_digits
        .chars()
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
    {
        return if starts_upper {
            None
        } else {
            Some(Err(format!("{verb} needs #N (an element id from the table)")))
        };
    }
    let n: u32 = match after_hash[..digit_len].parse() {
        Ok(n) if (1..=MAX_ELEMENT_ID).contains(&n) => n,
        Ok(n) => return Some(Err(format!("no element #{n} in the table"))),
        Err(_) => return Some(Err(format!("{verb} needs #N (an element id from the table)"))),
    };
    let mut tail = after_digits.trim();
    Some(match verb {
        "point" => match parse_label(tail) {
            Some(label) => Ok(Line::PointElement { n, label }),
            None => Err("point #N takes an optional quoted label: point #N \"label\"".into()),
        },
        "press" | "click" => {
            if matches!(verb_raw, "rightclick" | "right_click") || !tail.is_empty() {
                Err("press #N takes no options; use coordinates for right or multiple clicks".into())
            } else {
                Ok(Line::PressElement { n })
            }
        }
        "focus" => {
            if tail.is_empty() {
                Ok(Line::FocusElement { n })
            } else {
                Err("focus #N takes no options".into())
            }
        }
        _ => {
            if let Some(after) = tail.strip_prefix(':') {
                tail = after.trim();
            }
            if !is_quoted(tail) {
                return Some(Err("type #N needs quoted text: type #N \"text\"".into()));
            }
            let text = unquote_lenient(tail);
            if text.is_empty() {
                Err("type needs text".into())
            } else if text.chars().count() > MAX_TYPE_CHARS {
                Err(format!("type text longer than {MAX_TYPE_CHARS} chars"))
            } else {
                Ok(Line::TypeElement { n, text })
            }
        }
    })
}

/// Parse one command line with optional frame bounds (`width`, `height`).
pub fn parse_with_bounds(
    line: &str,
    width: Option<i64>,
    height: Option<i64>,
) -> Result<Line, String> {
    match parse_lenient(line, width, height) {
        Some(res) => res,
        None => {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                Err("empty line".into())
            } else {
                Err("unparsed".into())
            }
        }
    }
}

/// Parse one command line without frame bounds.
pub fn parse(line: &str) -> Result<Line, String> {
    parse_with_bounds(line, None, None)
}

/// Human-readable description of a command line for History and Popover
/// (mirrors Swift `Step.words`, spec §3.3).
pub fn words(line: &str) -> String {
    let Ok(cmd) = parse(line) else {
        return line.to_string();
    };
    match cmd {
        Line::Type { text } | Line::TypeElement { text, .. } => format!("Typed \"{text}\""),
        Line::Click { .. } => "Clicked".into(),
        Line::Double { .. } => "Double-clicked".into(),
        Line::Press { keys } => format!("Pressed {}", keys.join("+")),
        Line::Scroll { .. } => "Scrolled".into(),
        Line::Drag { .. } => "Dragged".into(),
        Line::Move { .. } => "Moved".into(),
        Line::Wait { ms } => format!("Waited {ms} ms"),
        Line::Say { text } => format!("Said \"{text}\""),
        Line::Done { text } => {
            if text.is_empty() {
                "Done".into()
            } else {
                text
            }
        }
        Line::Inspect { .. } => "Looked closer".into(),
        Line::PressElement { .. } => "Pressed".into(),
        Line::FocusElement { .. } => "Focused".into(),
        Line::Open { target } => format!("Opened {target}"),
        Line::PointAt { label, .. } | Line::PointElement { label, .. } => {
            if label.is_empty() {
                "Pointed".into()
            } else {
                format!("Pointed at \"{label}\"")
            }
        }
        Line::Circle { .. } => "Circled".into(),
        Line::Arrow { .. } => "Drew an arrow".into(),
        Line::Highlight { .. } => "Highlighted".into(),
        Line::ClearInk => "Cleared the drawings".into(),
        _ => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_demo_script_and_elements() {
        assert_eq!(parse("move 640 360").unwrap(), Line::Move { x: 640, y: 360 });
        assert_eq!(
            parse("click 640 360 right x2").unwrap(),
            Line::Click { x: 640, y: 360, button: Button::Right, count: 2 }
        );
        assert_eq!(
            parse(r#"type "hello \"you\"\n""#).unwrap(),
            Line::Type { text: "hello \"you\"\n".into() }
        );
        assert_eq!(
            parse("press cmd+Space").unwrap(),
            Line::Press { keys: vec!["cmd".into(), "space".into()] }
        );
        assert_eq!(parse("press #3").unwrap(), Line::PressElement { n: 3 });
        assert_eq!(parse("click #3").unwrap(), Line::PressElement { n: 3 });
        assert_eq!(
            parse(r#"type #2 "Jev""#).unwrap(),
            Line::TypeElement { n: 2, text: "Jev".into() }
        );
        assert_eq!(parse("focus #9").unwrap(), Line::FocusElement { n: 9 });
        assert_eq!(
            parse(r#"say "This is a dry run.""#).unwrap(),
            Line::Say { text: "This is a dry run.".into() }
        );
        assert_eq!(parse("drag 1 2 3 4").unwrap().point(), Some((1, 2)));
    }

    #[test]
    fn lenient_forms_and_aliases() {
        assert_eq!(
            parse("- click 10, 20").unwrap(),
            Line::Click { x: 10, y: 20, button: Button::Left, count: 1 }
        );
        assert_eq!(
            parse("1. click 10 20").unwrap(),
            Line::Click { x: 10, y: 20, button: Button::Left, count: 1 }
        );
        assert_eq!(
            parse("`click 10 20`").unwrap(),
            Line::Click { x: 10, y: 20, button: Button::Left, count: 1 }
        );
        assert_eq!(
            parse("click(10, 20)").unwrap(),
            Line::Click { x: 10, y: 20, button: Button::Left, count: 1 }
        );
        assert_eq!(
            parse("type \u{201C}smart quotes\u{201D}").unwrap(),
            Line::Type { text: "smart quotes".into() }
        );
        assert_eq!(parse("doubleclick 3 4").unwrap(), Line::Double { x: 3, y: 4 });
        assert_eq!(
            parse("rightclick 3 4").unwrap(),
            Line::Click { x: 3, y: 4, button: Button::Right, count: 1 }
        );
        assert_eq!(
            parse("hotkey cmd+c").unwrap(),
            Line::Press { keys: vec!["cmd".into(), "c".into()] }
        );
        assert_eq!(
            parse("click 10.6 20.4").unwrap(),
            Line::Click { x: 11, y: 20, button: Button::Left, count: 1 }
        );
        assert_eq!(parse("move 2.5 3.5").unwrap(), Line::Move { x: 2, y: 4 });
        assert_eq!(
            parse("press cmd++").unwrap(),
            Line::Press { keys: vec!["cmd".into(), "+".into()] }
        );
        assert_eq!(parse("hold mouse right").unwrap(), Line::HoldMouse { button: Button::Right });
        assert_eq!(parse("release mouse").unwrap(), Line::ReleaseMouse);
        assert_eq!(parse("release all").unwrap(), Line::Release { key: "all".into() });
        assert_eq!(parse(r#"open "Safari""#).unwrap(), Line::Open { target: "Safari".into() });
        assert_eq!(parse("inspect 1 2 30 40").unwrap(), Line::Inspect { x: 1, y: 2, w: 30, h: 40 });
        assert_eq!(parse(r#"task add "buy milk""#).unwrap(), Line::TaskAdd { text: "buy milk".into() });
        assert_eq!(parse("task activate 3").unwrap(), Line::TaskActivate { id: 3 });
        assert_eq!(parse("task done 2").unwrap(), Line::TaskDone { id: 2 });
    }

    #[test]
    fn guide_point_and_ink_lines() {
        assert_eq!(
            parse_with_bounds(r#"point 40 18 "Search box""#, Some(128), Some(96)).unwrap(),
            Line::PointAt { x: 40, y: 18, label: "Search box".into() }
        );
        assert_eq!(
            parse_with_bounds("- point 40, 18: 'Here'", Some(128), Some(96)).unwrap(),
            Line::PointAt { x: 40, y: 18, label: "Here".into() }
        );
        assert_eq!(
            parse(r#"point #3 "Type here""#).unwrap(),
            Line::PointElement { n: 3, label: "Type here".into() }
        );
        assert_eq!(parse("point #3").unwrap().element(), Some(3));
        assert_eq!(
            parse_with_bounds("circle 40 18 12", Some(128), Some(96)).unwrap(),
            Line::Circle { x: 40, y: 18, r: 12 }
        );
        assert_eq!(
            parse_with_bounds("ink circle 40 18 12", Some(128), Some(96)).unwrap(),
            Line::Circle { x: 40, y: 18, r: 12 }
        );
        assert_eq!(
            parse_with_bounds("ink arrow 10 80 40 18", Some(128), Some(96)).unwrap(),
            Line::Arrow { x1: 10, y1: 80, x2: 40, y2: 18 }
        );
        assert_eq!(
            parse_with_bounds("highlight 4 10 80 16", Some(128), Some(96)).unwrap(),
            Line::Highlight { x: 4, y: 10, w: 80, h: 16 }
        );
        assert_eq!(parse("clear").unwrap(), Line::ClearInk);
        assert_eq!(parse("ink clear").unwrap(), Line::ClearInk);
        assert!(parse_lenient("Circle the total in red", Some(128), Some(96)).is_none());
        assert!(parse_lenient("Point at the box on the left", Some(128), Some(96)).is_none());
    }

    #[test]
    fn only_showing_lines_are_guide_safe() {
        let acting = [
            r#"open "Safari""#, "move 5 5", "click 5 5", "double 5 5", "drag 1 1 9 9",
            "scroll 5 5 0 40", r#"type "hi""#, "press return", "hold shift", "release shift",
            "release all", "hold mouse", "release mouse", "press #1", r#"type #1 "Jev""#, "focus #1",
        ];
        let showing = [
            r#"say "hi""#, r#"point 40 18 "Search""#, "point #2", "circle 40 18 10",
            "arrow 10 80 40 18", "highlight 4 10 80 16", "clear", "wait 10", r#"note "x""#,
            "inspect 0 0 10 10", r#"done "ok""#, r#"task add "x""#,
        ];
        for l in acting {
            assert!(!parse(l).unwrap().is_guide_safe(), "{l}");
        }
        for l in showing {
            let c = parse(l).unwrap();
            assert!(c.is_guide_safe(), "{l}");
            assert!(!c.is_mutating(), "{l}");
        }
        assert!(parse("point 1 1").unwrap().is_show());
        assert!(!parse(r#"say "x""#).unwrap().is_show());
    }

    #[test]
    fn words_matches_swift_step_words() {
        assert_eq!(words(r#"type "Jev""#), "Typed \"Jev\"");
        assert_eq!(words("click 10 20"), "Clicked");
        assert_eq!(words("double 10 20"), "Double-clicked");
        assert_eq!(words("press cmd+c"), "Pressed cmd+c");
        assert_eq!(words("scroll 10 20 0 -10"), "Scrolled");
        assert_eq!(words("drag 1 2 3 4"), "Dragged");
        assert_eq!(words("move 1 2"), "Moved");
        assert_eq!(words("wait 250"), "Waited 250 ms");
        assert_eq!(words(r#"say "hi""#), "Said \"hi\"");
        assert_eq!(words(r#"done "Check the results""#), "Check the results");
        assert_eq!(words(r#"done """#), "Done");
        assert_eq!(words("inspect 1 2 3 4"), "Looked closer");
        assert_eq!(words("press #1"), "Pressed");
        assert_eq!(words(r#"type #2 "abc""#), "Typed \"abc\"");
        assert_eq!(words("focus #3"), "Focused");
        assert_eq!(words(r#"open "Safari""#), "Opened Safari");
        assert_eq!(words("point 10 20"), "Pointed");
        assert_eq!(words(r#"point 10 20 "Search""#), "Pointed at \"Search\"");
        assert_eq!(words(r#"point #1 "Here""#), "Pointed at \"Here\"");
        assert_eq!(words("circle 10 20 5"), "Circled");
        assert_eq!(words("arrow 1 2 3 4"), "Drew an arrow");
        assert_eq!(words("highlight 1 2 3 4"), "Highlighted");
        assert_eq!(words("clear"), "Cleared the drawings");
        assert_eq!(words("nonsense line"), "nonsense line");
    }

    #[test]
    fn rejects_malformed_lines() {
        for bad in [
            "", "click", "click 1", "click 1 2 sideways", "click 1 2 x9",
            "press", "press a++b", "focus 3", "press #0", "wait 99999",
            "rm -rf /", "move 1 2 3", r#"type """#, r#"open """#,
            "inspect 1 2 0 5", "task activate x", "arrow 10 10 10 10",
            "circle 40 18 0", "highlight 4 10 0 16",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let long = format!("type \"{}\"", "a".repeat(MAX_TYPE_CHARS + 1));
        assert!(parse(&long).is_err());
        assert!(parse_with_bounds("click 2000 10", Some(1280), Some(800)).is_err());
    }
}
