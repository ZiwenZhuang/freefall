//! System tray (SNI via `ksni` on Linux) and pure ARGB32 tray icon renderer
//! (port of `StatusIcon` in `main.swift:177-201`).

use crate::shapes::drop_unit_points;
use std::sync::mpsc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    TogglePopover,
    OpenSettings,
    OpenHistory,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayViewModel {
    pub running: bool,
    pub title: String,
    pub tooltip: String,
    pub dark_outline: bool,
}

impl Default for TrayViewModel {
    fn default() -> Self {
        Self {
            running: false,
            title: String::new(),
            tooltip: "Freefall: hold ⌃Space to talk. Not sending anything.".to_string(),
            dark_outline: false,
        }
    }
}

/// Render an ARGB32 (network byte order: A, R, G, B) tray icon pixmap of `size × size`.
/// Draws the Drop outline (`k = 14/28`, offset `+2,+2` in an 18×18 box, stroke 1.4 pt)
/// plus the `#FF6233` running dot at `(13, 13, 4, 4)` when `running` is true.
pub fn render_tray_argb(size: u32, dark_outline: bool, running: bool) -> Vec<u8> {
    let size = size.max(16);
    let mut argb = vec![0u8; (size * size * 4) as usize];
    let scale = size as f32 / 18.0;
    let stroke_half = 0.7 * scale;

    // Transform 28x28 Drop points into `size x size` pixel space.
    let pts: Vec<(f32, f32)> = drop_unit_points()
        .into_iter()
        .map(|p| ((2.0 + p.x * 0.5) * scale, (2.0 + p.y * 0.5) * scale))
        .collect();

    let (or, og, ob) = if dark_outline {
        (0x15u8, 0x17u8, 0x1Cu8)
    } else {
        (0xF3u8, 0xF4u8, 0xF7u8)
    };

    // Running dot centre and radius in pixel space: rect (13, 13, 4, 4) -> centre (15, 15), r 2.
    let dot_cx = 15.0 * scale;
    let dot_cy = 15.0 * scale;
    let dot_r = 2.0 * scale;

    for py in 0..size {
        for px in 0..size {
            let x = px as f32 + 0.5;
            let y = py as f32 + 0.5;
            let idx = ((py * size + px) * 4) as usize;

            // 1. Running dot takes priority on top.
            if running {
                let d_dot = (x - dot_cx).hypot(y - dot_cy) - dot_r;
                if d_dot < 0.75 {
                    let a = ((0.75 - d_dot) / 1.5).clamp(0.0, 1.0);
                    argb[idx] = (a * 255.0).round() as u8;
                    argb[idx + 1] = 0xFF;
                    argb[idx + 2] = 0x62;
                    argb[idx + 3] = 0x33;
                    continue;
                }
            }

            // 2. Distance to closed Drop outline polyline.
            let mut min_d = f32::MAX;
            for i in 0..pts.len() {
                let a = pts[i];
                let b = pts[(i + 1) % pts.len()];
                let d = dist_to_segment((x, y), a, b);
                if d < min_d {
                    min_d = d;
                }
            }
            let edge = min_d - stroke_half;
            if edge < 0.75 {
                let a = ((0.75 - edge) / 1.5).clamp(0.0, 1.0);
                argb[idx] = (a * 255.0).round() as u8;
                argb[idx + 1] = or;
                argb[idx + 2] = og;
                argb[idx + 3] = ob;
            }
        }
    }
    argb
}

fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-6 {
        return (p.0 - a.0).hypot(p.1 - a.1);
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
    let proj_x = a.0 + t * dx;
    let proj_y = a.1 + t * dy;
    (p.0 - proj_x).hypot(p.1 - proj_y)
}

#[cfg(target_os = "linux")]
pub struct TrayController {
    handle: ksni::blocking::Handle<FreefallTray>,
    pub rx: mpsc::Receiver<TrayEvent>,
}

#[cfg(target_os = "linux")]
impl TrayController {
    pub fn spawn(initial: TrayViewModel) -> Result<Self, String> {
        use ksni::blocking::TrayMethods;
        let (tx, rx) = mpsc::channel();
        let tray = FreefallTray {
            vm: initial,
            tx,
        };
        let handle = tray.spawn().map_err(|e| format!("SNI tray failed: {e}"))?;
        Ok(Self { handle, rx })
    }

    pub fn update(&self, vm: TrayViewModel) {
        let _ = self.handle.update(move |t| {
            t.vm = vm;
        });
    }
}

#[cfg(target_os = "linux")]
struct FreefallTray {
    vm: TrayViewModel,
    tx: mpsc::Sender<TrayEvent>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for FreefallTray {
    fn id(&self) -> String {
        "ai.freefall.app".to_string()
    }

    fn title(&self) -> String {
        if self.vm.title.is_empty() {
            "Freefall".to_string()
        } else {
            format!("Freefall — {}", self.vm.title)
        }
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            icon_name: String::new(),
            icon_pixmap: Vec::new(),
            title: if self.vm.title.is_empty() {
                "Freefall".to_string()
            } else {
                self.vm.title.clone()
            },
            description: self.vm.tooltip.clone(),
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [22u32, 24, 32]
            .into_iter()
            .map(|sz| ksni::Icon {
                width: sz as i32,
                height: sz as i32,
                data: render_tray_argb(sz, self.vm.dark_outline, self.vm.running),
            })
            .collect()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayEvent::TogglePopover);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let mut items: Vec<ksni::MenuItem<Self>> = Vec::new();
        if !self.vm.title.is_empty() {
            items.push(
                StandardItem {
                    label: self.vm.title.clone(),
                    enabled: false,
                    ..Default::default()
                }
                .into(),
            );
            items.push(ksni::MenuItem::Separator);
        }
        items.push(
            StandardItem {
                label: "Open".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayEvent::TogglePopover);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "Settings".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayEvent::OpenSettings);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: "History".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayEvent::OpenHistory);
                }),
                ..Default::default()
            }
            .into(),
        );
        items.push(ksni::MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayEvent::Quit);
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_draws_outline_and_running_dot() {
        let idle = render_tray_argb(24, true, false);
        assert_eq!(idle.len(), 24 * 24 * 4);
        // Must have non-transparent outline pixels.
        let opaque_idle = idle.chunks_exact(4).filter(|p| p[0] > 128).count();
        assert!(opaque_idle > 20, "opaque_idle={opaque_idle}");
        // Idle has no orange dot pixels.
        let orange_idle = idle
            .chunks_exact(4)
            .filter(|p| p[0] > 128 && p[1] == 0xFF && p[2] == 0x62 && p[3] == 0x33)
            .count();
        assert_eq!(orange_idle, 0);

        let running = render_tray_argb(24, true, true);
        let orange_running = running
            .chunks_exact(4)
            .filter(|p| p[0] > 128 && p[1] == 0xFF && p[2] == 0x62 && p[3] == 0x33)
            .count();
        assert!(orange_running > 10, "orange_running={orange_running}");
    }
}
