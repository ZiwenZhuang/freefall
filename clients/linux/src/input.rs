//! Input backends for Linux (X11):
//!
//! - [`X11Input`] (`"x11-xtest"`): real X11 input execution via the XTEST
//!   extension for **Drive** and **Background** modes.
//!   - **Drive mode**: moves the real pointer, clicks, drags, scrolls, types,
//!     and sends key combos via XTEST.
//!   - **Background mode**: saves the pointer before moving, performs the
//!     action via XTEST, and restores the pointer back so the user's cursor
//!     stays put (element actions `press #n` / `type #n` / `focus #n` go
//!     through AT-SPI in `a11y.rs` without touching the pointer at all).
//!   - **Private mode** (`target: Some(binding)`): verifies every pointer
//!     coordinate hits an uncovered window of `target` before clicking.
//!   - **Self-suppression**: wraps every XTEST batch + `conn.sync()` in an
//!     [`crate::input_tap::AgentInputGuard`] so `InputTap` tags our synthetic
//!     XInput2 events with `EVENT_TAG` (while real user input and Esc twice
//!     always interrupt immediately).
//! - [`DryRunInput`] (`"x11-dryrun"`): refuses all posting (fallback when
//!   XTEST is unavailable or in unit tests).

use freefall_client_core::backend::Input;
use freefall_client_core::lines::Button;
use freefall_client_core::plan::PlannedEvent;
use freefall_client_core::privacy::TargetBinding;
use freefall_client_core::protocol::Mode;

/// `input_backend` name of [`DryRunInput`].
pub const DRY_RUN_INPUT: &str = "x11-dryrun";

/// `input_backend` name of [`X11Input`].
pub const XTEST_INPUT: &str = "x11-xtest";

/// Maximum scroll wheel button clicks per single `Scroll` event.
const MAX_SCROLL_NOTCHES: usize = 50;

/// Refuses every post (used in dry-run-only tests or when XTEST is unavailable).
#[derive(Debug, Default, Clone, Copy)]
pub struct DryRunInput;

impl Input for DryRunInput {
    fn name(&self) -> &'static str {
        DRY_RUN_INPUT
    }

    fn post(
        &mut self,
        events: &[PlannedEvent],
        mode: Mode,
        _target: Option<TargetBinding>,
    ) -> Result<&'static str, String> {
        Err(format!(
            "dry run: {} event(s) not posted; {} mode input is not available on this X11 display",
            events.len(),
            mode.as_str()
        ))
    }
}

/// Map a Freefall canonical key name (`freefall_client_core::keys::KEYS`) to its X11 keysym.
pub fn canonical_keysym(key: &str) -> Option<u32> {
    let k = key.trim().to_ascii_lowercase();
    if k.len() == 1 {
        let b = k.as_bytes()[0];
        if b.is_ascii_graphic() {
            return Some(b as u32);
        }
    }
    let sym = match k.as_str() {
        "return" => 0xff0d,        // XK_Return
        "tab" => 0xff09,           // XK_Tab
        "space" => 0x0020,         // XK_space
        "delete" => 0xff08,        // XK_BackSpace
        "escape" => 0xff1b,        // XK_Escape
        "forwarddelete" => 0xffff, // XK_Delete
        "home" => 0xff50,          // XK_Home
        "left" => 0xff51,          // XK_Left
        "up" => 0xff52,            // XK_Up
        "right" => 0xff53,         // XK_Right
        "down" => 0xff54,          // XK_Down
        "pageup" => 0xff55,        // XK_Page_Up
        "pagedown" => 0xff56,      // XK_Page_Down
        "end" => 0xff57,           // XK_End
        "help" => 0xff6a,          // XK_Help
        "capslock" => 0xffe5,      // XK_Caps_Lock
        "f1" => 0xffbe,
        "f2" => 0xffbf,
        "f3" => 0xffc0,
        "f4" => 0xffc1,
        "f5" => 0xffc2,
        "f6" => 0xffc3,
        "f7" => 0xffc4,
        "f8" => 0xffc5,
        "f9" => 0xffc6,
        "f10" => 0xffc7,
        "f11" => 0xffc8,
        "f12" => 0xffc9,
        "volumeup" => 0x1008_ff13,   // XF86XK_AudioRaiseVolume
        "volumedown" => 0x1008_ff11, // XF86XK_AudioLowerVolume
        "mute" => 0x1008_ff12,       // XF86XK_AudioMute
        "shift" => 0xffe1,           // XK_Shift_L
        "rightshift" => 0xffe2,      // XK_Shift_R
        "control" => 0xffe3,         // XK_Control_L
        "rightcontrol" => 0xffe4,    // XK_Control_R
        "option" => 0xffe9,          // XK_Alt_L
        "rightoption" => 0xffea,     // XK_Alt_R
        "cmd" => 0xffeb,             // XK_Super_L
        "rightcmd" => 0xffec,        // XK_Super_R
        "fn" => 0xfe03,              // XK_ISO_Level3_Shift
        _ => return None,
    };
    Some(sym)
}

/// Convert a Unicode character to its X11 keysym.
pub fn char_to_keysym(ch: char) -> u32 {
    match ch {
        '\n' | '\r' => 0xff0d, // XK_Return
        '\t' => 0xff09,        // XK_Tab
        '\x08' => 0xff08,      // XK_BackSpace
        c if (0x20..=0x7e).contains(&(c as u32)) => c as u32,
        c if (0xa0..=0xff).contains(&(c as u32)) => c as u32,
        c => 0x0100_0000 | (c as u32),
    }
}

/// Convert a Freefall mouse [`Button`] to X11 button number (1=left, 2=middle, 3=right).
pub fn x11_button(button: Button) -> u8 {
    match button {
        Button::Left => 1,
        Button::Middle => 2,
        Button::Right => 3,
    }
}

/// Convert Freefall `(dx, dy)` scroll deltas into a bounded sequence of X11
/// scroll wheel button numbers (4=up, 5=down, 6=left, 7=right).
pub fn scroll_buttons(dx: i64, dy: i64) -> Vec<u8> {
    let mut out = Vec::new();
    if dy != 0 {
        let btn = if dy > 0 { 4 } else { 5 };
        let count = dy.unsigned_abs().min(MAX_SCROLL_NOTCHES as u64) as usize;
        out.extend(std::iter::repeat_n(btn, count));
    }
    if dx != 0 {
        // Freefall convention: positive dx scrolls left/content-right, negative dx scrolls right.
        let btn = if dx > 0 { 6 } else { 7 };
        let count = dx.unsigned_abs().min(MAX_SCROLL_NOTCHES as u64) as usize;
        out.extend(std::iter::repeat_n(btn, count));
    }
    out
}

/// Score a `.desktop` file's contents against `query` (case-insensitive).
/// Returns `0` when `NoDisplay=true`, `Hidden=true`, or no field matches.
pub fn score_desktop_entry(file_stem: &str, contents: &str, query: &str) -> u8 {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return 0;
    }
    let mut in_desktop_entry = false;
    let mut candidates: Vec<String> = vec![file_stem.to_lowercase()];
    for raw in contents.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        if (k == "NoDisplay" || k == "Hidden") && v.eq_ignore_ascii_case("true") {
            return 0;
        }
        if k == "Type" && !v.eq_ignore_ascii_case("Application") {
            return 0;
        }
        if k == "Name"
            || k.starts_with("Name[")
            || k == "GenericName"
            || k.starts_with("GenericName[")
            || k == "StartupWMClass"
        {
            candidates.push(v.to_lowercase());
        }
    }
    let mut best = 0u8;
    for c in candidates {
        let s = if c == q {
            4
        } else if c.starts_with(&q) || c.ends_with(&format!(".{q}")) || c.ends_with(&format!("-{q}")) {
            3
        } else if c.contains(&q) {
            2
        } else {
            0
        };
        best = best.max(s);
    }
    best
}

#[cfg(target_os = "linux")]
mod xtest_impl {
    use super::*;
    use crate::input_tap::AgentInputGuard;
    use crate::x11::Desktop;
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        self, ConnectionExt as _, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT,
        KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
    };
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;
    use x11rb::wrapper::ConnectionExt as _;
    use x11rb::CURRENT_TIME;

    const XK_SHIFT_L: u32 = 0xffe1;
    const XK_CONTROL_L: u32 = 0xffe3;
    const XK_RETURN: u32 = 0xff0d;

    struct KeyLookup {
        min_keycode: u8,
        keysyms_per_keycode: usize,
        keysyms: Vec<u32>,
    }

    impl KeyLookup {
        fn load(conn: &RustConnection) -> Result<Self, String> {
            let setup = conn.setup();
            let min_kc = setup.min_keycode;
            let count = setup.max_keycode.saturating_sub(min_kc).saturating_add(1);
            let reply = conn
                .get_keyboard_mapping(min_kc, count)
                .map_err(|e| format!("xtest keymap: {e}"))?
                .reply()
                .map_err(|e| format!("xtest keymap: {e}"))?;
            Ok(Self {
                min_keycode: min_kc,
                keysyms_per_keycode: (reply.keysyms_per_keycode as usize).max(1),
                keysyms: reply.keysyms,
            })
        }

        /// Find `(keycode, needs_shift)` for `keysym` in the active keyboard mapping.
        fn find(&self, keysym: u32) -> Option<(u8, bool)> {
            if keysym == 0 {
                return None;
            }
            let n = self.keysyms.len() / self.keysyms_per_keycode;
            // First pass: unshifted column 0.
            for i in 0..n {
                let base = i * self.keysyms_per_keycode;
                if self.keysyms[base] == keysym {
                    return Some((self.min_keycode.saturating_add(i as u8), false));
                }
            }
            // Second pass: shifted column 1.
            if self.keysyms_per_keycode > 1 {
                for i in 0..n {
                    let base = i * self.keysyms_per_keycode;
                    if self.keysyms[base + 1] == keysym {
                        return Some((self.min_keycode.saturating_add(i as u8), true));
                    }
                }
            }
            None
        }
    }

    /// Real X11 XTEST input backend for Drive and Background modes.
    pub struct X11Input {
        desktop: Arc<Desktop>,
        guard: AgentInputGuard,
        conn: RustConnection,
        root: u32,
        keymap: KeyLookup,
        shift_kc: Option<u8>,
        ctrl_kc: Option<u8>,
        return_kc: Option<u8>,
    }

    impl X11Input {
        /// Connect to `$DISPLAY` and verify the XTEST extension is available.
        pub fn connect(desktop: Arc<Desktop>, guard: AgentInputGuard) -> Result<Self, String> {
            let (conn, screen) =
                x11rb::connect(None).map_err(|e| format!("xtest: cannot open X display: {e}"))?;
            let root = conn
                .setup()
                .roots
                .get(screen)
                .ok_or("xtest: no such screen")?
                .root;
            conn.xtest_get_version(2, 2)
                .map_err(|e| format!("xtest unavailable: {e}"))?
                .reply()
                .map_err(|e| format!("xtest unavailable: {e}"))?;
            let keymap = KeyLookup::load(&conn)?;
            let shift_kc = keymap.find(XK_SHIFT_L).map(|(kc, _)| kc);
            let ctrl_kc = keymap.find(XK_CONTROL_L).map(|(kc, _)| kc);
            let return_kc = keymap.find(XK_RETURN).map(|(kc, _)| kc);
            Ok(Self {
                desktop,
                guard,
                conn,
                root,
                keymap,
                shift_kc,
                ctrl_kc,
                return_kc,
            })
        }

        fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<(), String> {
            self.conn
                .xtest_fake_input(kind, detail, CURRENT_TIME, self.root, x, y, 0)
                .map_err(|e| format!("xtest_fake_input: {e}"))?;
            Ok(())
        }

        fn sync(&self) -> Result<(), String> {
            self.conn.sync().map_err(|e| format!("xtest sync: {e}"))
        }

        fn key_press(&self, kc: u8) -> Result<(), String> {
            self.fake(KEY_PRESS_EVENT, kc, 0, 0)
        }

        fn key_release(&self, kc: u8) -> Result<(), String> {
            self.fake(KEY_RELEASE_EVENT, kc, 0, 0)
        }

        fn type_unicode(&self, text: &str) -> Result<(), String> {
            for ch in text.chars() {
                let sym = char_to_keysym(ch);
                if let Some((kc, need_shift)) = self.keymap.find(sym) {
                    if need_shift
                        && let Some(sk) = self.shift_kc
                    {
                        self.key_press(sk)?;
                    }
                    self.key_press(kc)?;
                    self.key_release(kc)?;
                    if need_shift
                        && let Some(sk) = self.shift_kc
                    {
                        self.key_release(sk)?;
                    }
                    self.conn.flush().map_err(|e| format!("xtest flush: {e}"))?;
                    thread::sleep(Duration::from_millis(4));
                } else {
                    // Fallback for characters not in the current X11 keymap (e.g. CJK/emoji):
                    // standard GTK/Qt/IBus/Chromium Ctrl+Shift+U <hex> Enter sequence.
                    self.type_ctrl_shift_u(ch)?;
                }
            }
            Ok(())
        }

        fn type_ctrl_shift_u(&self, ch: char) -> Result<(), String> {
            let (Some(ctrl), Some(shift), Some(ret)) = (self.ctrl_kc, self.shift_kc, self.return_kc)
            else {
                return Err(format!("cannot type unicode char U+{:04X}: missing modifier keycodes", ch as u32));
            };
            let Some((u_kc, _)) = self.keymap.find('u' as u32) else {
                return Err("cannot type unicode char: missing 'u' keycode".into());
            };
            self.key_press(ctrl)?;
            self.key_press(shift)?;
            self.key_press(u_kc)?;
            self.key_release(u_kc)?;
            self.key_release(shift)?;
            self.key_release(ctrl)?;
            self.conn.flush().map_err(|e| format!("xtest flush: {e}"))?;
            thread::sleep(Duration::from_millis(8));

            let hex = format!("{:x}", ch as u32);
            for h in hex.chars() {
                if let Some((kc, _)) = self.keymap.find(h as u32) {
                    self.key_press(kc)?;
                    self.key_release(kc)?;
                }
            }
            self.key_press(ret)?;
            self.key_release(ret)?;
            self.conn.flush().map_err(|e| format!("xtest flush: {e}"))?;
            thread::sleep(Duration::from_millis(10));
            Ok(())
        }

        /// In Private mode, verify `(x, y)` lies on a visible, uncovered window of `target`.
        fn check_private_point(&self, x: f64, y: f64, target: TargetBinding) -> Result<(), String> {
            let wins = self.desktop.windows().map_err(|e| format!("window check failed: {e}"))?;
            // Walk topmost-first: first on-screen non-Freefall window covering (x, y) must belong to target.
            for w in wins.iter().rev() {
                if !w.on_screen || self.desktop.own_windows().is_own(w) {
                    continue;
                }
                let [wx, wy, ww, wh] = w.rect;
                if x >= wx && x < wx + ww && y >= wy && y < wy + wh {
                    return if w.owner == Some(target) {
                        Ok(())
                    } else {
                        Err("blocked by another app's window".into())
                    };
                }
            }
            Err("target app window is not at that point".into())
        }

        fn ensure_keymap_fresh(&mut self) {
            if let Ok(km) = KeyLookup::load(&self.conn) {
                self.shift_kc = km.find(XK_SHIFT_L).map(|(kc, _)| kc);
                self.ctrl_kc = km.find(XK_CONTROL_L).map(|(kc, _)| kc);
                self.return_kc = km.find(XK_RETURN).map(|(kc, _)| kc);
                self.keymap = km;
            }
        }
    }

    impl Input for X11Input {
        fn name(&self) -> &'static str {
            XTEST_INPUT
        }

        fn post(
            &mut self,
            events: &[PlannedEvent],
            mode: Mode,
            target: Option<TargetBinding>,
        ) -> Result<&'static str, String> {
            if matches!(mode, Mode::DryRun | Mode::Guide) {
                return Err(format!("{} mode never posts input", mode.as_str()));
            }
            if events.is_empty() {
                return Ok("noop");
            }

            // Refresh keymap cheaply when key/text events are present.
            if events.iter().any(|e| {
                matches!(
                    e,
                    PlannedEvent::KeyDown { .. }
                        | PlannedEvent::KeyUp { .. }
                        | PlannedEvent::Unicode { .. }
                )
            }) {
                self.ensure_keymap_fresh();
            }

            // Private mode guard: every coordinate must land on an uncovered target window.
            if let Some(binding) = target {
                for ev in events {
                    if let PlannedEvent::MouseMove { x, y } = ev {
                        self.check_private_point(*x, *y, binding)?;
                    }
                }
            }

            // In Background mode, save pointer before any mouse move and restore it afterwards.
            let has_pointer_move = events
                .iter()
                .any(|e| matches!(e, PlannedEvent::MouseMove { .. }));
            let saved_pointer = if mode == Mode::Background && has_pointer_move {
                self.desktop.pointer()
            } else {
                None
            };

            let _guard = self.guard.begin();
            let result: Result<(), String> = (|| {
                for (idx, ev) in events.iter().enumerate() {
                    let next = events.get(idx + 1);
                    match ev {
                        PlannedEvent::MouseMove { x, y } => {
                            let rx = x.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                            let ry = y.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                            self.fake(MOTION_NOTIFY_EVENT, 0, rx, ry)?;
                            self.sync()?;
                            if matches!(
                                next,
                                Some(
                                    PlannedEvent::MouseDown { .. }
                                        | PlannedEvent::MouseUp { .. }
                                        | PlannedEvent::Scroll { .. }
                                        | PlannedEvent::MouseMove { .. }
                                )
                            ) {
                                thread::sleep(Duration::from_millis(15));
                            }
                        }
                        PlannedEvent::MouseDown { button } => {
                            self.fake(BUTTON_PRESS_EVENT, x11_button(*button), 0, 0)?;
                            self.sync()?;
                            if matches!(
                                next,
                                Some(PlannedEvent::MouseUp { .. } | PlannedEvent::MouseMove { .. })
                            ) {
                                thread::sleep(Duration::from_millis(25));
                            }
                        }
                        PlannedEvent::MouseUp { button } => {
                            self.fake(BUTTON_RELEASE_EVENT, x11_button(*button), 0, 0)?;
                            self.sync()?;
                            if matches!(next, Some(PlannedEvent::MouseDown { .. })) {
                                thread::sleep(Duration::from_millis(40));
                            }
                        }
                        PlannedEvent::Scroll { dx, dy } => {
                            for btn in scroll_buttons(*dx, *dy) {
                                self.fake(BUTTON_PRESS_EVENT, btn, 0, 0)?;
                                self.fake(BUTTON_RELEASE_EVENT, btn, 0, 0)?;
                                self.conn.flush().map_err(|e| format!("xtest flush: {e}"))?;
                                thread::sleep(Duration::from_millis(8));
                            }
                            self.sync()?;
                        }
                        PlannedEvent::KeyDown { key } => {
                            let sym = canonical_keysym(key)
                                .ok_or_else(|| format!("unknown key '{key}'"))?;
                            let (kc, _) = self
                                .keymap
                                .find(sym)
                                .ok_or_else(|| format!("key '{key}' is not mapped in current X11 layout"))?;
                            self.key_press(kc)?;
                            self.sync()?;
                            if matches!(
                                next,
                                Some(PlannedEvent::KeyUp { .. } | PlannedEvent::KeyDown { .. })
                            ) {
                                thread::sleep(Duration::from_millis(20));
                            }
                        }
                        PlannedEvent::KeyUp { key } => {
                            let sym = canonical_keysym(key)
                                .ok_or_else(|| format!("unknown key '{key}'"))?;
                            let (kc, _) = self
                                .keymap
                                .find(sym)
                                .ok_or_else(|| format!("key '{key}' is not mapped in current X11 layout"))?;
                            self.key_release(kc)?;
                            self.sync()?;
                        }
                        PlannedEvent::Unicode { text } => {
                            self.type_unicode(text)?;
                            self.sync()?;
                        }
                        PlannedEvent::Sleep { ms } => {
                            thread::sleep(Duration::from_millis((*ms).min(5_000)));
                        }
                    }
                }
                Ok(())
            })();

            // Restore user's pointer in Background mode (even on error) before dropping _guard.
            if let Some(ptr) = saved_pointer {
                let rx = ptr.x.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                let ry = ptr.y.round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                let _ = self.fake(MOTION_NOTIFY_EVENT, 0, rx, ry);
                let _ = self.sync();
            }
            let _ = xproto::ModMask::SHIFT; // keep xproto import cleanly used

            result?;
            Ok(if mode == Mode::Background {
                "xtest-bg"
            } else {
                "xtest"
            })
        }

        fn open(
            &mut self,
            target_app: &str,
            mode: Mode,
            bound: Option<TargetBinding>,
        ) -> Result<&'static str, String> {
            if matches!(mode, Mode::DryRun | Mode::Guide) {
                return Err(format!("{} mode never opens apps", mode.as_str()));
            }
            let query = target_app.trim();
            if query.is_empty() {
                return Err("open needs a non-empty app name".into());
            }

            // 1. Focus an existing managed window (including minimized ones) via EWMH.
            let wins = self.desktop.windows()?;
            if let Some(w) = crate::wm::match_window(
                &wins,
                self.desktop.own_windows(),
                query,
                bound,
                &crate::wm::proc_name,
            ) {
                let _guard = self.guard.begin();
                self.desktop.activate_window(w.props.id)?;
                thread::sleep(Duration::from_millis(150));
                return Ok("x11-activate");
            }

            if bound.is_some() {
                return Err(format!(
                    "private mode: cannot open '{query}' outside the shared app"
                ));
            }

            // 2. Launch a URL or installed desktop application.
            launch_desktop_app(query)
        }
    }

    fn launch_desktop_app(query: &str) -> Result<&'static str, String> {
        use std::path::PathBuf;
        use std::process::{Command, Stdio};

        if query.starts_with("http://") || query.starts_with("https://") {
            Command::new("xdg-open")
                .arg(query)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("failed to launch xdg-open: {e}"))?;
            thread::sleep(Duration::from_millis(200));
            return Ok("x11-launch");
        }

        let mut dirs: Vec<PathBuf> = vec![
            PathBuf::from("/usr/share/applications"),
            PathBuf::from("/usr/local/share/applications"),
            PathBuf::from("/var/lib/snapd/desktop/applications"),
            PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        ];
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join(".local/share/applications"));
        }

        let mut best: Option<(u8, String, PathBuf)> = None;
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let stem = file_name.trim_end_matches(".desktop");
                let Ok(contents) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let score = score_desktop_entry(stem, &contents, query);
                if score > 0 && best.as_ref().is_none_or(|(bs, _, _)| score > *bs) {
                    best = Some((score, file_name.to_string(), path));
                }
            }
        }

        let Some((_, desktop_id, path)) = best else {
            return Err(format!("no running window or desktop app matched '{query}'"));
        };

        let launched = Command::new("gtk-launch")
            .arg(&desktop_id)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .or_else(|_| {
                Command::new("gio")
                    .args(["launch", &path.to_string_lossy()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
            })
            .map_err(|e| format!("failed to launch '{desktop_id}': {e}"))?;
        let _ = launched;
        thread::sleep(Duration::from_millis(250));
        Ok("x11-launch")
    }
}

#[cfg(target_os = "linux")]
pub use xtest_impl::X11Input;

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::keys::KEYS;

    #[test]
    fn refuses_every_mode_in_dry_run_input() {
        let mut i = DryRunInput;
        assert_eq!(i.name(), "x11-dryrun");
        for mode in [Mode::Background, Mode::Drive] {
            let e = i
                .post(&[PlannedEvent::Sleep { ms: 1 }], mode, None)
                .unwrap_err();
            assert!(e.starts_with("dry run:") && e.contains("not posted"), "{e}");
        }
    }

    #[test]
    fn every_canonical_key_maps_to_an_x11_keysym() {
        for &k in KEYS {
            assert!(
                canonical_keysym(k).is_some(),
                "canonical key '{k}' missing X11 keysym mapping"
            );
        }
        assert_eq!(canonical_keysym("return"), Some(0xff0d));
        assert_eq!(canonical_keysym("delete"), Some(0xff08));
        assert_eq!(canonical_keysym("forwarddelete"), Some(0xffff));
        assert_eq!(canonical_keysym("cmd"), Some(0xffeb));
        assert_eq!(canonical_keysym("control"), Some(0xffe3));
        assert_eq!(canonical_keysym("option"), Some(0xffe9));
        assert_eq!(canonical_keysym("nope"), None);
    }

    #[test]
    fn unicode_and_scroll_mappings() {
        assert_eq!(char_to_keysym('a'), b'a' as u32);
        assert_eq!(char_to_keysym('\n'), 0xff0d);
        assert_eq!(char_to_keysym('中'), 0x0100_0000 | ('中' as u32));

        assert_eq!(scroll_buttons(0, 3), vec![4, 4, 4]);
        assert_eq!(scroll_buttons(0, -2), vec![5, 5]);
        assert_eq!(scroll_buttons(1, -1), vec![5, 6]);
        assert_eq!(scroll_buttons(-2, 0), vec![7, 7]);
        assert_eq!(scroll_buttons(0, 10_000).len(), MAX_SCROLL_NOTCHES);
    }

    #[test]
    fn scores_desktop_entries_for_open_launch() {
        let feishu = "[Desktop Entry]\nType=Application\nName=Feishu\nName[zh_CN]=飞书\nStartupWMClass=Bytedance-feishu\n";
        assert_eq!(score_desktop_entry("bytedance-feishu", feishu, "Feishu"), 4);
        assert_eq!(score_desktop_entry("bytedance-feishu", feishu, "飞书"), 4);
        assert_eq!(score_desktop_entry("bytedance-feishu", feishu, "bytedance-feishu"), 4);
        assert_eq!(score_desktop_entry("bytedance-feishu", feishu, "Firefox"), 0);

        let hidden = "[Desktop Entry]\nType=Application\nName=Feishu\nNoDisplay=true\n";
        assert_eq!(score_desktop_entry("bytedance-feishu", hidden, "Feishu"), 0);
    }
}
