//! Top-level windows as the X server and the window manager describe them,
//! turned into the core's `WindowInfo`. Pure: the X11 backend reads the
//! properties ([`WindowProps`]) and hands them here, so the rules are tested
//! on any OS.
//!
//! - The owning process is the one the X server knows (X-Resource client
//!   pid) whenever the server can tell; `_NET_WM_PID` (which a client sets
//!   itself, and could fake) is used only when the server has no X-Resource
//!   extension at all.
//! - A window is on screen when it is viewable and not minimized
//!   (`_NET_WM_STATE_HIDDEN`). Windows on another workspace are unmapped by
//!   the window manager, so they are not viewable either.
//! - Freefall's own windows (this process, plus any window registered with
//!   [`OwnWindows`]) are never listed and never shown in a frame.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use freefall_client_core::privacy::{ProcessProbe, TargetBinding, WindowInfo};

/// What the X server's X-Resource extension says about a window's client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerPid {
    /// The server has no X-Resource extension: fall back to `_NET_WM_PID`.
    Unsupported,
    /// The server could not tell (a remote client): owner unknown.
    Unknown,
    Known(u32),
}

/// `_NET_WM_WINDOW_TYPE`, reduced to what matters here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowKind {
    #[default]
    Normal,
    Dialog,
    /// Desktop background or a panel/dock: never offered as an app to share.
    Desktop,
    Dock,
    /// Splash, utility, toolbar, menus and the like.
    Other,
}

/// Raw facts about one managed window, as read from the X server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WindowProps {
    /// The client window id (from `_NET_CLIENT_LIST_STACKING`).
    pub id: u32,
    /// The window's top-level ancestor (a child of the root: the WM frame,
    /// or the client itself when undecorated).
    pub top_level: u32,
    pub net_wm_pid: Option<u32>,
    pub server_pid: Option<ServerPid>,
    pub title: String,
    /// `WM_CLASS` instance and class.
    pub class: (String, String),
    /// Client area `[x, y, w, h]` in root coordinates.
    pub client_rect: [i32; 4],
    /// `_NET_FRAME_EXTENTS` left, right, top, bottom (decorations around the client).
    pub frame_extents: [u32; 4],
    /// `_GTK_FRAME_EXTENTS` left, right, top, bottom (CSD shadows inside the client).
    pub gtk_frame_extents: [u32; 4],
    pub viewable: bool,
    /// `_NET_WM_STATE_HIDDEN` (minimized).
    pub hidden: bool,
    pub kind: WindowKind,
}

impl WindowProps {
    /// The process that owns the window, if it can be trusted.
    pub fn pid(&self) -> Option<u32> {
        match self.server_pid {
            Some(ServerPid::Known(p)) => Some(p),
            Some(ServerPid::Unknown) => None,
            Some(ServerPid::Unsupported) | None => self.net_wm_pid,
        }
    }

    /// What the user sees of the window in global points: the client area
    /// plus WM decorations, minus client-side shadows.
    pub fn visible_rect(&self) -> [f64; 4] {
        let [x, y, w, h] = self.client_rect.map(i64::from);
        let [fl, fr, ft, fb] = self.frame_extents.map(i64::from);
        let [gl, gr, gt, gb] = self.gtk_frame_extents.map(i64::from);
        let rw = (w + fl + fr - gl - gr).max(0);
        let rh = (h + ft + fb - gt - gb).max(0);
        [(x - fl + gl) as f64, (y - ft + gt) as f64, rw as f64, rh as f64]
    }

    pub fn on_screen(&self) -> bool {
        self.viewable && !self.hidden
    }

    /// A name for the app: the `WM_CLASS` class, else the instance.
    pub fn app_name(&self) -> String {
        let (inst, class) = &self.class;
        if !class.trim().is_empty() { class.clone() } else { inst.clone() }
    }
}

/// One managed window with its owning app instance resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub props: WindowProps,
    pub pid: Option<u32>,
    /// pid plus /proc start time; None when the owner is unknown or gone.
    pub owner: Option<TargetBinding>,
    /// Visible rect in global points.
    pub rect: [f64; 4],
    pub on_screen: bool,
}

/// Resolve the owners of `props` (bottom-to-top stacking order is kept).
pub fn resolve(props: Vec<WindowProps>, probe: &dyn ProcessProbe) -> Vec<Window> {
    props
        .into_iter()
        .map(|p| {
            let pid = p.pid();
            let owner = pid.and_then(|pid| probe.start_time(pid).map(|start_time| TargetBinding { pid, start_time }));
            let (rect, on_screen) = (p.visible_rect(), p.on_screen());
            Window { props: p, pid, owner, rect, on_screen }
        })
        .collect()
}

/// Freefall's own windows: every window of this process, plus window ids the
/// app registers (overlay, popups, tray menus) in case a toolkit leaves
/// `_NET_WM_PID` unset. Cloneable handle; registration and the "Let the model
/// see Freefall" toggle are thread-safe.
#[derive(Debug, Clone)]
pub struct OwnWindows {
    pid: u32,
    ids: Arc<Mutex<HashSet<u32>>>,
    transparent_titles: Arc<Mutex<HashSet<String>>>,
    visible_to_capture: Arc<AtomicBool>,
}

impl Default for OwnWindows {
    fn default() -> Self {
        Self::for_pid(std::process::id())
    }
}

impl OwnWindows {
    /// This process's windows.
    pub fn new() -> Self {
        Self::default()
    }

    /// Windows of `pid` count as own (tests, or an app that runs the client
    /// in a helper process).
    pub fn for_pid(pid: u32) -> Self {
        OwnWindows {
            pid,
            ids: Arc::default(),
            transparent_titles: Arc::default(),
            visible_to_capture: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// "Let the model see Freefall": when true, full-screen capture does not
    /// black out Freefall's own windows. Private mode still never shares
    /// Freefall itself. Default: `false`.
    pub fn set_visible_to_capture(&self, visible: bool) {
        self.visible_to_capture.store(visible, Ordering::Relaxed);
    }

    /// Whether full-screen capture currently shows Freefall's own windows.
    pub fn visible_to_capture(&self) -> bool {
        self.visible_to_capture.load(Ordering::Relaxed)
    }

    /// Register an X window id (e.g. from winit's `XlibWindowHandle`).
    pub fn register(&self, window: u32) {
        self.ids.lock().unwrap_or_else(|e| e.into_inner()).insert(window);
    }

    pub fn unregister(&self, window: u32) {
        self.ids.lock().unwrap_or_else(|e| e.into_inner()).remove(&window);
    }

    pub fn registered(&self) -> Vec<u32> {
        self.ids.lock().unwrap_or_else(|e| e.into_inner()).iter().copied().collect()
    }

    pub fn contains(&self, window: u32, pid: Option<u32>) -> bool {
        pid == Some(self.pid) || self.ids.lock().unwrap_or_else(|e| e.into_inner()).contains(&window)
    }

    pub fn is_own(&self, w: &Window) -> bool {
        self.contains(w.props.id, w.pid) || self.contains(w.props.top_level, None)
    }

    /// Mark an own window title (such as the full-screen transparent click-through
    /// overlay) so full-screen capture does not black out its bounding rectangle.
    /// It still counts as `is_own` (excluded from `window_infos` and `shareable_apps`).
    pub fn add_transparent_title(&self, title: impl Into<String>) {
        self.transparent_titles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(title.into());
    }

    /// True if `w` is an own transparent overlay whose bounding box must not be
    /// painted black over the desktop during full-screen capture.
    pub fn is_transparent_overlay(&self, w: &Window) -> bool {
        self.is_own(w)
            && self
                .transparent_titles
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(w.props.title.as_str())
    }
}

/// The core's window list: every managed window with a known owner, except
/// Freefall's own, front to back (topmost first; `windows` is bottom to top,
/// as `_NET_CLIENT_LIST_STACKING` lists them).
pub fn window_infos(windows: &[Window], own: &OwnWindows) -> Vec<WindowInfo> {
    windows
        .iter()
        .rev()
        .filter(|w| !own.is_own(w))
        .filter_map(|w| w.owner.map(|owner| WindowInfo { owner, rect: w.rect, on_screen: w.on_screen }))
        .collect()
}

/// An app instance the user can share in Private mode.
#[derive(Debug, Clone, PartialEq)]
pub struct AppInfo {
    pub binding: TargetBinding,
    /// `WM_CLASS` class (e.g. "firefox", "org.gnome.TextEditor"), else the
    /// process name. This is what goes to the brain as `target_app`.
    pub name: String,
    /// Title of its topmost window, for the picker only.
    pub title: String,
    /// How many of its windows are on screen.
    pub windows_on_screen: usize,
}

/// App instances with at least one normal or dialog window, topmost first.
/// Freefall itself, desktops and docks are never offered.
pub fn shareable_apps(windows: &[Window], own: &OwnWindows, proc_name: &dyn Fn(u32) -> Option<String>) -> Vec<AppInfo> {
    let mut out: Vec<AppInfo> = Vec::new();
    for w in windows.iter().rev() {
        let Some(binding) = w.owner else { continue };
        if own.is_own(w) || !matches!(w.props.kind, WindowKind::Normal | WindowKind::Dialog) {
            continue;
        }
        if let Some(a) = out.iter_mut().find(|a| a.binding == binding) {
            a.windows_on_screen += w.on_screen as usize;
            continue;
        }
        let mut name = w.props.app_name();
        if name.trim().is_empty() {
            name = proc_name(binding.pid).unwrap_or_else(|| format!("pid {}", binding.pid));
        }
        out.push(AppInfo { binding, name, title: w.props.title.clone(), windows_on_screen: w.on_screen as usize });
    }
    out
}

/// Find an app by `WM_CLASS` class or instance (case-insensitive), else by
/// a unique prefix of it; a number is a pid. Ambiguity is an error.
pub fn find_app<'a>(apps: &'a [AppInfo], query: &str) -> Result<&'a AppInfo, String> {
    if let Ok(pid) = query.parse::<u32>() {
        return apps.iter().find(|a| a.binding.pid == pid).ok_or(format!("no shareable window of pid {pid}"));
    }
    let q = query.to_lowercase();
    let exact: Vec<_> = apps.iter().filter(|a| a.name.to_lowercase() == q).collect();
    let hits = if exact.is_empty() {
        apps.iter().filter(|a| a.name.to_lowercase().starts_with(&q) || a.name.to_lowercase().ends_with(&format!(".{q}"))).collect()
    } else {
        exact
    };
    match hits.as_slice() {
        [one] => Ok(one),
        [] => Err(format!("no app named {query:?} has a window")),
        many => Err(format!(
            "{} instances match {query:?}; pick one by pid: {}",
            many.len(),
            many.iter().map(|a| a.binding.pid.to_string()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Find the best managed window matching `query` (by WM_CLASS class/instance,
/// window title, or process name; case-insensitive). Includes minimized windows
/// (`_NET_WM_STATE_HIDDEN`) so `open "App"` can un-minimize and focus them.
/// Excludes Freefall's own windows and desktop/dock windows.
/// When `bound` is `Some(b)` (Private mode), only considers windows owned by `b`.
pub fn match_window<'a>(
    windows: &'a [Window],
    own: &OwnWindows,
    query: &str,
    bound: Option<TargetBinding>,
    proc_name: &dyn Fn(u32) -> Option<String>,
) -> Option<&'a Window> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let mut best: Option<(u8, bool, usize, &'a Window)> = None;
    for (idx, w) in windows.iter().enumerate() {
        if own.is_own(w) || !matches!(w.props.kind, WindowKind::Normal | WindowKind::Dialog) {
            continue;
        }
        if let Some(b) = bound
            && w.owner != Some(b)
        {
            continue;
        }
        let pname = w.pid.and_then(proc_name).unwrap_or_default();
        let candidates = [
            w.props.class.1.as_str(),
            w.props.class.0.as_str(),
            pname.as_str(),
            w.props.title.as_str(),
        ];
        let mut score: u8 = 0;
        for c in candidates {
            let cl = c.trim().to_lowercase();
            if cl.is_empty() {
                continue;
            }
            let s = if cl == q {
                4
            } else if cl.starts_with(&q) || cl.ends_with(&format!(".{q}")) || cl.ends_with(&format!("-{q}")) {
                3
            } else if cl.contains(&q) {
                2
            } else if q.len() >= 3 && q.contains(&cl) && cl.len() >= 3 {
                1
            } else {
                0
            };
            score = score.max(s);
        }
        if score == 0 {
            continue;
        }
        let key = (score, w.on_screen, idx);
        if best.is_none_or(|(bs, bo, bi, _)| key > (bs, bo, bi)) {
            best = Some((score, w.on_screen, idx, w));
        }
    }
    best.map(|(_, _, _, w)| w)
}

/// `WM_CLASS`: two NUL-terminated strings, instance then class.
pub fn parse_wm_class(bytes: &[u8]) -> (String, String) {
    let mut parts = bytes.split(|&b| b == 0).map(|s| String::from_utf8_lossy(s).into_owned());
    (parts.next().unwrap_or_default(), parts.next().unwrap_or_default())
}

/// `WM_NAME` in STRING (Latin-1) encoding.
pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

/// First four CARDINALs of an extents property, or zeros.
pub fn extents(values: &[u32]) -> [u32; 4] {
    match values {
        [l, r, t, b, ..] => [*l, *r, *t, *b],
        _ => [0; 4],
    }
}

/// The process name from /proc/<pid>/comm.
pub fn proc_name(pid: u32) -> Option<String> {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Probe(HashMap<u32, u64>);
    impl ProcessProbe for Probe {
        fn start_time(&self, pid: u32) -> Option<u64> {
            self.0.get(&pid).copied()
        }
    }

    fn props(id: u32, pid: u32, class: &str) -> WindowProps {
        WindowProps {
            id,
            top_level: id + 1000,
            net_wm_pid: Some(pid),
            server_pid: Some(ServerPid::Known(pid)),
            title: format!("{class} window"),
            class: (class.to_lowercase(), class.into()),
            client_rect: [100, 100, 400, 300],
            viewable: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_server_pid_wins_over_net_wm_pid() {
        let mut p = props(1, 10, "A");
        p.net_wm_pid = Some(99);
        assert_eq!(p.pid(), Some(10), "a faked _NET_WM_PID never wins");
        p.server_pid = Some(ServerPid::Unknown);
        assert_eq!(p.pid(), None, "remote client: owner unknown");
        p.server_pid = Some(ServerPid::Unsupported);
        assert_eq!(p.pid(), Some(99));
    }

    #[test]
    fn visible_rect_adds_decorations_and_drops_csd_shadows() {
        let mut p = props(1, 10, "A");
        p.frame_extents = [2, 2, 30, 2];
        assert_eq!(p.visible_rect(), [98.0, 70.0, 404.0, 332.0]);
        p.frame_extents = [0; 4];
        p.gtk_frame_extents = [20, 20, 15, 25];
        assert_eq!(p.visible_rect(), [120.0, 115.0, 360.0, 260.0]);
        p.hidden = true;
        assert!(!p.on_screen(), "minimized");
        p.hidden = false;
        p.viewable = false;
        assert!(!p.on_screen(), "unmapped (other workspace)");
    }

    #[test]
    fn own_windows_and_unknown_owners_are_never_listed() {
        let probe = Probe(HashMap::from([(10, 111), (20, 222), (30, 333)]));
        let mut gone = props(4, 40, "Gone");
        gone.server_pid = Some(ServerPid::Known(40)); // no /proc entry
        let mut remote = props(5, 50, "Remote");
        remote.server_pid = Some(ServerPid::Unknown);
        let ws = resolve(vec![props(1, 10, "Editor"), props(2, 20, "Freefall"), props(3, 30, "Overlay"), gone, remote], &probe);
        let own = OwnWindows::for_pid(20);
        own.register(1003); // Overlay's top-level registered by the app
        let infos = window_infos(&ws, &own);
        assert_eq!(infos, vec![WindowInfo { owner: TargetBinding { pid: 10, start_time: 111 }, rect: [100.0, 100.0, 400.0, 300.0], on_screen: true }]);
        own.unregister(1003);
        let infos = window_infos(&ws, &own);
        assert_eq!(infos.iter().map(|w| w.owner.pid).collect::<Vec<_>>(), [30, 10], "topmost first");
        assert!(!own.visible_to_capture());
        let cloned = own.clone();
        own.set_visible_to_capture(true);
        assert!(cloned.visible_to_capture());
        cloned.set_visible_to_capture(false);
        assert!(!own.visible_to_capture());
    }

    #[test]
    fn shareable_apps_group_by_instance_topmost_first() {
        let probe = Probe(HashMap::from([(10, 1), (11, 2), (20, 3), (30, 4)]));
        let mut dock = props(9, 30, "Dock");
        dock.kind = WindowKind::Dock;
        let mut second = props(3, 10, "Firefox");
        second.hidden = true;
        let mut nameless = props(4, 11, "");
        nameless.class = (String::new(), String::new());
        let ws = resolve(vec![props(1, 10, "Firefox"), props(2, 20, "Freefall"), second, nameless, dock], &probe);
        let apps = shareable_apps(&ws, &OwnWindows::for_pid(20), &|pid| (pid == 11).then(|| "xterm".to_string()));
        let summary: Vec<_> = apps.iter().map(|a| (a.name.as_str(), a.binding.pid, a.windows_on_screen)).collect();
        assert_eq!(summary, [("xterm", 11, 1), ("Firefox", 10, 1)]);
        assert_eq!(find_app(&apps, "firefox").unwrap().binding.pid, 10);
        assert_eq!(find_app(&apps, "11").unwrap().name, "xterm");
        assert!(find_app(&apps, "chrome").is_err());
    }

    #[test]
    fn find_app_refuses_ambiguity() {
        let app = |pid, name: &str| AppInfo { binding: TargetBinding { pid, start_time: 1 }, name: name.into(), title: String::new(), windows_on_screen: 1 };
        let apps = [app(1, "org.gnome.TextEditor"), app(2, "gnome-terminal-server"), app(3, "Gnome-terminal-server")];
        assert_eq!(find_app(&apps, "texteditor").unwrap().binding.pid, 1);
        assert!(find_app(&apps, "gnome-terminal-server").unwrap_err().contains("pick one by pid"));
    }

    #[test]
    fn parses_raw_properties() {
        assert_eq!(parse_wm_class(b"navigator\0firefox\0"), ("navigator".into(), "firefox".into()));
        assert_eq!(parse_wm_class(b""), (String::new(), String::new()));
        assert_eq!(latin1(&[0x63, 0x61, 0x66, 0xe9]), "café");
        assert_eq!(extents(&[1, 2, 3, 4, 5]), [1, 2, 3, 4]);
        assert_eq!(extents(&[1, 2]), [0; 4]);
    }

    #[test]
    fn transparent_overlay_is_own_but_exempt_from_mask() {
        let probe = Probe(HashMap::from([(20, 222), (10, 111)]));
        let mut overlay = props(1, 20, "freefall-app");
        overlay.title = "Freefall Overlay".into();
        let mut settings = props(2, 20, "freefall-app");
        settings.title = "Settings".into();
        let mut spoof = props(3, 10, "evil");
        spoof.title = "Freefall Overlay".into();

        let ws = resolve(vec![overlay, settings, spoof], &probe);
        let own = OwnWindows::for_pid(20);
        own.add_transparent_title("Freefall Overlay");

        // Own overlay: still `is_own` (never listed/shared), and exempt from blackout mask.
        assert!(own.is_own(&ws[0]));
        assert!(own.is_transparent_overlay(&ws[0]));
        // Own opaque window: still `is_own` and NOT exempt from blackout mask.
        assert!(own.is_own(&ws[1]));
        assert!(!own.is_transparent_overlay(&ws[1]));
        // Another process with the same title: never treated as own.
        assert!(!own.is_own(&ws[2]));
        assert!(!own.is_transparent_overlay(&ws[2]));
        // Excluded from window_infos and shareable_apps.
        let infos = window_infos(&ws, &own);
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].owner.pid, 10);
    }

    #[test]
    fn match_window_finds_minimized_and_localized_apps_and_respects_private_bound() {
        let probe = Probe(HashMap::from([(10, 1), (11, 2), (20, 3)]));
        let mut feishu = props(1, 10, "Bytedance-feishu");
        feishu.class = ("bytedance-feishu".into(), "Bytedance-feishu".into());
        feishu.title = "飞书".into();
        feishu.hidden = true; // minimized!
        let mut firefox = props(2, 11, "firefox_firefox");
        firefox.title = "GitLab — Mozilla Firefox".into();
        let own_win = props(3, 20, "freefall-app");

        let ws = resolve(vec![feishu, firefox, own_win], &probe);
        let own = OwnWindows::for_pid(20);

        assert_eq!(match_window(&ws, &own, "Feishu", None, &|_| None).unwrap().props.id, 1);
        assert_eq!(match_window(&ws, &own, "飞书", None, &|_| None).unwrap().props.id, 1);
        assert_eq!(match_window(&ws, &own, "Firefox", None, &|_| None).unwrap().props.id, 2);
        assert!(match_window(&ws, &own, "freefall", None, &|_| None).is_none());

        // Private mode bound to Firefox refuses to match Feishu.
        let bound_ff = TargetBinding { pid: 11, start_time: 2 };
        assert!(match_window(&ws, &own, "Feishu", Some(bound_ff), &|_| None).is_none());
        assert_eq!(match_window(&ws, &own, "Firefox", Some(bound_ff), &|_| None).unwrap().props.id, 2);
    }
}
