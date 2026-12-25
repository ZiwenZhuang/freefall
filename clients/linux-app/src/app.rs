//! Main Linux desktop app shell (`eframe::App` with multi-viewport windows,
//! SNI tray, Ctrl+Space hotkey and transparent click-through overlay).

#[cfg(target_os = "linux")]
pub mod linux_shell {
    use crate::appearance;
    use crate::components;
    use crate::driver_bridge::LinuxHost;
    use crate::fonts;
    use crate::overlay::paint::paint_overlay;
    use crate::permissions::poll_permissions;
    use crate::screens::history::{HistoryUiState, show_history};
    use crate::screens::onboarding::{OnboardingUiState, show_onboarding};
    use crate::screens::popover::show_popover;
    use crate::screens::settings::{SettingsUiState, show_settings};
    use crate::screens::share::show_disclosure;
    use crate::state::{AppState, DemoState};
    use crate::theme::{self, Palette};
    use crate::tray::{TrayController, TrayEvent, TrayViewModel};
    use eframe::egui::{self, Pos2, Rect, ViewportBuilder, ViewportCommand, ViewportId, pos2, vec2};
    use freefall_linux::hotkey::{HotkeyEvent, HotkeyGrab};
    use freefall_linux::input_tap::{InputTap, TapEvent};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// Acquire a per-user single-instance lock via a Linux abstract Unix socket.
    /// Returns `Ok(Some(rx))` when this process is the primary instance (`rx`
    /// fires whenever a second launch asks to show/toggle Freefall), or
    /// `Ok(None)` when an existing instance was signaled and this process should exit.
    fn acquire_single_instance() -> Result<Option<mpsc::Receiver<()>>, String> {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};

        let uid = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "0".to_string());
        let name = format!("freefall-app-instance-{uid}");
        let addr = SocketAddr::from_abstract_name(name.as_bytes())
            .map_err(|e| format!("single-instance addr: {e}"))?;

        match UnixListener::bind_addr(&addr) {
            Ok(listener) => {
                let (tx, rx) = mpsc::channel();
                let _ = std::thread::Builder::new()
                    .name("freefall-instance".into())
                    .spawn(move || {
                        for conn in listener.incoming() {
                            if conn.is_ok() {
                                let _ = tx.send(());
                            }
                        }
                    });
                Ok(Some(rx))
            }
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                // Signal the running instance to show its popover and exit cleanly.
                let _ = UnixStream::connect_addr(&addr);
                Ok(None)
            }
            Err(e) => Err(format!("single-instance bind: {e}")),
        }
    }

    pub fn run_app() -> Result<(), String> {
        let activate_rx = match acquire_single_instance() {
            Ok(Some(rx)) => Some(rx),
            Ok(None) => return Ok(()),
            Err(_) => None,
        };

        let dark = appearance::detect_dark_mode();
        theme::set_dark(dark);
        theme::set_reduce_motion(appearance::detect_reduce_motion());

        let host = LinuxHost::connect();
        let factory = host.session_factory();
        let mut state = AppState::load(Some(factory));
        state.shareable_apps = host.shareable_apps();

        let tray = TrayController::spawn(state.tray_view_model(dark)).ok();
        let (hotkey_grab, hotkey_rx) = match HotkeyGrab::start_ctrl_space() {
            Ok((g, rx)) => (Some(g), Some(rx)),
            Err(_) => (None, None),
        };
        let (input_tap, tap_rx) = match InputTap::start_with_guard(host.agent_guard()) {
            Ok((t, rx)) => (Some(t), Some(rx)),
            Err(_) => (None, None),
        };

        let show_onboarding_initially = !state.settings.onboarded;
        if !show_onboarding_initially {
            state.connect();
        }

        let native_options = eframe::NativeOptions {
            viewport: ViewportBuilder::default()
                .with_inner_size(vec2(360.0, 656.0))
                .with_resizable(false)
                .with_decorations(false)
                .with_transparent(true)
                .with_always_on_top()
                .with_taskbar(false)
                .with_visible(!show_onboarding_initially)
                .with_title("Freefall"),
            ..Default::default()
        };

        eframe::run_native(
            "Freefall",
            native_options,
            Box::new(move |cc| {
                fonts::install(&cc.egui_ctx);
                components::apply_visuals(&cc.egui_ctx, &Palette::for_dark(dark));
                let initial_screen = host.screen_rect();
                Ok(Box::new(FreefallApp {
                    state,
                    host,
                    tray,
                    last_tray_vm: TrayViewModel::default(),
                    _hotkey_grab: hotkey_grab,
                    hotkey_rx,
                    _input_tap: input_tap,
                    tap_rx,
                    activate_rx,
                    dark,
                    started: Instant::now(),
                    last_perm_poll: Instant::now(),
                    last_theme_poll: Instant::now(),
                    last_desktop_sync: Instant::now(),
                    last_screen_poll: Instant::now(),
                    last_hint_poll: Instant::now() - Duration::from_secs(5),
                    popover_visible: !show_onboarding_initially,
                    popover_had_focus: false,
                    show_onboarding: show_onboarding_initially,
                    show_settings: false,
                    show_history: false,
                    show_disclosure: false,
                    onboarding_ui: OnboardingUiState::default(),
                    settings_ui: SettingsUiState::default(),
                    history_ui: HistoryUiState::default(),
                    screen_rect: initial_screen,
                    overlay_passthrough: true,
                }))
            }),
        )
        .map_err(|e| format!("eframe error: {e}"))
    }

    struct FreefallApp {
        state: AppState,
        host: LinuxHost,
        tray: Option<TrayController>,
        last_tray_vm: TrayViewModel,
        _hotkey_grab: Option<HotkeyGrab>,
        hotkey_rx: Option<mpsc::Receiver<HotkeyEvent>>,
        _input_tap: Option<InputTap>,
        tap_rx: Option<mpsc::Receiver<TapEvent>>,
        activate_rx: Option<mpsc::Receiver<()>>,
        dark: bool,
        started: Instant,
        last_perm_poll: Instant,
        last_theme_poll: Instant,
        last_desktop_sync: Instant,
        last_screen_poll: Instant,
        last_hint_poll: Instant,

        popover_visible: bool,
        popover_had_focus: bool,
        show_onboarding: bool,
        show_settings: bool,
        show_history: bool,
        show_disclosure: bool,

        onboarding_ui: OnboardingUiState,
        settings_ui: SettingsUiState,
        history_ui: HistoryUiState,

        screen_rect: Rect,
        overlay_passthrough: bool,
    }

    impl FreefallApp {
        fn toggle_popover(&mut self, ctx: &egui::Context) {
            self.popover_visible = !self.popover_visible;
            if self.popover_visible {
                self.popover_had_focus = false;
                let scr = self.host.screen_rect();
                self.screen_rect = scr;
                self.last_screen_poll = Instant::now();
                let ptr = self.host.pointer();
                if let Some(p) = ptr {
                    let x = (p.x - 180.0).clamp(scr.left() + 8.0, (scr.right() - 368.0).max(8.0));
                    let y = (p.y + 12.0).clamp(scr.top() + 32.0, (scr.bottom() - 620.0).max(32.0));
                    ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(x, y)));
                }
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }

        fn hide_popover(&mut self, ctx: &egui::Context) {
            if self.popover_visible {
                self.popover_visible = false;
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            }
        }

        fn should_show_overlay(&self) -> bool {
            (!self.show_onboarding && self.state.buddy.visible)
                || !self.state.buddy.ink.is_empty()
                || matches!(self.state.demo, DemoState::Running)
        }

        fn tick_state(&mut self, ctx: &egui::Context) -> (Pos2, f64) {
            self.poll_external_events(ctx);

            // Sync own-window capture exclusion setting.
            self.host
                .set_visible_to_capture(self.state.settings.let_model_see_freefall);

            // Periodically refresh screen bounds (avoid 60 Hz RandR queries).
            if self.last_screen_poll.elapsed() >= Duration::from_secs(2) {
                self.last_screen_poll = Instant::now();
                self.screen_rect = self.host.screen_rect();
            }

            // Keep EWMH _NET_WM_STATE_SKIP_TASKBAR / _NET_WM_STATE_SKIP_PAGER
            // applied to Freefall Overlay and the tray popover (winit ignores
            // with_taskbar(false) on X11). Fast for the first few seconds after
            // launch/mapping, then every 2 s.
            let hint_interval = if self.started.elapsed() < Duration::from_secs(5) {
                Duration::from_millis(400)
            } else {
                Duration::from_secs(2)
            };
            if self.last_hint_poll.elapsed() >= hint_interval {
                self.last_hint_poll = Instant::now();
                self.host.apply_window_hints(!self.show_onboarding);
            }

            // Advance AppState + BuddyModel.
            let pointer: Pos2 = self.host.pointer().unwrap_or(self.state.pointer);
            if self.last_desktop_sync.elapsed() >= Duration::from_millis(250) {
                self.last_desktop_sync = Instant::now();
                let frontmost = self.host.frontmost_with_name();
                self.state.update_desktop_state(frontmost, pointer);
            }
            let now = self.started.elapsed().as_secs_f64();
            self.state.tick(now, pointer);

            // Disclosure gate triggered by connect().
            if self.state.request_show_disclosure {
                self.state.request_show_disclosure = false;
                if !self.show_onboarding {
                    self.state.shareable_apps = self.host.shareable_apps();
                    self.show_disclosure = true;
                }
            }

            // Update tray icon/title/tooltip when changed.
            let vm = self.state.tray_view_model(self.dark);
            if vm != self.last_tray_vm {
                self.last_tray_vm = vm.clone();
                if let Some(t) = &self.tray {
                    t.update(vm);
                }
            }

            (pointer, now)
        }

        fn poll_external_events(&mut self, ctx: &egui::Context) {
            // Tray events.
            let tray_events: Vec<TrayEvent> = self
                .tray
                .as_ref()
                .map(|t| {
                    let mut v = Vec::new();
                    while let Ok(ev) = t.rx.try_recv() {
                        v.push(ev);
                    }
                    v
                })
                .unwrap_or_default();
            for ev in tray_events {
                match ev {
                    TrayEvent::TogglePopover => self.toggle_popover(ctx),
                    TrayEvent::OpenSettings => {
                        self.hide_popover(ctx);
                        self.state.shareable_apps = self.host.shareable_apps();
                        self.show_settings = true;
                    }
                    TrayEvent::OpenHistory => {
                        self.hide_popover(ctx);
                        self.show_history = true;
                    }
                    TrayEvent::Quit => {
                        self.state.request_quit = true;
                    }
                }
            }

            // Second-instance activation signal: show/toggle popover.
            let mut activated = false;
            if let Some(rx) = &self.activate_rx {
                while rx.try_recv().is_ok() {
                    activated = true;
                }
            }
            if activated && !self.popover_visible {
                self.toggle_popover(ctx);
            }

            // Global Ctrl+Space hotkey.
            let hk_events: Vec<HotkeyEvent> = self
                .hotkey_rx
                .as_ref()
                .map(|rx| {
                    let mut v = Vec::new();
                    while let Ok(ev) = rx.try_recv() {
                        v.push(ev);
                    }
                    v
                })
                .unwrap_or_default();
            for ev in hk_events {
                match ev {
                    HotkeyEvent::Pressed => self.state.start_listening(),
                    HotkeyEvent::Released => self.state.stop_listening(),
                }
            }

            // Global XInput2 input tap (Esc twice, user takeover, single Esc).
            let tap_events: Vec<TapEvent> = self
                .tap_rx
                .as_ref()
                .map(|rx| {
                    let mut v = Vec::new();
                    while let Ok(ev) = rx.try_recv() {
                        v.push(ev);
                    }
                    v
                })
                .unwrap_or_default();
            for ev in tap_events {
                self.state
                    .forward_user_input(ev.to_user_event(), ev.is_escape_down());
            }

            // Periodic permissions poll (every 1 s while onboarding or settings open).
            if (self.show_onboarding || self.show_settings)
                && self.last_perm_poll.elapsed() >= Duration::from_secs(1)
            {
                self.last_perm_poll = Instant::now();
                self.state.permissions = poll_permissions();
            }

            // Periodic GNOME theme poll (every 3 s).
            if self.last_theme_poll.elapsed() >= Duration::from_secs(3) {
                self.last_theme_poll = Instant::now();
                let new_dark = appearance::detect_dark_mode();
                if new_dark != self.dark {
                    self.dark = new_dark;
                    theme::set_dark(new_dark);
                    components::apply_visuals(ctx, &Palette::for_dark(new_dark));
                }
            }
        }
    }

    impl eframe::App for FreefallApp {
        fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
            [0.0, 0.0, 0.0, 0.0]
        }

        fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
            self.tick_state(ctx);
            if self.state.request_quit {
                self.state.shutdown();
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            // If any child viewport needs to open while the root popover is hidden,
            // wake up `ui()` once so `show_viewport_immediate` can map it.
            if self.show_onboarding
                || self.show_settings
                || self.show_history
                || self.show_disclosure
                || self.should_show_overlay()
            {
                ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            }
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            let ctx = ui.ctx().clone();
            let (pointer, now) = self.tick_state(&ctx);

            // Quit request.
            if self.state.request_quit {
                self.state.shutdown();
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }

            let pal = Palette::for_dark(self.dark);

            // eframe unconditionally calls `window.set_visible(true)` on the root
            // viewport after the first frame; re-hide it whenever the popover is
            // supposed to stay closed (e.g. during first-run onboarding).
            if !self.popover_visible {
                if ctx.input(|i| i.viewport().visible()) != Some(false) {
                    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                }
            } else {
                // Close popover on focus loss (transient behavior).
                let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
                if focused {
                    self.popover_had_focus = true;
                } else if self.popover_had_focus {
                    self.hide_popover(&ctx);
                }
            }

            // Root viewport: Popover.
            if self.popover_visible {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(pal.surface))
                    .show(ui, |ui| {
                        let acts = show_popover(ui, &mut self.state, &pal, false);
                        if acts.open_settings {
                            self.hide_popover(&ctx);
                            self.state.shareable_apps = self.host.shareable_apps();
                            self.show_settings = true;
                        }
                        if acts.open_history {
                            self.hide_popover(&ctx);
                            self.show_history = true;
                        }
                        if acts.quit {
                            self.state.request_quit = true;
                        }
                    });
            }

            // Onboarding viewport (540×470).
            if self.show_onboarding {
                let mut still_open = true;
                let mut finished = false;
                ctx.show_viewport_immediate(
                    ViewportId::from_hash_of("freefall_onboarding"),
                    ViewportBuilder::default()
                        .with_title("Freefall")
                        .with_inner_size(vec2(540.0, 470.0))
                        .with_resizable(false),
                    |ui, _class| {
                        if ui.ctx().input(|i| i.viewport().close_requested()) {
                            still_open = false;
                        }
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(pal.surface))
                            .show(ui, |ui| {
                                finished = show_onboarding(
                                    ui,
                                    &mut self.onboarding_ui,
                                    &mut self.state,
                                    &pal,
                                );
                            });
                    },
                );
                if finished || !still_open {
                    self.show_onboarding = false;
                    if finished {
                        self.state.connect();
                    }
                }
            }

            // Settings viewport (700×520).
            if self.show_settings {
                let mut still_open = true;
                ctx.show_viewport_immediate(
                    ViewportId::from_hash_of("freefall_settings"),
                    ViewportBuilder::default()
                        .with_title("Settings")
                        .with_inner_size(vec2(700.0, 520.0))
                        .with_resizable(false),
                    |ui, _class| {
                        if ui.ctx().input(|i| i.viewport().close_requested()) {
                            still_open = false;
                        }
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(pal.surface))
                            .show(ui, |ui| {
                                show_settings(ui, &mut self.settings_ui, &mut self.state, &pal);
                            });
                    },
                );
                if !still_open {
                    self.show_settings = false;
                }
            }

            // History viewport (780×520).
            if self.show_history {
                let mut still_open = true;
                ctx.show_viewport_immediate(
                    ViewportId::from_hash_of("freefall_history"),
                    ViewportBuilder::default()
                        .with_title("History")
                        .with_inner_size(vec2(780.0, 520.0))
                        .with_resizable(false),
                    |ui, _class| {
                        if ui.ctx().input(|i| i.viewport().close_requested()) {
                            still_open = false;
                        }
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(pal.surface))
                            .show(ui, |ui| {
                                show_history(ui, &mut self.history_ui, &mut self.state, &pal);
                            });
                    },
                );
                if !still_open {
                    self.show_history = false;
                }
            }

            // Disclosure viewport (480×250).
            if self.show_disclosure {
                let mut still_open = true;
                let mut accepted = false;
                ctx.show_viewport_immediate(
                    ViewportId::from_hash_of("freefall_disclosure"),
                    ViewportBuilder::default()
                        .with_title("What Freefall sends")
                        .with_inner_size(vec2(480.0, 250.0))
                        .with_resizable(false),
                    |ui, _class| {
                        if ui.ctx().input(|i| i.viewport().close_requested()) {
                            still_open = false;
                        }
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(pal.surface))
                            .show(ui, |ui| {
                                accepted = show_disclosure(ui, &mut self.state, &pal);
                            });
                    },
                );
                if accepted || !still_open {
                    self.show_disclosure = false;
                }
            }

            // Transparent click-through Overlay viewport (full primary screen).
            if self.should_show_overlay() {
                let over_pill = self
                    .state
                    .buddy
                    .pill_rect
                    .map(|r| r.expand(2.0).contains(pointer))
                    .unwrap_or(false);
                let want_passthrough = !over_pill;
                let scr = self.screen_rect;
                let overlay_id = ViewportId::from_hash_of("freefall_overlay");

                ctx.show_viewport_immediate(
                    overlay_id,
                    ViewportBuilder::default()
                        .with_title(crate::driver_bridge::OVERLAY_TITLE)
                        .with_position(scr.min)
                        .with_inner_size(scr.size())
                        .with_decorations(false)
                        .with_transparent(true)
                        .with_always_on_top()
                        .with_active(false)
                        .with_taskbar(false)
                        .with_mouse_passthrough(want_passthrough),
                    |ui, _class| {
                        if want_passthrough != self.overlay_passthrough {
                            self.overlay_passthrough = want_passthrough;
                            ui.ctx().send_viewport_cmd(ViewportCommand::MousePassthrough(
                                want_passthrough,
                            ));
                        }
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(egui::Color32::TRANSPARENT))
                            .show(ui, |ui| {
                                let inter = paint_overlay(ui, &self.state.buddy, scr, &pal);
                                self.state.buddy.pill_rect = inter.pill_rect;
                                if inter.stop_clicked {
                                    self.state.stop();
                                }
                                if let Some(ans) = inter.confirm_answer {
                                    self.state.buddy.answer_confirm(ans, now);
                                }
                                self.state.buddy.hover_confirm(inter.confirm_hovered, now);
                            });
                    },
                );
            }

            // 60 Hz animation cadence when overlay or active task is live.
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
            self.state.shutdown();
        }
    }
}
