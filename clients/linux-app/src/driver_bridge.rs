//! Bridge between `AppState` and `freefall-client-core::driver` + `freefall-linux`
//! (plus X11 Ctrl+Space push-to-talk hotkey grab and pointer/screen queries).

use crate::model::buddy_model::InkKind;
use crate::model::settings::{CaptureMode, InputMode, PointerTolerance};
use crate::state::{AppSessionEvent, SessionClient, SessionFactory, SessionLaunchConfig};
use eframe::egui::{Pos2, Rect, pos2, vec2};
use freefall_client_core::driver::{Driver, DriverConfig, DriverEvent, DriverHandle};
use freefall_client_core::privacy::CaptureScope;
use freefall_client_core::protocol::{Mode as CoreMode, Point as CorePoint};
use freefall_client_core::safety::PointerTolerance as CoreTolerance;
use std::sync::{Mutex, mpsc};

fn to_core_mode(m: InputMode) -> CoreMode {
    match m {
        InputMode::DryRun => CoreMode::DryRun,
        InputMode::Background => CoreMode::Background,
        InputMode::Drive => CoreMode::Drive,
        InputMode::Guide => CoreMode::Guide,
    }
}

fn to_core_tolerance(t: PointerTolerance) -> CoreTolerance {
    match t {
        PointerTolerance::Sensitive => CoreTolerance::Sensitive,
        PointerTolerance::Standard => CoreTolerance::Standard,
        PointerTolerance::Assistive => CoreTolerance::Assistive,
    }
}

struct DriverSessionClient {
    handle: DriverHandle,
    rx: Mutex<mpsc::Receiver<DriverEvent>>,
}

impl SessionClient for DriverSessionClient {
    fn send_text(&self, text: String) {
        let _ = self.handle.send_text(text);
    }

    fn stop(&self) {
        let _ = self.handle.stop();
    }

    fn resume_input(&self) {
        let _ = self.handle.resume_input();
    }

    fn audio_chunk(&self, pcm16_le: Vec<u8>, seq: u32) {
        let _ = self.handle.audio_chunk(pcm16_le, seq);
    }

    fn audio_end(&self, pointer: Option<(f64, f64)>) {
        let p = pointer.map(|(x, y)| CorePoint { x, y });
        let _ = self.handle.audio_end(p);
    }

    fn live_start(&self, provider: Option<String>) {
        let _ = self.handle.live_start(provider);
    }

    fn live_stop(&self) {
        let _ = self.handle.live_stop();
    }

    fn confirm(&self, confirm_id: String, approved: bool) {
        let _ = self.handle.confirm(confirm_id, approved);
    }

    fn set_speak_live(&self, speak_live: bool) {
        let _ = self.handle.set_speech(speak_live);
    }

    fn user_input(&self, event: freefall_client_core::safety::UserEvent) {
        let _ = self.handle.user_input(event);
    }

    fn set_frontmost(
        &self,
        binding: Option<freefall_client_core::privacy::TargetBinding>,
        name: Option<String>,
    ) {
        let _ = self.handle.set_frontmost(binding, name);
    }

    fn set_pointer(&self, x: f64, y: f64) {
        let _ = self.handle.set_pointer(CorePoint { x, y });
    }

    fn close(&self) {
        self.handle.close();
    }

    fn poll_events(&self) -> Vec<AppSessionEvent> {
        let mut out = Vec::new();
        let Ok(rx) = self.rx.lock() else {
            return out;
        };
        while let Ok(ev) = rx.try_recv() {
            if let Some(mapped) = map_driver_event(ev) {
                out.push(mapped);
            }
        }
        out
    }
}

fn map_driver_event(ev: DriverEvent) -> Option<AppSessionEvent> {
    match ev {
        DriverEvent::Connected(_) => Some(AppSessionEvent::Connected),
        DriverEvent::Disconnected(why) => Some(AppSessionEvent::Disconnected(why)),
        DriverEvent::Label(l) => Some(AppSessionEvent::Label {
            label: l.label,
            detail: l.detail,
        }),
        DriverEvent::TaskUpdated(t) => Some(AppSessionEvent::TaskUpdated {
            id: t.task_id_string(),
            title: t.title,
            state: t.state,
            notes: t.notes,
        }),
        DriverEvent::CommandDone {
            cmd,
            result,
            via,
            target,
            local_note,
        } => Some(AppSessionEvent::CommandDone {
            cmd_id: cmd.cmd_id,
            line: cmd.line,
            ok: result.ok,
            via,
            target: target.map(|p| pos2(p.x as f32, p.y as f32)),
            error: result.error,
            local_note,
        }),
        DriverEvent::Clock(c) => Some(AppSessionEvent::Clock {
            cmd_id: c.cmd_id,
            see: c.obs.unwrap_or(0.0).max(0.0).round() as u64,
            send: c.net.unwrap_or(0.0).max(0.0).round() as u64,
            think: c.inf.unwrap_or(0.0).max(0.0).round() as u64,
            act: c.disp.unwrap_or(0.0).max(0.0).round() as u64,
            app: c.app.unwrap_or(0.0).max(0.0).round() as u64,
            check: c.fb.unwrap_or(0.0).max(0.0).round() as u64,
        }),
        DriverEvent::Say(text) => Some(AppSessionEvent::Say(text)),
        DriverEvent::Ink(ink) => {
            let [x, y, w, h] = ink.rect.unwrap_or([0.0, 0.0, 40.0, 40.0]);
            let rect = Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32));
            let kind = match ink.raw.shape.as_str() {
                "circle" => InkKind::Circle,
                "highlight" => InkKind::Highlight,
                "arrow" => InkKind::Arrow,
                "label" => InkKind::Label,
                "text" => InkKind::Text,
                _ => InkKind::Rect,
            };
            let from = pos2(x as f32, y as f32);
            let to = pos2((x + w) as f32, (y + h) as f32);
            Some(AppSessionEvent::Ink {
                kind,
                rect,
                from,
                to,
                text: ink.text.unwrap_or_default(),
                ttl_ms: ink.ttl_ms,
            })
        }
        DriverEvent::Guide(g) => {
            if g.kind == "clear" {
                return Some(AppSessionEvent::GuideClear);
            }
            if g.kind == "point"
                && let Some(p) = g.point
            {
                return Some(AppSessionEvent::GuidePoint {
                    point: pos2(p.x as f32, p.y as f32),
                    label: g.label,
                });
            }
            if let Some([x, y, w, h]) = g.rect {
                let kind = match g.kind.as_str() {
                    "circle" => InkKind::Circle,
                    "arrow" => InkKind::Arrow,
                    "highlight" => InkKind::Highlight,
                    _ => InkKind::Rect,
                };
                return Some(AppSessionEvent::Ink {
                    kind,
                    rect: Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32)),
                    from: pos2(x as f32, y as f32),
                    to: pos2((x + w) as f32, (y + h) as f32),
                    text: g.label.unwrap_or_default(),
                    ttl_ms: 6000,
                });
            }
            None
        }
        DriverEvent::ConfirmRequest {
            confirm_id,
            summary,
            countdown_s,
            ..
        } => Some(AppSessionEvent::ConfirmRequest {
            confirm_id,
            summary,
            countdown_s,
        }),
        DriverEvent::LiveState(l) => Some(AppSessionEvent::LiveState {
            on: l.on,
            provider: l.provider,
            fps: l.fps,
            error: l.error,
        }),
        DriverEvent::LiveTranscript(tr) => Some(AppSessionEvent::LiveTranscript {
            role: tr.role,
            text: tr.text,
        }),
        DriverEvent::LiveActivity(act) => {
            if act.interrupted == Some(true) {
                Some(AppSessionEvent::LiveInterrupted)
            } else if act.who == "user" && act.active {
                Some(AppSessionEvent::LiveUserActive)
            } else {
                None
            }
        }
        DriverEvent::VoiceOut { pcm16_le, .. } => Some(AppSessionEvent::VoiceOut(pcm16_le)),
        DriverEvent::Safety { event, finished } => {
            if finished && event.outcome.as_deref() == Some("block") {
                Some(AppSessionEvent::SafetyBlocked(
                    event.reason.unwrap_or_else(|| "Blocked for safety".into()),
                ))
            } else {
                None
            }
        }
        DriverEvent::Escape => Some(AppSessionEvent::Escape),
        DriverEvent::Error(e) => Some(AppSessionEvent::Error(e.message)),
        DriverEvent::Log(_) => None,
    }
}

/// Resolve the capture scope and optional target binding from launch config and available apps.
/// Private mode fails closed: returns an error if no target app is selected or not found.
pub fn resolve_capture_scope(
    capture_mode: CaptureMode,
    target_app: Option<&str>,
    available_apps: &[(String, freefall_client_core::privacy::TargetBinding)],
) -> Result<(CaptureScope, Option<freefall_client_core::privacy::TargetBinding>), String> {
    match capture_mode {
        CaptureMode::Screen => Ok((CaptureScope::FullScreen { display: 1 }, None)),
        CaptureMode::App => {
            let name = target_app
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    "Private mode requires an app to share. Pick one in Settings > Privacy."
                        .to_string()
                })?;
            let (_, binding) = available_apps
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .ok_or_else(|| {
                    format!("Private mode could not find \"{name}\". Make sure it is running.")
                })?;
            Ok((
                CaptureScope::Private {
                    display: 1,
                    binding: *binding,
                    name: name.to_string(),
                },
                Some(*binding),
            ))
        }
    }
}

/// Window title of the full-screen transparent click-through overlay viewport.
/// Registered as a transparent own-window so full-screen X11 capture never
/// paints a full-screen black rectangle over the desktop.
pub const OVERLAY_TITLE: &str = "Freefall Overlay";

#[cfg(target_os = "linux")]
pub struct LinuxHost {
    own: freefall_linux::wm::OwnWindows,
    desktop: Option<std::sync::Arc<freefall_linux::x11::Desktop>>,
    agent_guard: freefall_linux::input_tap::AgentInputGuard,
}

#[cfg(target_os = "linux")]
impl LinuxHost {
    pub fn connect() -> Self {
        let own = freefall_linux::wm::OwnWindows::new();
        own.add_transparent_title(OVERLAY_TITLE);
        let desktop = freefall_linux::connect_desktop(own.clone()).ok();
        let agent_guard = freefall_linux::input_tap::AgentInputGuard::new();
        Self { own, desktop, agent_guard }
    }

    pub fn agent_guard(&self) -> freefall_linux::input_tap::AgentInputGuard {
        self.agent_guard.clone()
    }

    pub fn set_visible_to_capture(&self, visible: bool) {
        self.own.set_visible_to_capture(visible);
    }

    pub fn shareable_apps(&self) -> Vec<String> {
        let Some(d) = &self.desktop else {
            return Vec::new();
        };
        d.shareable_apps()
            .map(|apps| apps.into_iter().map(|a| a.name).collect())
            .unwrap_or_default()
    }

    pub fn pointer(&self) -> Option<Pos2> {
        self.desktop
            .as_ref()?
            .pointer()
            .map(|p| pos2(p.x as f32, p.y as f32))
    }

    pub fn screen_rect(&self) -> Rect {
        let default_screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));
        self.desktop
            .as_ref()
            .and_then(|d| d.display_bounds(1))
            .map(|[x, y, w, h]| Rect::from_min_size(pos2(x as f32, y as f32), vec2(w as f32, h as f32)))
            .unwrap_or(default_screen)
    }

    pub fn frontmost_with_name(&self) -> Option<(freefall_client_core::privacy::TargetBinding, String)> {
        self.desktop.as_ref()?.frontmost_with_name()
    }

    /// Hide the click-through overlay (and transient tray popover when not
    /// onboarding) from Ubuntu's dock, Alt+Tab, and Activities Overview.
    pub fn apply_window_hints(&self, hide_popover_from_taskbar: bool) {
        let Some(d) = &self.desktop else {
            return;
        };
        if hide_popover_from_taskbar {
            d.apply_own_window_hints(&[OVERLAY_TITLE, "Freefall"], &[OVERLAY_TITLE]);
        } else {
            d.apply_own_window_hints(&[OVERLAY_TITLE], &[OVERLAY_TITLE]);
        }
    }

    pub fn session_factory(&self) -> SessionFactory {
        let own = self.own.clone();
        let desktop = self.desktop.clone();
        let agent_guard = self.agent_guard.clone();
        Box::new(move |cfg: &SessionLaunchConfig| {
            own.set_visible_to_capture(cfg.include_own_windows);
            let desk = match &desktop {
                Some(d) => d.clone(),
                None => freefall_linux::connect_desktop(own.clone())?,
            };
            let available: Vec<(String, freefall_client_core::privacy::TargetBinding)> =
                if cfg.capture_mode == CaptureMode::App {
                    desk.shareable_apps()?
                        .into_iter()
                        .map(|a| (a.name, a.binding))
                        .collect()
                } else {
                    Vec::new()
                };
            let (scope, target_binding) = resolve_capture_scope(
                cfg.capture_mode,
                cfg.target_app.as_deref(),
                &available,
            )?;
            let backends = freefall_linux::real_backends_on_with_guard(
                desk,
                target_binding,
                agent_guard.clone(),
            );
            let mut dcfg = DriverConfig::new("freefall-linux/0.2");
            dcfg.mode = to_core_mode(cfg.mode);
            dcfg.scope = scope;
            dcfg.drive_consent = cfg.drive_consent;
            dcfg.confirmations = cfg.confirmations;
            dcfg.confirm_via_events = true;
            dcfg.capture_enabled = cfg.capture_enabled;
            dcfg.stale_ms = 2500.0;
            dcfg.pointer_tolerance = to_core_tolerance(cfg.pointer_tolerance);
            dcfg.speak_live = cfg.speak_live;

            let (handle, rx) = Driver::spawn(dcfg, cfg.url.clone(), backends)?;
            Ok(Box::new(DriverSessionClient {
                handle,
                rx: Mutex::new(rx),
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::privacy::TargetBinding;

    fn sample_binding(pid: u32) -> TargetBinding {
        TargetBinding {
            pid,
            start_time: 12345,
        }
    }

    #[test]
    fn resolve_scope_fullscreen_succeeds() {
        let (scope, binding) = resolve_capture_scope(CaptureMode::Screen, None, &[]).unwrap();
        assert_eq!(scope, CaptureScope::FullScreen { display: 1 });
        assert_eq!(binding, None);
    }

    #[test]
    fn resolve_scope_private_missing_app_fails_closed() {
        assert!(resolve_capture_scope(CaptureMode::App, None, &[]).is_err());
        assert!(resolve_capture_scope(CaptureMode::App, Some("   "), &[]).is_err());
    }

    #[test]
    fn resolve_scope_private_unknown_app_fails_closed() {
        let apps = vec![("Firefox".to_string(), sample_binding(100))];
        let err = resolve_capture_scope(CaptureMode::App, Some("Terminal"), &apps).unwrap_err();
        assert!(err.contains("Terminal"), "unexpected error: {err}");
    }

    #[test]
    fn resolve_scope_private_matched_app_returns_private_scope() {
        let b = sample_binding(42);
        let apps = vec![("Firefox".to_string(), b)];
        let (scope, binding) =
            resolve_capture_scope(CaptureMode::App, Some("firefox"), &apps).unwrap();
        assert_eq!(
            scope,
            CaptureScope::Private {
                display: 1,
                binding: b,
                name: "firefox".to_string(),
            }
        );
        assert_eq!(binding, Some(b));
    }
}
