//! Client-side safety: Esc twice stops everything, user input interrupts the
//! agent, pointer tolerance, stale-target history, the session mode gates every
//! command, and confirmations default to deny. Mirrors `Safety.swift`.

use crate::frame_gate::{COLS as LUMA_COLS, ROWS as LUMA_ROWS};
use crate::protocol::Mode;

/// Tag put on every input event the agent posts, so the monitor can tell agent
/// input from the user's. Same value as the Python core and the Swift client.
pub const EVENT_TAG: i64 = 0x05C7_D1FE;

/// Guide mode refusal message (mirrors `Executor.guideRefusal`).
pub const GUIDE_REFUSAL: &str = "guide_mode: Guide never acts; point, circle or say instead";

#[derive(Debug, Clone, Default)]
pub struct KillSwitch {
    window_s: f64,
    last_escape: Option<f64>,
    reason: Option<String>,
}

impl KillSwitch {
    pub fn new() -> Self {
        KillSwitch { window_s: 1.0, last_escape: None, reason: None }
    }
    pub fn stopped(&self) -> bool {
        self.reason.is_some()
    }
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
    /// Returns true when this Esc is the second within the window.
    pub fn on_escape(&mut self, t: f64) -> bool {
        if let Some(last) = self.last_escape
            && t - last >= 0.0
            && t - last <= self.window_s
        {
            self.trigger("Esc pressed twice");
            self.last_escape = None;
            return true;
        }
        self.last_escape = Some(t);
        false
    }
    pub fn trigger(&mut self, why: &str) {
        if self.reason.is_none() {
            self.reason = Some(why.to_string());
        }
    }
    pub fn reset(&mut self) {
        self.reason = None;
        self.last_escape = None;
    }
}

/// How much pointer motion counts as user takeover (Settings > Safety).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointerTolerance {
    Sensitive,
    #[default]
    Standard,
    Assistive,
}

impl PointerTolerance {
    pub fn as_str(self) -> &'static str {
        match self {
            PointerTolerance::Sensitive => "sensitive",
            PointerTolerance::Standard => "standard",
            PointerTolerance::Assistive => "assistive",
        }
    }
    pub fn parse(s: &str) -> Option<PointerTolerance> {
        match s {
            "sensitive" => Some(PointerTolerance::Sensitive),
            "standard" => Some(PointerTolerance::Standard),
            "assistive" => Some(PointerTolerance::Assistive),
            _ => None,
        }
    }
    pub fn move_threshold(self) -> usize {
        if self == PointerTolerance::Sensitive { 2 } else { 3 }
    }
    pub fn move_window(self) -> f64 {
        if self == PointerTolerance::Assistive { 0.5 } else { 0.25 }
    }
    pub fn min_travel(self) -> f64 {
        if self == PointerTolerance::Assistive { 48.0 } else { 0.0 }
    }
    pub fn title(self) -> &'static str {
        match self {
            PointerTolerance::Sensitive => "Sensitive",
            PointerTolerance::Standard => "Standard",
            PointerTolerance::Assistive => "Assistive",
        }
    }
    pub fn note(self) -> &'static str {
        match self {
            PointerTolerance::Sensitive => "The smallest pointer move stops a task.",
            PointerTolerance::Standard => "A short pointer move stops a task.",
            PointerTolerance::Assistive => {
                "For gamepad, head and other assistive pointers: drift is ignored, a deliberate move still stops a task."
            }
        }
    }
    /// Background mode always uses Standard; Drive and DryRun use the chosen tolerance.
    pub fn effective(self, mode: Mode) -> PointerTolerance {
        if mode == Mode::Background { PointerTolerance::Standard } else { self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserEventKind {
    KeyDown { escape: bool },
    KeyUp,
    FlagsChanged,
    MouseDown,
    MouseUp,
    MouseMove,
    MouseDrag,
    Scroll,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UserEvent {
    pub kind: UserEventKind,
    /// The tag the OS reports for the event (`EVENT_TAG` for agent input).
    pub tag: i64,
    pub t: f64,
    /// Pointer location in global points when known (used for Assistive travel check).
    pub x: Option<f64>,
    pub y: Option<f64>,
}

impl UserEvent {
    pub fn new(kind: UserEventKind, tag: i64, t: f64) -> Self {
        UserEvent { kind, tag, t, x: None, y: None }
    }
    pub fn with_pos(mut self, x: f64, y: f64) -> Self {
        self.x = Some(x);
        self.y = Some(y);
        self
    }
    pub fn is_ours(&self) -> bool {
        self.tag == EVENT_TAG
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Ignore,
    /// The user took over: NACK pending commands, release held input.
    Interrupt,
    /// Esc twice: stop everything, end Live, release everything.
    KillAll,
}

#[derive(Debug, Clone)]
pub struct InputArbiter {
    pub kill: KillSwitch,
    pub move_threshold: usize,
    pub move_window: f64,
    pub min_travel: f64,
    moves: Vec<(f64, Option<f64>, Option<f64>)>,
    last_user_input: Option<f64>,
}

impl Default for InputArbiter {
    fn default() -> Self {
        Self::new()
    }
}

impl InputArbiter {
    pub fn new() -> Self {
        Self::with_tolerance(PointerTolerance::Standard)
    }
    pub fn with_tolerance(t: PointerTolerance) -> Self {
        let mut a = InputArbiter {
            kill: KillSwitch::new(),
            move_threshold: t.move_threshold(),
            move_window: t.move_window(),
            min_travel: t.min_travel(),
            moves: Vec::new(),
            last_user_input: None,
        };
        a.apply(t);
        a
    }
    pub fn apply(&mut self, t: PointerTolerance) {
        self.move_threshold = t.move_threshold();
        self.move_window = t.move_window();
        self.min_travel = t.min_travel();
        self.moves.clear();
    }
    pub fn last_user_input(&self) -> Option<f64> {
        self.last_user_input
    }
    pub fn idle_for(&self, now: f64) -> f64 {
        self.last_user_input.map(|t| now - t).unwrap_or(f64::INFINITY)
    }
    pub fn observe(&mut self, e: UserEvent, agent_busy: bool) -> Decision {
        if e.is_ours() {
            return Decision::Ignore;
        }
        self.last_user_input = Some(e.t);
        if let UserEventKind::KeyDown { escape: true } = e.kind {
            if self.kill.on_escape(e.t) {
                return Decision::KillAll;
            }
            return if agent_busy { Decision::Interrupt } else { Decision::Ignore };
        }
        if !agent_busy {
            return Decision::Ignore;
        }
        match e.kind {
            UserEventKind::KeyDown { .. }
            | UserEventKind::FlagsChanged
            | UserEventKind::MouseDown
            | UserEventKind::MouseDrag
            | UserEventKind::Scroll => Decision::Interrupt,
            UserEventKind::MouseMove => {
                self.moves.retain(|(t, _, _)| e.t - t <= self.move_window);
                self.moves.push((e.t, e.x, e.y));
                if self.moves.len() < self.move_threshold {
                    return Decision::Ignore;
                }
                if self.min_travel > 0.0
                    && let Some((_, Some(ax), Some(ay))) = self.moves.first()
                    && let (Some(bx), Some(by)) = (e.x, e.y)
                {
                    return if (bx - ax).hypot(by - ay) >= self.min_travel {
                        Decision::Interrupt
                    } else {
                        Decision::Ignore
                    };
                }
                Decision::Interrupt
            }
            UserEventKind::KeyUp | UserEventKind::MouseUp => Decision::Ignore,
        }
    }
}

/// Stale-target check (mirrors Swift `FrameHistory`): drop a command whose frame
/// is older than `stale_ms` when a later frame's `changed_rect` touches the target.
#[derive(Debug, Clone)]
pub struct FrameHistory {
    pub stale_ms: f64,
    pub capacity: usize,
    entries: Vec<FrameHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrameHistoryEntry {
    pub seq: u32,
    pub ts: f64,
    /// `None` = unknown change (assume changed), `Some([])` = heartbeat (unchanged),
    /// `Some([x, y, w, h])` = changed rect in frame pixels.
    pub changed_rect: Option<Vec<i64>>,
    /// Frame dimensions `[width, height]` when a luma grid was recorded.
    pub frame_size: Option<[u32; 2]>,
    /// Optional 256 x 160 luma sample grid for local target-patch staleness checks.
    pub luma_grid: Option<Vec<u8>>,
}

/// Keep luma grids only for the most recent entries to cap memory (< 700 KB).
const KEEP_LUMA_GRIDS: usize = 16;
/// Minimum per-cell luma difference to count a target-patch cell as changed.
const PATCH_LUMA_DIFF: i32 = 12;

impl Default for FrameHistory {
    fn default() -> Self {
        Self::new(1500.0, 64)
    }
}

impl FrameHistory {
    pub fn new(stale_ms: f64, capacity: usize) -> Self {
        FrameHistory { stale_ms, capacity, entries: Vec::new() }
    }
    pub fn record(&mut self, seq: u32, ts: f64, changed_rect: Option<Vec<i64>>) {
        self.record_with_grid(seq, ts, changed_rect, None, None);
    }
    pub fn record_with_grid(
        &mut self,
        seq: u32,
        ts: f64,
        changed_rect: Option<Vec<i64>>,
        frame_size: Option<[u32; 2]>,
        luma_grid: Option<Vec<u8>>,
    ) {
        let grid = luma_grid.filter(|g| g.len() == LUMA_COLS * LUMA_ROWS);
        self.entries.push(FrameHistoryEntry {
            seq,
            ts,
            changed_rect,
            frame_size: grid.as_ref().and(frame_size),
            luma_grid: grid,
        });
        if self.entries.len() > self.capacity {
            let excess = self.entries.len() - self.capacity;
            self.entries.drain(0..excess);
        }
        if self.entries.len() > KEEP_LUMA_GRIDS {
            let prune_end = self.entries.len() - KEEP_LUMA_GRIDS;
            for e in &mut self.entries[..prune_end] {
                e.luma_grid = None;
            }
        }
    }
    pub fn latest(&self) -> Option<&FrameHistoryEntry> {
        self.entries.last()
    }
    pub fn is_stale(&self, seq: Option<u32>, now: f64, point: Option<(i64, i64)>, radius: i64) -> bool {
        let Some(seq) = seq else { return false };
        let Some(base) = self.entries.iter().find(|e| e.seq == seq) else { return false };
        if (now - base.ts) * 1000.0 <= self.stale_ms {
            return false;
        }
        let later: Vec<&FrameHistoryEntry> = self.entries.iter().filter(|e| e.seq > seq).collect();
        if later.is_empty() {
            return false;
        }
        let Some((px, py)) = point else { return true };

        // Prefer comparing the actual luma grid around `(px, py)` between `base`
        // and the latest frame: a single global `changed_rect` bounding box
        // spans across unrelated animations (system clock, overlay orb, timers)
        // and falsely marks untouched targets stale.
        if let (Some(base_grid), Some([bw, bh])) = (base.luma_grid.as_deref(), base.frame_size)
            && let Some(latest) = later.last()
            && let (Some(latest_grid), Some([lw, lh])) =
                (latest.luma_grid.as_deref(), latest.frame_size)
        {
            if bw != lw || bh != lh || bw == 0 || bh == 0 {
                return true;
            }
            return patch_changed(base_grid, latest_grid, bw, bh, px, py, radius);
        }

        for e in later {
            let Some(r) = &e.changed_rect else { return true };
            if r.is_empty() {
                continue; // heartbeat: nothing changed
            }
            if r.len() != 4 {
                return true;
            }
            let hit = px + radius >= r[0]
                && px - radius <= r[0] + r[2]
                && py + radius >= r[1]
                && py - radius <= r[1] + r[3];
            if hit {
                return true;
            }
        }
        false
    }
}

/// True when the local luma patch around `(px, py)` (within `radius` px)
/// materially changed between `base` and `latest`.
fn patch_changed(
    base: &[u8],
    latest: &[u8],
    width: u32,
    height: u32,
    px: i64,
    py: i64,
    radius: i64,
) -> bool {
    let w = width as f64;
    let h = height as f64;
    let x0 = (px - radius).clamp(0, width as i64 - 1) as f64;
    let x1 = (px + radius).clamp(0, width as i64 - 1) as f64;
    let y0 = (py - radius).clamp(0, height as i64 - 1) as f64;
    let y1 = (py + radius).clamp(0, height as i64 - 1) as f64;

    let c0 = ((x0 / w) * LUMA_COLS as f64).floor().clamp(0.0, (LUMA_COLS - 1) as f64) as usize;
    let c1 = ((x1 / w) * LUMA_COLS as f64).floor().clamp(0.0, (LUMA_COLS - 1) as f64) as usize;
    let r0 = ((y0 / h) * LUMA_ROWS as f64).floor().clamp(0.0, (LUMA_ROWS - 1) as f64) as usize;
    let r1 = ((y1 / h) * LUMA_ROWS as f64).floor().clamp(0.0, (LUMA_ROWS - 1) as f64) as usize;

    let mut total = 0usize;
    let mut changed = 0usize;
    for r in r0..=r1 {
        let row = r * LUMA_COLS;
        for c in c0..=c1 {
            total += 1;
            if (base[row + c] as i32 - latest[row + c] as i32).abs() > PATCH_LUMA_DIFF {
                changed += 1;
            }
        }
    }
    changed >= 3 && changed * 20 >= total
}

/// What a client without UI answers to `confirm.request`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmPolicy {
    #[default]
    Deny,
    Approve,
}

/// Whether user input interrupts commands in `mode` (when not overridden).
/// Drive and DryRun interrupt; Background and Guide do not.
pub fn interrupts_on_input(mode: Mode, override_opt: Option<bool>) -> bool {
    override_opt.unwrap_or(!matches!(mode, Mode::Background | Mode::Guide))
}

/// May a command with `cmd_mode` run in a session in `session_mode`?
/// `bound` is kept for API compatibility; Background mode is allowed on both
/// whole screen and Private mode (mirrors Swift `Executor`).
pub fn check_mode(session_mode: Mode, cmd_mode: Option<Mode>, drive_consent: bool, _bound: bool) -> Result<(), String> {
    if let Some(m) = cmd_mode
        && m != session_mode
        && m != Mode::DryRun
    {
        return Err(format!("bad_command: mode {} in a {} session", m.as_str(), session_mode.as_str()));
    }
    match session_mode {
        Mode::DryRun | Mode::Background | Mode::Guide => Ok(()),
        Mode::Drive if !drive_consent => Err("bad_command: drive needs consent".into()),
        Mode::Drive => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(escape: bool, t: f64) -> UserEvent {
        UserEvent::new(UserEventKind::KeyDown { escape }, 0, t)
    }

    #[test]
    fn escape_twice_within_a_second_kills() {
        let mut a = InputArbiter::new();
        assert_eq!(a.observe(key(true, 0.0), false), Decision::Ignore);
        assert_eq!(a.observe(key(true, 1.5), false), Decision::Ignore); // too slow: starts again
        assert_eq!(a.observe(key(true, 2.2), true), Decision::KillAll);
        assert!(a.kill.stopped());
    }

    #[test]
    fn agent_input_is_ignored_and_user_input_interrupts() {
        let mut a = InputArbiter::new();
        let ours = UserEvent::new(UserEventKind::MouseDown, EVENT_TAG, 0.0);
        assert_eq!(a.observe(ours, true), Decision::Ignore);
        assert_eq!(a.observe(UserEvent::new(UserEventKind::MouseDown, 0, 0.1), true), Decision::Interrupt);
        assert_eq!(a.observe(UserEvent::new(UserEventKind::FlagsChanged, 0, 0.15), true), Decision::Interrupt);
        assert_eq!(a.observe(UserEvent::new(UserEventKind::MouseDrag, 0, 0.18), true), Decision::Interrupt);
        assert_eq!(a.observe(key(false, 0.2), false), Decision::Ignore);
        let mv = |t| UserEvent::new(UserEventKind::MouseMove, 0, t);
        assert_eq!(a.observe(mv(1.0), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.1), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.2), true), Decision::Interrupt);
    }

    #[test]
    fn pointer_tolerances_sensitive_and_assistive() {
        // Sensitive: 2 moves in 0.25s
        let mut s = InputArbiter::with_tolerance(PointerTolerance::Sensitive);
        assert_eq!(s.observe(UserEvent::new(UserEventKind::MouseMove, 0, 1.0), true), Decision::Ignore);
        assert_eq!(s.observe(UserEvent::new(UserEventKind::MouseMove, 0, 1.1), true), Decision::Interrupt);

        // Assistive: 3 moves in 0.5s AND >= 48pt travel
        let mut a = InputArbiter::with_tolerance(PointerTolerance::Assistive);
        let mv = |t, x, y| UserEvent::new(UserEventKind::MouseMove, 0, t).with_pos(x, y);
        // Jitter in place: does not interrupt
        assert_eq!(a.observe(mv(1.0, 100.0, 100.0), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.1, 104.0, 102.0), true), Decision::Ignore);
        assert_eq!(a.observe(mv(1.2, 102.0, 103.0), true), Decision::Ignore);
        // Deliberate move >= 48pt: interrupts
        assert_eq!(a.observe(mv(1.3, 160.0, 100.0), true), Decision::Interrupt);

        // Background keeps Standard
        assert_eq!(PointerTolerance::Assistive.effective(Mode::Background), PointerTolerance::Standard);
        assert_eq!(PointerTolerance::Assistive.effective(Mode::Drive), PointerTolerance::Assistive);
    }

    #[test]
    fn frame_history_stale_and_heartbeats() {
        let mut h = FrameHistory::default();
        h.record(1, 0.0, Some(vec![0, 0, 1280, 800]));
        h.record(2, 1.0, Some(vec![])); // heartbeat
        // Even after 2 seconds, only a heartbeat followed -> not stale
        assert!(!h.is_stale(Some(1), 2.0, Some((640, 400)), 48));
        // Change far away from (640, 400) -> not stale
        h.record(3, 2.0, Some(vec![0, 0, 50, 50]));
        assert!(!h.is_stale(Some(1), 2.1, Some((640, 400)), 48));
        // Change touching (640, 400) within radius 48 -> stale
        h.record(4, 2.2, Some(vec![600, 380, 20, 20]));
        assert!(h.is_stale(Some(1), 2.3, Some((640, 400)), 48));
        // Within stale_ms -> not stale
        assert!(!h.is_stale(Some(1), 1.0, Some((640, 400)), 48));
    }

    #[test]
    fn frame_history_luma_patch_ignores_unrelated_corner_changes() {
        let mut h = FrameHistory::default();
        let base = vec![100u8; LUMA_COLS * LUMA_ROWS];
        h.record_with_grid(1, 0.0, Some(vec![0, 0, 1280, 720]), Some([1280, 720]), Some(base.clone()));

        // Mutate top-right clock (c=250, r=2) and bottom-left buddy (c=30, r=140):
        // global bounding box covers (170, 433), yet the pixels at (170, 433) never moved.
        let mut next = base.clone();
        for c in 248..255 {
            next[2 * LUMA_COLS + c] = 220;
        }
        for c in 25..35 {
            next[140 * LUMA_COLS + c] = 220;
        }
        h.record_with_grid(2, 2.0, Some(vec![125, 0, 1150, 640]), Some([1280, 720]), Some(next.clone()));
        assert!(!h.is_stale(Some(1), 2.5, Some((170, 433)), 48));

        // Now actually change pixels right on (170, 433) -> must be detected as stale!
        let tc = ((170.0 / 1280.0) * LUMA_COLS as f64) as usize;
        let tr = ((433.0 / 720.0) * LUMA_ROWS as f64) as usize;
        for r in tr.saturating_sub(3)..=(tr + 3).min(LUMA_ROWS - 1) {
            for c in tc.saturating_sub(3)..=(tc + 3).min(LUMA_COLS - 1) {
                next[r * LUMA_COLS + c] = 240;
            }
        }
        h.record_with_grid(3, 2.6, Some(vec![125, 0, 1150, 640]), Some([1280, 720]), Some(next));
        assert!(h.is_stale(Some(1), 2.8, Some((170, 433)), 48));
    }

    #[test]
    fn modes_gate_commands() {
        assert!(check_mode(Mode::DryRun, Some(Mode::DryRun), false, false).is_ok());
        assert!(check_mode(Mode::DryRun, Some(Mode::Drive), true, true).is_err());
        assert!(check_mode(Mode::Background, None, false, false).is_ok());
        assert!(check_mode(Mode::Guide, None, false, false).is_ok());
        assert!(check_mode(Mode::Drive, None, false, true).is_err());
        assert!(check_mode(Mode::Drive, None, true, false).is_ok());
        assert_eq!(ConfirmPolicy::default(), ConfirmPolicy::Deny);
    }
}
