//! Global push-to-talk hotkey (`Control+Space`) on X11 via `XGrabKey` on the
//! root window.
//!
//! Grabs all NumLock / CapsLock modifier combinations, enables XKB detectable
//! autorepeat (with a fallback duplicate-timestamp filter), emits
//! [`HotkeyEvent::Pressed`] and [`HotkeyEvent::Released`] on an
//! `std::sync::mpsc::Receiver`, and ungrabs cleanly on [`Drop`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};

use x11rb::connection::Connection;
use x11rb::protocol::xkb::{ConnectionExt as _, PerClientFlag, ID};
use x11rb::protocol::xproto::{
    ClientMessageData, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode, ModMask,
    WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

/// X11 keysym for Space (`XK_space`).
pub const XK_SPACE: u32 = 0x0020;

/// Push-to-talk hotkey state transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed,
    Released,
}

/// Expand `base` modifiers with every combination of CapsLock (`LOCK`) and
/// NumLock (`M2`) so the grab fires regardless of lock key state.
pub fn lock_modifier_variants(base: ModMask) -> [ModMask; 4] {
    [base, base | ModMask::LOCK, base | ModMask::M2, base | ModMask::LOCK | ModMask::M2]
}

/// Pure autorepeat filter for press/release transitions.
#[derive(Debug, Default)]
pub struct HotkeyFilter {
    pressed: bool,
}

impl HotkeyFilter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed
    }

    pub fn on_press(&mut self) -> Option<HotkeyEvent> {
        if self.pressed {
            return None; // autorepeat while held
        }
        self.pressed = true;
        Some(HotkeyEvent::Pressed)
    }

    pub fn on_release(&mut self) -> Option<HotkeyEvent> {
        if !self.pressed {
            return None;
        }
        self.pressed = false;
        Some(HotkeyEvent::Released)
    }
}

/// Find the X11 keycode(s) mapped to `target_keysym`.
pub fn keycodes_for_keysym(min_keycode: u8, keysyms_per_keycode: usize, keysyms: &[u32], target_keysym: u32) -> Vec<u8> {
    let step = keysyms_per_keycode.max(1);
    let mut out = Vec::new();
    for (idx, chunk) in keysyms.chunks(step).enumerate() {
        if chunk.first().copied() == Some(target_keysym)
            && let Some(kc) = min_keycode.checked_add(idx as u8)
        {
            out.push(kc);
        }
    }
    out
}

/// Global `Control+Space` hotkey grab. Ungrabs and joins its background thread
/// on [`Drop`].
pub struct HotkeyGrab {
    conn: Arc<RustConnection>,
    root: u32,
    grabbed: Vec<(u8, ModMask)>,
    wake_win: u32,
    wake_atom: u32,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HotkeyGrab {
    /// Grab `Control+Space` on `$DISPLAY`'s root window.
    pub fn start_ctrl_space() -> Result<(Self, mpsc::Receiver<HotkeyEvent>), String> {
        Self::start(ModMask::CONTROL, XK_SPACE)
    }

    /// Grab `modifiers + keysym` on `$DISPLAY`'s root window (plus CapsLock /
    /// NumLock variants).
    pub fn start(modifiers: ModMask, keysym: u32) -> Result<(Self, mpsc::Receiver<HotkeyEvent>), String> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| format!("hotkey: cannot open X display: {e}"))?;
        let root = conn.setup().roots.get(screen).ok_or("hotkey: no such screen")?.root;

        // Enable XKB detectable autorepeat so holding the key does not emit
        // synthetic KeyRelease events between KeyPress repeats.
        let detectable = conn
            .xkb_use_extension(1, 0)
            .ok()
            .and_then(|c| c.reply().ok())
            .filter(|r| r.supported)
            .and_then(|_| {
                let flag = PerClientFlag::DETECTABLE_AUTO_REPEAT;
                let none = x11rb::protocol::xkb::BoolCtrl::from(0u32);
                conn.xkb_per_client_flags(u16::from(ID::USE_CORE_KBD), flag, flag, none, none, none)
                    .ok()?
                    .reply()
                    .ok()
            })
            .is_some_and(|r| r.value.contains(PerClientFlag::DETECTABLE_AUTO_REPEAT));

        let setup = conn.setup();
        let min_kc = setup.min_keycode;
        let count = setup.max_keycode.saturating_sub(min_kc).saturating_add(1);
        let map = conn
            .get_keyboard_mapping(min_kc, count)
            .map_err(|e| format!("hotkey: get_keyboard_mapping: {e}"))?
            .reply()
            .map_err(|e| format!("hotkey: get_keyboard_mapping: {e}"))?;
        let keycodes = keycodes_for_keysym(min_kc, map.keysyms_per_keycode as usize, &map.keysyms, keysym);
        if keycodes.is_empty() {
            return Err(format!("hotkey: no keycode mapped to keysym {keysym:#x}"));
        }

        let variants = lock_modifier_variants(modifiers);
        let mut grabbed = Vec::with_capacity(keycodes.len() * variants.len());
        for &kc in &keycodes {
            for &mods in &variants {
                if let Err(e) = conn
                    .grab_key(false, root, mods, kc, GrabMode::ASYNC, GrabMode::ASYNC)
                    .map_err(|e| format!("hotkey: grab_key: {e}"))
                    .and_then(|c| c.check().map_err(|e| format!("hotkey: grab_key rejected (already grabbed?): {e}")))
                {
                    for &(gkc, gmods) in &grabbed {
                        let _ = conn.ungrab_key(gkc, root, gmods);
                    }
                    let _ = conn.flush();
                    return Err(e);
                }
                grabbed.push((kc, mods));
            }
        }

        // Tiny unmapped InputOnly window used solely to wake wait_for_event() on Drop.
        let wake_win = conn.generate_id().map_err(|e| format!("hotkey: generate_id: {e}"))?;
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
        .map_err(|e| format!("hotkey: create wake window: {e}"))?
        .check()
        .map_err(|e| format!("hotkey: create wake window: {e}"))?;
        let wake_atom = conn
            .intern_atom(false, b"_FREEFALL_HOTKEY_STOP")
            .map_err(|e| format!("hotkey: intern atom: {e}"))?
            .reply()
            .map_err(|e| format!("hotkey: intern atom: {e}"))?
            .atom;
        conn.flush().map_err(|e| format!("hotkey: flush: {e}"))?;

        let conn = Arc::new(conn);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();

        let t_conn = Arc::clone(&conn);
        let t_stop = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("freefall-hotkey".into())
            .spawn(move || run_loop(&t_conn, wake_win, &keycodes, detectable, &t_stop, &tx))
            .map_err(|e| format!("hotkey: spawn thread: {e}"))?;

        Ok((HotkeyGrab { conn, root, grabbed, wake_win, wake_atom, stop, thread: Some(thread) }, rx))
    }

    /// Stop listening and ungrab the key explicitly (also happens on [`Drop`]).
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
        for &(kc, mods) in &self.grabbed {
            let _ = self.conn.ungrab_key(kc, self.root, mods);
        }
        self.grabbed.clear();
        let _ = self.conn.destroy_window(self.wake_win);
        let _ = self.conn.flush();
    }
}

impl Drop for HotkeyGrab {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_loop(
    conn: &RustConnection,
    wake_win: u32,
    keycodes: &[u8],
    detectable: bool,
    stop: &AtomicBool,
    tx: &mpsc::Sender<HotkeyEvent>,
) {
    let mut filter = HotkeyFilter::new();
    let mut pending: Option<Event> = None;

    while !stop.load(Ordering::SeqCst) {
        let ev = match pending.take() {
            Some(e) => e,
            None => match conn.wait_for_event() {
                Ok(e) => e,
                Err(_) => break,
            },
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        let out = match ev {
            Event::ClientMessage(m) if m.window == wake_win => break,
            Event::KeyPress(e) if keycodes.contains(&e.detail) => filter.on_press(),
            Event::KeyRelease(e) if keycodes.contains(&e.detail) => {
                // Fallback for X servers without XKB detectable autorepeat:
                // a synthetic KeyRelease is immediately followed by a KeyPress
                // with the exact same keycode and timestamp.
                if !detectable
                    && let Ok(Some(next)) = conn.poll_for_event()
                {
                    match next {
                        Event::KeyPress(kp) if kp.detail == e.detail && kp.time == e.time => continue,
                        other => pending = Some(other),
                    }
                }
                filter.on_release()
            }
            _ => None,
        };
        if let Some(h) = out
            && tx.send(h).is_err()
        {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_capslock_and_numlock_variants() {
        let v = lock_modifier_variants(ModMask::CONTROL);
        assert_eq!(v.len(), 4);
        assert_eq!(v[0], ModMask::CONTROL);
        assert_eq!(v[1], ModMask::CONTROL | ModMask::LOCK);
        assert_eq!(v[2], ModMask::CONTROL | ModMask::M2);
        assert_eq!(v[3], ModMask::CONTROL | ModMask::LOCK | ModMask::M2);
    }

    #[test]
    fn filter_suppresses_autorepeat_and_stray_releases() {
        let mut f = HotkeyFilter::new();
        assert_eq!(f.on_release(), None);
        assert_eq!(f.on_press(), Some(HotkeyEvent::Pressed));
        assert!(f.is_pressed());
        assert_eq!(f.on_press(), None, "autorepeat press ignored");
        assert_eq!(f.on_press(), None, "second autorepeat press ignored");
        assert_eq!(f.on_release(), Some(HotkeyEvent::Released));
        assert!(!f.is_pressed());
        assert_eq!(f.on_release(), None, "duplicate release ignored");
    }

    #[test]
    fn finds_space_keycodes_in_mapping() {
        let map = vec![0, 0, XK_SPACE, 0, 'a' as u32, 'A' as u32];
        assert_eq!(keycodes_for_keysym(64, 2, &map, XK_SPACE), vec![65]);
        assert!(keycodes_for_keysym(64, 2, &map, 0xffff).is_empty());
    }
}
