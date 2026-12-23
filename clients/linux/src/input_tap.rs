//! Listen-only global input monitor on X11 via XInput2 raw events on the root
//! window (no grabs: never blocks or modifies user input).
//!
//! Emits [`TapEvent`]s over an `std::sync::mpsc::Receiver` from a dedicated
//! background thread: key down/up with keysym and modifiers, modifier changes,
//! pointer moves with raw deltas and global coordinates, button presses/releases,
//! drags, and scroll events. Each event can be converted directly into a
//! [`freefall_client_core::safety::UserEvent`] via [`TapEvent::to_user_event`]
//! for Esc-twice stop, single-Esc callback, and takeover detection.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use freefall_client_core::safety::{EVENT_TAG, UserEvent, UserEventKind};
use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _, Device, EventMask as XiEventMask, Fp3232, XIEventMask};
use x11rb::protocol::xproto::{
    ClientMessageData, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// X11 keysym for Escape (`XK_Escape`).
pub const XK_ESCAPE: u32 = 0xff1b;
pub const XK_SHIFT_L: u32 = 0xffe1;
pub const XK_SHIFT_R: u32 = 0xffe2;
pub const XK_CONTROL_L: u32 = 0xffe3;
pub const XK_CONTROL_R: u32 = 0xffe4;
pub const XK_META_L: u32 = 0xffe7;
pub const XK_META_R: u32 = 0xffe8;
pub const XK_ALT_L: u32 = 0xffe9;
pub const XK_ALT_R: u32 = 0xffea;
pub const XK_SUPER_L: u32 = 0xffeb;
pub const XK_SUPER_R: u32 = 0xffec;
pub const XK_ISO_LEVEL3_SHIFT: u32 = 0xfe03;

/// Currently held keyboard modifiers tracked from raw key events.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub super_key: bool,
}

impl Modifiers {
    pub fn any(self) -> bool {
        self.shift || self.ctrl || self.alt || self.super_key
    }
}

/// Kind of observed global user input event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TapEventKind {
    KeyDown { keycode: u32, keysym: u32 },
    KeyUp { keycode: u32, keysym: u32 },
    ModifierChanged { keycode: u32, keysym: u32, pressed: bool },
    MouseDown { button: u32 },
    MouseUp { button: u32 },
    MouseMove { dx: f64, dy: f64 },
    MouseDrag { dx: f64, dy: f64 },
    Scroll { button: u32 },
}

/// Shared guard between [`crate::input::X11Input`] and [`InputTap`].
///
/// X11 XTEST events show up in XInput2 raw events without an arbitrary user-data
/// tag. Wrapping every XTEST injection (plus `conn.sync()`) in [`AgentInputGuard::begin`]
/// lets `InputTap` mark those synthetic events with [`EVENT_TAG`] so the safety
/// arbiter ignores our own input while real user input — and ALWAYS Escape —
/// still interrupts immediately.
#[derive(Clone, Debug)]
pub struct AgentInputGuard {
    inner: Arc<GuardInner>,
}

#[derive(Debug)]
struct GuardInner {
    epoch: Instant,
    active: AtomicUsize,
    grace_until_ms: AtomicU64,
}

/// Scoped guard returned by [`AgentInputGuard::begin`].
pub struct AgentPostingGuard<'a> {
    guard: &'a AgentInputGuard,
    grace_ms: u64,
}

impl Default for AgentInputGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl AgentInputGuard {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(GuardInner {
                epoch: Instant::now(),
                active: AtomicUsize::new(0),
                grace_until_ms: AtomicU64::new(0),
            }),
        }
    }

    fn now_ms(&self) -> u64 {
        self.inner.epoch.elapsed().as_millis().min(u64::MAX as u128) as u64
    }

    /// Mark the start of an XTEST injection batch. On drop, extends a short
    /// grace window (`100 ms`) so already-queued XInput2 raw events from the
    /// X server are still tagged as agent-generated.
    pub fn begin(&self) -> AgentPostingGuard<'_> {
        self.begin_with_grace(100)
    }

    pub fn begin_with_grace(&self, grace_ms: u64) -> AgentPostingGuard<'_> {
        self.inner.active.fetch_add(1, Ordering::SeqCst);
        AgentPostingGuard { guard: self, grace_ms }
    }

    /// True while an XTEST injection is in flight or within its post-sync grace window.
    pub fn is_active(&self) -> bool {
        if self.inner.active.load(Ordering::SeqCst) > 0 {
            return true;
        }
        let until = self.inner.grace_until_ms.load(Ordering::SeqCst);
        until > 0 && self.now_ms() <= until
    }
}

impl Drop for AgentPostingGuard<'_> {
    fn drop(&mut self) {
        let deadline = self.guard.now_ms().saturating_add(self.grace_ms);
        self.guard.inner.grace_until_ms.fetch_max(deadline, Ordering::SeqCst);
        self.guard.inner.active.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One global input event observed by [`InputTap`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapEvent {
    pub kind: TapEventKind,
    pub modifiers: Modifiers,
    /// Pointer position in global points when applicable (`Mouse*`, `Scroll`).
    pub x: Option<f64>,
    pub y: Option<f64>,
    /// Monotonic seconds since the tap started.
    pub t: f64,
    /// True when observed while Freefall's own XTEST backend was injecting input
    /// (never true for Escape key-down).
    pub agent_generated: bool,
}

impl TapEvent {
    /// True when this event is a key-down of Escape.
    pub fn is_escape_down(&self) -> bool {
        matches!(self.kind, TapEventKind::KeyDown { keysym: XK_ESCAPE, .. })
    }

    /// Convert to `freefall_client_core::safety::UserEvent` for the session
    /// driver's input arbiter (`DriverHandle::user_input`).
    pub fn to_user_event(&self) -> UserEvent {
        let kind = match self.kind {
            TapEventKind::KeyDown { keysym, .. } => UserEventKind::KeyDown { escape: keysym == XK_ESCAPE },
            TapEventKind::KeyUp { .. } => UserEventKind::KeyUp,
            TapEventKind::ModifierChanged { .. } => UserEventKind::FlagsChanged,
            TapEventKind::MouseDown { .. } => UserEventKind::MouseDown,
            TapEventKind::MouseUp { .. } => UserEventKind::MouseUp,
            TapEventKind::MouseMove { .. } => UserEventKind::MouseMove,
            TapEventKind::MouseDrag { .. } => UserEventKind::MouseDrag,
            TapEventKind::Scroll { .. } => UserEventKind::Scroll,
        };
        let tag = if self.agent_generated && !self.is_escape_down() { EVENT_TAG } else { 0 };
        let mut ev = UserEvent::new(kind, tag, self.t);
        if let (Some(x), Some(y)) = (self.x, self.y) {
            ev = ev.with_pos(x, y);
        }
        ev
    }
}

/// Pure keyboard mapping table (keycode -> keysyms) for translating X11 keycodes.
#[derive(Debug, Clone)]
pub struct KeyMap {
    min_keycode: u8,
    keysyms_per_keycode: usize,
    keysyms: Vec<u32>,
}

impl KeyMap {
    pub fn new(min_keycode: u8, keysyms_per_keycode: usize, keysyms: Vec<u32>) -> Self {
        KeyMap { min_keycode, keysyms_per_keycode: keysyms_per_keycode.max(1), keysyms }
    }

    /// Look up the keysym for `keycode` (column 1 when `shifted` and non-zero,
    /// otherwise column 0). Returns `0` (`NoSymbol`) if out of range.
    pub fn keysym(&self, keycode: u32, shifted: bool) -> u32 {
        let Ok(kc) = u8::try_from(keycode) else { return 0 };
        if kc < self.min_keycode {
            return 0;
        }
        let base = (kc - self.min_keycode) as usize * self.keysyms_per_keycode;
        if shifted
            && self.keysyms_per_keycode > 1
            && let Some(&sym) = self.keysyms.get(base + 1)
            && sym != 0
        {
            return sym;
        }
        self.keysyms.get(base).copied().unwrap_or(0)
    }
}

/// Whether `keysym` is a modifier key tracked in [`Modifiers`].
pub fn is_modifier_keysym(keysym: u32) -> bool {
    matches!(
        keysym,
        XK_SHIFT_L
            | XK_SHIFT_R
            | XK_CONTROL_L
            | XK_CONTROL_R
            | XK_ALT_L
            | XK_ALT_R
            | XK_ISO_LEVEL3_SHIFT
            | XK_SUPER_L
            | XK_SUPER_R
            | XK_META_L
            | XK_META_R
    )
}

/// Convert XInput2 32.32 fixed-point value to `f64`.
pub fn fp3232_to_f64(v: Fp3232) -> f64 {
    v.integral as f64 + (v.frac as f64) / 4_294_967_296.0
}

/// Extract `(dx, dy)` from an XInput2 raw motion valuator mask + axis values.
/// Valuator 0 is X, valuator 1 is Y.
pub fn extract_motion_deltas(valuator_mask: &[u32], axisvalues: &[Fp3232]) -> (f64, f64) {
    let mask0 = valuator_mask.first().copied().unwrap_or(0);
    let mut idx = 0usize;
    let dx = if mask0 & 1 != 0 {
        let v = axisvalues.get(idx).copied().map(fp3232_to_f64).unwrap_or(0.0);
        idx += 1;
        v
    } else {
        0.0
    };
    let dy = if mask0 & 2 != 0 {
        axisvalues.get(idx).copied().map(fp3232_to_f64).unwrap_or(0.0)
    } else {
        0.0
    };
    (dx, dy)
}

/// Pure state machine turning raw XInput2 facts into [`TapEvent`]s.
#[derive(Debug, Default)]
pub struct TapState {
    modifiers: Modifiers,
    held_buttons: u32,
}

impl TapState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    pub fn on_key(&mut self, keycode: u32, keysym: u32, pressed: bool, t: f64) -> TapEvent {
        let is_mod = match keysym {
            XK_SHIFT_L | XK_SHIFT_R => {
                self.modifiers.shift = pressed;
                true
            }
            XK_CONTROL_L | XK_CONTROL_R => {
                self.modifiers.ctrl = pressed;
                true
            }
            XK_ALT_L | XK_ALT_R | XK_ISO_LEVEL3_SHIFT => {
                self.modifiers.alt = pressed;
                true
            }
            XK_SUPER_L | XK_SUPER_R | XK_META_L | XK_META_R => {
                self.modifiers.super_key = pressed;
                true
            }
            _ => false,
        };
        let kind = if is_mod {
            TapEventKind::ModifierChanged { keycode, keysym, pressed }
        } else if pressed {
            TapEventKind::KeyDown { keycode, keysym }
        } else {
            TapEventKind::KeyUp { keycode, keysym }
        };
        TapEvent { kind, modifiers: self.modifiers, x: None, y: None, t, agent_generated: false }
    }

    pub fn on_button(&mut self, button: u32, pressed: bool, pos: Option<(f64, f64)>, t: f64) -> Option<TapEvent> {
        let (x, y) = pos.map(|(a, b)| (Some(a), Some(b))).unwrap_or((None, None));
        // X11 buttons 4..=7 are vertical/horizontal scroll wheel notches.
        if (4..=7).contains(&button) {
            return pressed.then_some(TapEvent {
                kind: TapEventKind::Scroll { button },
                modifiers: self.modifiers,
                x,
                y,
                t,
                agent_generated: false,
            });
        }
        if button < 32 {
            let bit = 1u32 << button;
            if pressed {
                self.held_buttons |= bit;
            } else {
                self.held_buttons &= !bit;
            }
        }
        let kind = if pressed { TapEventKind::MouseDown { button } } else { TapEventKind::MouseUp { button } };
        Some(TapEvent { kind, modifiers: self.modifiers, x, y, t, agent_generated: false })
    }

    pub fn on_motion(&mut self, dx: f64, dy: f64, pos: Option<(f64, f64)>, t: f64) -> TapEvent {
        let (x, y) = pos.map(|(a, b)| (Some(a), Some(b))).unwrap_or((None, None));
        let kind = if self.held_buttons != 0 {
            TapEventKind::MouseDrag { dx, dy }
        } else {
            TapEventKind::MouseMove { dx, dy }
        };
        TapEvent { kind, modifiers: self.modifiers, x, y, t, agent_generated: false }
    }
}

fn load_keymap(conn: &RustConnection) -> KeyMap {
    let setup = conn.setup();
    let min_kc = setup.min_keycode;
    let count = setup.max_keycode.saturating_sub(min_kc).saturating_add(1);
    match conn.get_keyboard_mapping(min_kc, count).ok().and_then(|c| c.reply().ok()) {
        Some(r) => KeyMap::new(min_kc, r.keysyms_per_keycode as usize, r.keysyms),
        None => KeyMap::new(min_kc, 1, Vec::new()),
    }
}

fn query_pointer_pos(conn: &RustConnection, root: u32) -> Option<(f64, f64)> {
    let r = conn.query_pointer(root).ok()?.reply().ok()?;
    Some((r.root_x as f64, r.root_y as f64))
}

/// Running XInput2 raw-event tap. Stops cleanly and joins its thread on [`Drop`].
pub struct InputTap {
    conn: Arc<RustConnection>,
    wake_win: u32,
    wake_atom: u32,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl InputTap {
    /// Start listening for global raw input events on `$DISPLAY`.
    /// Returns the tap handle (drop to stop) and the event receiver.
    pub fn start() -> Result<(Self, mpsc::Receiver<TapEvent>), String> {
        Self::start_with_guard(AgentInputGuard::new())
    }

    /// Start listening with a shared [`AgentInputGuard`] so Freefall's own XTEST
    /// injections are tagged with `EVENT_TAG` and ignored by the takeover arbiter.
    pub fn start_with_guard(guard: AgentInputGuard) -> Result<(Self, mpsc::Receiver<TapEvent>), String> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| format!("input tap: cannot open X display: {e}"))?;
        let root = conn.setup().roots.get(screen).ok_or("input tap: no such screen")?.root;

        // Verify XInput2 >= 2.0 is available.
        let ver = conn
            .xinput_xi_query_version(2, 0)
            .map_err(|e| format!("input tap: XInput2 unavailable: {e}"))?
            .reply()
            .map_err(|e| format!("input tap: XInput2 version query failed: {e}"))?;
        if ver.major_version < 2 {
            return Err(format!("input tap: XInput2 required, server has {}.{}", ver.major_version, ver.minor_version));
        }

        // Select raw events on the root window for all master devices (no grab).
        let mask = XIEventMask::RAW_KEY_PRESS
            | XIEventMask::RAW_KEY_RELEASE
            | XIEventMask::RAW_BUTTON_PRESS
            | XIEventMask::RAW_BUTTON_RELEASE
            | XIEventMask::RAW_MOTION;
        let event_mask = [XiEventMask { deviceid: u16::from(Device::ALL_MASTER), mask: vec![mask] }];
        conn.xinput_xi_select_events(root, &event_mask)
            .map_err(|e| format!("input tap: xi_select_events failed: {e}"))?
            .check()
            .map_err(|e| format!("input tap: xi_select_events rejected: {e}"))?;

        // Tiny unmapped InputOnly window used solely to wake wait_for_event() on Drop.
        let wake_win = conn.generate_id().map_err(|e| format!("input tap: generate_id: {e}"))?;
        conn.create_window(
            0,
            wake_win,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )
        .map_err(|e| format!("input tap: create wake window: {e}"))?
        .check()
        .map_err(|e| format!("input tap: create wake window: {e}"))?;
        let wake_atom = conn
            .intern_atom(false, b"_FREEFALL_TAP_STOP")
            .map_err(|e| format!("input tap: intern atom: {e}"))?
            .reply()
            .map_err(|e| format!("input tap: intern atom: {e}"))?
            .atom;
        conn.flush().map_err(|e| format!("input tap: flush: {e}"))?;

        let conn = Arc::new(conn);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();

        let t_conn = Arc::clone(&conn);
        let t_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("freefall-input-tap".into())
            .spawn(move || run_loop(&t_conn, root, wake_win, &t_stop, &guard, &tx))
            .map_err(|e| format!("input tap: spawn thread: {e}"))?;

        Ok((InputTap { conn, wake_win, wake_atom, stop, thread: Some(thread) }, rx))
    }

    /// Stop the background thread explicitly (also happens automatically on [`Drop`]).
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let msg = ClientMessageEvent {
            response_type: x11rb::protocol::xproto::CLIENT_MESSAGE_EVENT,
            format: 32,
            sequence: 0,
            window: self.wake_win,
            type_: self.wake_atom,
            data: ClientMessageData::from([0u32; 5]),
        };
        let _ = self.conn.send_event(false, self.wake_win, EventMask::NO_EVENT, msg);
        let _ = self.conn.flush();
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        let _ = self.conn.destroy_window(self.wake_win);
        let _ = self.conn.flush();
    }
}

impl Drop for InputTap {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_loop(
    conn: &RustConnection,
    root: u32,
    wake_win: u32,
    stop: &AtomicBool,
    guard: &AgentInputGuard,
    tx: &mpsc::Sender<TapEvent>,
) {
    let start = Instant::now();
    let mut keymap = load_keymap(conn);
    let mut state = TapState::new();

    while !stop.load(Ordering::SeqCst) {
        let ev = match conn.wait_for_event() {
            Ok(ev) => ev,
            Err(_) => break,
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let t = start.elapsed().as_secs_f64();
        let tap_ev = match ev {
            Event::ClientMessage(m) if m.window == wake_win => break,
            Event::MappingNotify(_) => {
                keymap = load_keymap(conn);
                None
            }
            Event::XinputRawKeyPress(e) => {
                let sym = keymap.keysym(e.detail, state.modifiers().shift);
                Some(state.on_key(e.detail, sym, true, t))
            }
            Event::XinputRawKeyRelease(e) => {
                let sym = keymap.keysym(e.detail, state.modifiers().shift);
                Some(state.on_key(e.detail, sym, false, t))
            }
            Event::XinputRawButtonPress(e) => {
                let pos = query_pointer_pos(conn, root);
                state.on_button(e.detail, true, pos, t)
            }
            Event::XinputRawButtonRelease(e) => {
                let pos = query_pointer_pos(conn, root);
                state.on_button(e.detail, false, pos, t)
            }
            Event::XinputRawMotion(e) => {
                let (dx, dy) = extract_motion_deltas(&e.valuator_mask, &e.axisvalues_raw);
                let pos = query_pointer_pos(conn, root);
                Some(state.on_motion(dx, dy, pos, t))
            }
            _ => None,
        };
        if let Some(mut ev) = tap_ev {
            if !ev.is_escape_down() && guard.is_active() {
                ev.agent_generated = true;
            }
            if tx.send(ev).is_err() {
                break;
            }
        }
    }
    // Keep xinput import used even if variants change.
    let _ = xinput::X11_EXTENSION_NAME;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_resolves_shifted_and_unshifted_keysyms() {
        // min_keycode=8, 2 keysyms per keycode: keycode 8 -> (0, 0), keycode 9 -> (XK_ESCAPE, 0), keycode 10 -> ('a', 'A')
        let km = KeyMap::new(8, 2, vec![0, 0, XK_ESCAPE, 0, 'a' as u32, 'A' as u32]);
        assert_eq!(km.keysym(9, false), XK_ESCAPE);
        assert_eq!(km.keysym(9, true), XK_ESCAPE, "falls back to col 0 when shifted is NoSymbol");
        assert_eq!(km.keysym(10, false), 'a' as u32);
        assert_eq!(km.keysym(10, true), 'A' as u32);
        assert_eq!(km.keysym(7, false), 0);
        assert_eq!(km.keysym(999, false), 0);
    }

    #[test]
    fn motion_deltas_decode_fp3232_and_valuator_mask() {
        let half = Fp3232 { integral: 1, frac: 1 << 31 }; // 1.5
        let neg = Fp3232 { integral: -2, frac: 0 };
        assert!((fp3232_to_f64(half) - 1.5).abs() < 1e-9);
        assert_eq!(extract_motion_deltas(&[0b11], &[half, neg]), (1.5, -2.0));
        assert_eq!(extract_motion_deltas(&[0b10], &[neg]), (0.0, -2.0));
        assert_eq!(extract_motion_deltas(&[0b01], &[half]), (1.5, 0.0));
        assert_eq!(extract_motion_deltas(&[], &[]), (0.0, 0.0));
    }

    #[test]
    fn state_tracks_modifiers_escape_drag_and_scroll() {
        let mut s = TapState::new();

        // Modifier press/release
        let shift_down = s.on_key(50, XK_SHIFT_L, true, 0.1);
        assert_eq!(shift_down.kind, TapEventKind::ModifierChanged { keycode: 50, keysym: XK_SHIFT_L, pressed: true });
        assert!(shift_down.modifiers.shift);
        assert_eq!(shift_down.to_user_event().kind, UserEventKind::FlagsChanged);

        // Escape press
        let esc = s.on_key(9, XK_ESCAPE, true, 0.2);
        assert!(esc.is_escape_down());
        assert_eq!(esc.to_user_event().kind, UserEventKind::KeyDown { escape: true });

        // Normal key up
        let ku = s.on_key(9, XK_ESCAPE, false, 0.25);
        assert!(!ku.is_escape_down());
        assert_eq!(ku.to_user_event().kind, UserEventKind::KeyUp);

        // Mouse move (no button held) -> MouseMove
        let mv = s.on_motion(3.0, -1.0, Some((100.0, 200.0)), 0.3);
        assert_eq!(mv.kind, TapEventKind::MouseMove { dx: 3.0, dy: -1.0 });
        assert_eq!(mv.to_user_event(), UserEvent::new(UserEventKind::MouseMove, 0, 0.3).with_pos(100.0, 200.0));

        // Button 1 down -> MouseDown, then motion -> MouseDrag, then up -> MouseUp
        let bd = s.on_button(1, true, Some((100.0, 200.0)), 0.4).unwrap();
        assert_eq!(bd.kind, TapEventKind::MouseDown { button: 1 });
        let drag = s.on_motion(5.0, 0.0, Some((105.0, 200.0)), 0.45);
        assert_eq!(drag.kind, TapEventKind::MouseDrag { dx: 5.0, dy: 0.0 });
        assert_eq!(drag.to_user_event().kind, UserEventKind::MouseDrag);
        let bu = s.on_button(1, false, Some((105.0, 200.0)), 0.5).unwrap();
        assert_eq!(bu.kind, TapEventKind::MouseUp { button: 1 });

        // Scroll button 4: press emits Scroll, release is ignored
        let sc = s.on_button(4, true, Some((105.0, 200.0)), 0.6).unwrap();
        assert_eq!(sc.kind, TapEventKind::Scroll { button: 4 });
        assert_eq!(sc.to_user_event().kind, UserEventKind::Scroll);
        assert!(s.on_button(4, false, Some((105.0, 200.0)), 0.61).is_none());
    }

    #[test]
    fn agent_guard_tags_non_escape_events_only() {
        let g = AgentInputGuard::new();
        assert!(!g.is_active());
        {
            let _posting = g.begin_with_grace(0);
            assert!(g.is_active());
        }
        let mut mv = TapState::new().on_motion(1.0, 1.0, Some((10.0, 20.0)), 1.0);
        mv.agent_generated = true;
        assert!(mv.to_user_event().is_ours());

        // Escape must never be suppressed even if flagged.
        let mut esc = TapState::new().on_key(9, XK_ESCAPE, true, 1.1);
        esc.agent_generated = true;
        assert!(!esc.to_user_event().is_ours());
    }
}
