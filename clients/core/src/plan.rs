//! Frame pixels to global points, and a parsed line to the OS-neutral events
//! an input backend posts. Dry-run reports these as `observed.planned`.

use std::fmt;

use crate::lines::{Button, Line};

/// How the pixels of one frame map to global points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mapping {
    /// Area the frame shows, `[x, y, w, h]` in global points.
    pub region: [f64; 4],
    /// `[width, height]` of the frame in pixels.
    pub frame: [u32; 2],
}

impl Mapping {
    pub fn to_global(&self, px: i64, py: i64) -> Result<(f64, f64), String> {
        let [w, h] = self.frame;
        if px < 0 || py < 0 || px >= w as i64 || py >= h as i64 {
            return Err("bad_command: point outside the frame".into());
        }
        let sx = self.region[2] / w as f64;
        let sy = self.region[3] / h as f64;
        Ok((self.region[0] + (px as f64 + 0.5) * sx, self.region[1] + (py as f64 + 0.5) * sy))
    }

    /// Map a floating-point frame coordinate to global points without bounds error
    /// (used for `ink.draw` and guide marks).
    pub fn to_global_f64(&self, px: f64, py: f64) -> (f64, f64) {
        let [w, h] = self.frame;
        if w == 0 || h == 0 {
            return (self.region[0], self.region[1]);
        }
        let sx = self.region[2] / w as f64;
        let sy = self.region[3] / h as f64;
        (self.region[0] + (px + 0.5) * sx, self.region[1] + (py + 0.5) * sy)
    }
}

/// Keys and mouse button currently held down by the agent, for `client.state.held`
/// and `computer.input.nack.released`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeldState {
    pub keys: Vec<String>,
    pub button: Option<Button>,
}

impl HeldState {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.button.is_none()
    }

    pub fn names(&self) -> Vec<String> {
        let mut out = self.keys.clone();
        if let Some(b) = self.button {
            out.push(format!("mouse:{}", b.as_str()));
        }
        out
    }

    pub fn track_events(&mut self, events: &[PlannedEvent]) {
        for e in events {
            match e {
                PlannedEvent::KeyDown { key } => {
                    if !self.keys.contains(key) {
                        self.keys.push(key.clone());
                    }
                }
                PlannedEvent::KeyUp { key } => {
                    self.keys.retain(|k| k != key);
                }
                PlannedEvent::MouseDown { button } => {
                    self.button = Some(*button);
                }
                PlannedEvent::MouseUp { .. } => {
                    self.button = None;
                }
                _ => {}
            }
        }
    }

    /// Clear all held state and return `(released_names, release_events)`.
    pub fn release_all(&mut self) -> (Vec<String>, Vec<PlannedEvent>) {
        let names = self.names();
        let mut events = Vec::new();
        if let Some(button) = self.button.take() {
            events.push(PlannedEvent::MouseUp { button });
        }
        for key in self.keys.drain(..).rev() {
            events.push(PlannedEvent::KeyUp { key });
        }
        (names, events)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PlannedEvent {
    MouseMove { x: f64, y: f64 },
    MouseDown { button: Button },
    MouseUp { button: Button },
    Scroll { dx: i64, dy: i64 },
    KeyDown { key: String },
    KeyUp { key: String },
    /// Text typed as Unicode (no clipboard, no layout dependence).
    Unicode { text: String },
    Sleep { ms: u64 },
}

impl fmt::Display for PlannedEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlannedEvent::MouseMove { x, y } => write!(f, "mouse_move {x:.1} {y:.1}"),
            PlannedEvent::MouseDown { button } => write!(f, "mouse_down {}", button.as_str()),
            PlannedEvent::MouseUp { button } => write!(f, "mouse_up {}", button.as_str()),
            PlannedEvent::Scroll { dx, dy } => write!(f, "scroll {dx} {dy}"),
            PlannedEvent::KeyDown { key } => write!(f, "key_down {key}"),
            PlannedEvent::KeyUp { key } => write!(f, "key_up {key}"),
            PlannedEvent::Unicode { text } => write!(f, "unicode {} chars", text.chars().count()),
            PlannedEvent::Sleep { ms } => write!(f, "sleep {ms}"),
        }
    }
}

/// Events for a pixel line. Element lines go through accessibility instead.
pub fn plan(line: &Line, map: &Mapping) -> Result<Vec<PlannedEvent>, String> {
    plan_with_held(line, Some(map), &mut HeldState::default())
}

/// Plan events with optional mapping (non-coordinate lines like `type`, `press`, `hold`,
/// `release`, `wait` do not require a frame mapping) and update `held`.
pub fn plan_with_held(
    line: &Line,
    map: Option<&Mapping>,
    held: &mut HeldState,
) -> Result<Vec<PlannedEvent>, String> {
    use PlannedEvent::*;
    let at = |x, y| -> Result<PlannedEvent, String> {
        let m = map.ok_or("no_frame_mapping")?;
        m.to_global(x, y).map(|(x, y)| MouseMove { x, y })
    };
    let click = |button: Button, n: u32| (0..n).flat_map(move |_| [MouseDown { button }, MouseUp { button }]);
    let evs = match line {
        Line::Move { x, y } => vec![at(*x, *y)?],
        Line::Click { x, y, button, count } => std::iter::once(at(*x, *y)?).chain(click(*button, *count)).collect(),
        Line::Double { x, y } => std::iter::once(at(*x, *y)?).chain(click(Button::Left, 2)).collect(),
        Line::Drag { x1, y1, x2, y2 } => vec![
            at(*x1, *y1)?,
            MouseDown { button: Button::Left },
            at(*x2, *y2)?,
            MouseUp { button: Button::Left },
        ],
        Line::Scroll { x, y, dx, dy } => vec![at(*x, *y)?, Scroll { dx: *dx, dy: *dy }],
        Line::Type { text } => vec![Unicode { text: text.clone() }],
        Line::Press { keys } => keys
            .iter()
            .map(|k| KeyDown { key: k.clone() })
            .chain(keys.iter().rev().map(|k| KeyUp { key: k.clone() }))
            .collect(),
        Line::Hold { key } => vec![KeyDown { key: key.clone() }],
        Line::Release { key } if key == "all" => {
            let (_, evs) = held.release_all();
            return Ok(evs);
        }
        Line::Release { key } => vec![KeyUp { key: key.clone() }],
        Line::HoldMouse { button } => vec![MouseDown { button: *button }],
        Line::ReleaseMouse => {
            let button = held.button.unwrap_or(Button::Left);
            vec![MouseUp { button }]
        }
        Line::Wait { ms } => vec![Sleep { ms: *ms }],
        Line::PressElement { .. }
        | Line::TypeElement { .. }
        | Line::FocusElement { .. }
        | Line::Open { .. }
        | Line::Inspect { .. }
        | Line::Say { .. }
        | Line::Done { .. }
        | Line::Note { .. }
        | Line::TaskAdd { .. }
        | Line::TaskActivate { .. }
        | Line::TaskDone { .. }
        | Line::PointAt { .. }
        | Line::PointElement { .. }
        | Line::Circle { .. }
        | Line::Arrow { .. }
        | Line::Highlight { .. }
        | Line::ClearInk => vec![],
    };
    held.track_events(&evs);
    Ok(evs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lines::parse;

    const MAP: Mapping = Mapping { region: [100.0, 50.0, 640.0, 400.0], frame: [1280, 800] };

    #[test]
    fn maps_frame_pixels_into_the_region() {
        assert_eq!(MAP.to_global(0, 0).unwrap(), (100.25, 50.25));
        assert_eq!(MAP.to_global(1279, 799).unwrap(), (739.75, 449.75));
        assert!(MAP.to_global(1280, 0).is_err());
        assert!(MAP.to_global(-1, 0).is_err());
    }

    #[test]
    fn plans_clicks_combos_text_and_held_release() {
        let click = plan(&parse("click 640 360").unwrap(), &MAP).unwrap();
        assert_eq!(
            click.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["mouse_move 420.2 230.2", "mouse_down left", "mouse_up left"]
        );
        let combo = plan(&parse("press cmd+shift+t").unwrap(), &MAP).unwrap();
        assert_eq!(
            combo.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["key_down cmd", "key_down shift", "key_down t", "key_up t", "key_up shift", "key_up cmd"]
        );
        // The plan never carries typed text into logs, only its length.
        let typed = plan(&parse(r#"type "secret words""#).unwrap(), &MAP).unwrap();
        assert_eq!(typed[0].to_string(), "unicode 12 chars");
        assert!(plan(&parse("click 5000 5").unwrap(), &MAP).is_err());

        // Held key + mouse tracking and release_all
        let mut held = HeldState::default();
        plan_with_held(&parse("hold shift").unwrap(), None, &mut held).unwrap();
        plan_with_held(&parse("hold mouse right").unwrap(), None, &mut held).unwrap();
        assert_eq!(held.names(), vec!["shift", "mouse:right"]);
        let (names, evs) = held.release_all();
        assert_eq!(names, vec!["shift", "mouse:right"]);
        assert_eq!(
            evs,
            vec![
                PlannedEvent::MouseUp { button: Button::Right },
                PlannedEvent::KeyUp { key: "shift".into() },
            ]
        );
        assert!(held.is_empty());
    }
}
