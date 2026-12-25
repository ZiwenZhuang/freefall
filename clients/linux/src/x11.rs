//! The X11 desktop: displays (RandR), managed windows (EWMH plus the
//! X-Resource client pid), and capture (root window for full screen, the
//! target's own window pixmaps for Private mode).
//!
//! Privacy rules kept here (see `clients/MONOREPO.md`):
//! - Full screen: the display's pixels from the root window, with Freefall's
//!   own windows blacked out.
//! - Private mode: only the bound process's windows. With a compositing
//!   window manager each window is read from its own off-screen pixmap
//!   (XComposite `NameWindowPixmap`), so nothing stacked on top of it can
//!   leak in. Without one, the root image is masked to the parts of the
//!   target's windows that nothing else covers. No target window, or the
//!   process gone: no frame, an error instead.

use std::collections::HashSet;
use std::sync::Arc;

use freefall_client_core::backend::{Capture, Frame};
use freefall_client_core::privacy::{CapturePlan, ProcessProbe, TargetBinding, WindowInfo};
use freefall_client_core::protocol::{DisplayInfo, Point};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::composite::ConnectionExt as _;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::res::{ClientIdMask, ClientIdSpec, ConnectionExt as _};
use x11rb::protocol::xproto::{self, Atom, AtomEnum, ConnectionExt as _, ImageFormat, ImageOrder, MapState};
use x11rb::rust_connection::RustConnection;

use crate::image::{self, Image, PixelFormat};
use crate::proc::ProcProbe;
use crate::wm::{self, AppInfo, OwnWindows, ServerPid, Window, WindowKind, WindowProps};

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_CLIENT_LIST_STACKING,
        _NET_ACTIVE_WINDOW,
        _NET_WM_DESKTOP,
        _NET_CURRENT_DESKTOP,
        _NET_WM_PID,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_STICKY,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_NORMAL,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DOCK,
        _NET_FRAME_EXTENTS,
        _GTK_FRAME_EXTENTS,
        _NET_SUPPORTING_WM_CHECK,
        UTF8_STRING,
    }
}

fn err<E: std::fmt::Display>(what: &str) -> impl Fn(E) -> String + '_ {
    move |e| format!("x11 {what}: {e}")
}

/// One X11 connection shared by capture, the window list and the frontmost
/// app query. `Send + Sync`; keep it in an `Arc`.
pub struct Desktop {
    conn: RustConnection,
    root: u32,
    atoms: Atoms,
    own: OwnWindows,
    has_res: bool,
    has_composite: bool,
    cm_selection: Atom,
    /// The Composite overlay window, never treated as an occluder.
    overlay: Option<u32>,
}

impl Desktop {
    /// Connect to `$DISPLAY`. `own` names Freefall's own windows, which are
    /// never listed and never shown in a frame.
    pub fn connect(own: OwnWindows) -> Result<Arc<Desktop>, String> {
        let (conn, screen) = x11rb::connect(None).map_err(|e| format!("cannot open the X display: {e}"))?;
        let root = conn.setup().roots.get(screen).ok_or("x11: no such screen")?.root;
        let atoms = Atoms::new(&conn).map_err(err("atoms"))?.reply().map_err(err("atoms"))?;
        let has_res = conn.extension_information(x11rb::protocol::res::X11_EXTENSION_NAME).map_err(err("res"))?.is_some();
        let has_composite = conn
            .extension_information(x11rb::protocol::composite::X11_EXTENSION_NAME)
            .map_err(err("composite"))?
            .is_some()
            && conn.composite_query_version(0, 4).ok().and_then(|c| c.reply().ok()).is_some();
        let cm_selection = conn
            .intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes())
            .map_err(err("atom"))?
            .reply()
            .map_err(err("atom"))?
            .atom;
        let mut d = Desktop { conn, root, atoms, own, has_res, has_composite, cm_selection, overlay: None };
        if d.compositing() {
            // Learn the overlay's id, then drop our reference at once.
            if let Ok(Ok(r)) = d.conn.composite_get_overlay_window(root).map(|c| c.reply()) {
                d.overlay = Some(r.overlay_win);
                let _ = d.conn.composite_release_overlay_window(root);
            }
        }
        let _ = d.conn.flush();
        Ok(Arc::new(d))
    }

    pub fn own_windows(&self) -> &OwnWindows {
        &self.own
    }

    /// A compositing manager runs (Private mode reads per-window pixmaps).
    pub fn compositing(&self) -> bool {
        self.has_composite
            && self.conn.get_selection_owner(self.cm_selection).ok().and_then(|c| c.reply().ok()).is_some_and(|r| r.owner != 0)
    }

    /// The server can name each window's client pid (X-Resource).
    pub fn has_server_pids(&self) -> bool {
        self.has_res
    }

    /// The window manager's name (`_NET_SUPPORTING_WM_CHECK`), if any.
    pub fn wm_name(&self) -> Option<String> {
        let check = self.prop32(self.root, self.atoms._NET_SUPPORTING_WM_CHECK, AtomEnum::WINDOW.into()).first().copied()?;
        let name = self.prop_bytes(check, self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING);
        (!name.is_empty()).then(|| String::from_utf8_lossy(&name).into_owned())
    }

    /// Monitors from RandR, primary first, ids from 1. Global points are X
    /// pixels (scale 1). Without RandR 1.5: the whole screen as display 1.
    pub fn displays(&self) -> Vec<DisplayInfo> {
        let mut mons: Vec<(bool, [f64; 4])> = self
            .conn
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| {
                r.monitors.iter().map(|m| (m.primary, [m.x as f64, m.y as f64, m.width as f64, m.height as f64])).collect()
            })
            .unwrap_or_default();
        mons.retain(|(_, b)| b[2] > 0.0 && b[3] > 0.0);
        if mons.is_empty() {
            let s = &self.conn.setup().roots[0];
            mons.push((true, [0.0, 0.0, s.width_in_pixels as f64, s.height_in_pixels as f64]));
        }
        displays_from_monitors(mons)
    }

    pub fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        self.displays().into_iter().find(|d| d.id == display).map(|d| [d.origin[0], d.origin[1], d.width_pt, d.height_pt])
    }

    fn prop_reply(&self, w: u32, prop: Atom, ty: Atom) -> Option<xproto::GetPropertyReply> {
        self.conn.get_property(false, w, prop, ty, 0, 1024).ok()?.reply().ok()
    }

    fn prop32(&self, w: u32, prop: Atom, ty: Atom) -> Vec<u32> {
        self.prop_reply(w, prop, ty).and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }

    fn prop_bytes(&self, w: u32, prop: Atom, ty: Atom) -> Vec<u8> {
        self.prop_reply(w, prop, ty).map(|r| r.value).unwrap_or_default()
    }

    fn server_pid(&self, w: u32) -> ServerPid {
        if !self.has_res {
            return ServerPid::Unsupported;
        }
        let spec = [ClientIdSpec { client: w, mask: ClientIdMask::LOCAL_CLIENT_PID }];
        match self.conn.res_query_client_ids(&spec).ok().and_then(|c| c.reply().ok()) {
            Some(r) => server_pid_from(&r.ids),
            None => ServerPid::Unknown,
        }
    }

    /// Managed top-level windows, bottom to top, with raw properties.
    /// Requests are pipelined: one round trip per batch, not per window.
    pub fn window_props(&self) -> Result<Vec<WindowProps>, String> {
        let a = &self.atoms;
        let c = &self.conn;
        let mut ids = self.prop32(self.root, a._NET_CLIENT_LIST_STACKING, AtomEnum::WINDOW.into());
        if ids.is_empty() {
            ids = self.prop32(self.root, a._NET_CLIENT_LIST, AtomEnum::WINDOW.into());
        }
        let any: Atom = AtomEnum::ANY.into();
        let card: Atom = AtomEnum::CARDINAL.into();
        let atom: Atom = AtomEnum::ATOM.into();
        let e = err("window list");
        type P<'a> = x11rb::cookie::Cookie<'a, RustConnection, xproto::GetPropertyReply>;
        struct Pending<'a> {
            pid: P<'a>,
            net_name: P<'a>,
            name: P<'a>,
            class: P<'a>,
            state: P<'a>,
            kind: P<'a>,
            frame: P<'a>,
            gtk: P<'a>,
            attrs: x11rb::cookie::Cookie<'a, RustConnection, xproto::GetWindowAttributesReply>,
            geom: x11rb::cookie::Cookie<'a, RustConnection, xproto::GetGeometryReply>,
            pos: x11rb::cookie::Cookie<'a, RustConnection, xproto::TranslateCoordinatesReply>,
            tree: x11rb::cookie::Cookie<'a, RustConnection, xproto::QueryTreeReply>,
            res: Option<x11rb::cookie::Cookie<'a, RustConnection, x11rb::protocol::res::QueryClientIdsReply>>,
        }
        let gp = |w, p, t, len| c.get_property(false, w, p, t, 0, len).map_err(&e);
        let mut pending = Vec::with_capacity(ids.len());
        let specs: Vec<[ClientIdSpec; 1]> =
            ids.iter().map(|&w| [ClientIdSpec { client: w, mask: ClientIdMask::LOCAL_CLIENT_PID }]).collect();
        for (i, &w) in ids.iter().enumerate() {
            pending.push(Pending {
                pid: gp(w, a._NET_WM_PID, card, 1)?,
                net_name: gp(w, a._NET_WM_NAME, a.UTF8_STRING, 256)?,
                name: gp(w, AtomEnum::WM_NAME.into(), any, 256)?,
                class: gp(w, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into(), 64)?,
                state: gp(w, a._NET_WM_STATE, atom, 32)?,
                kind: gp(w, a._NET_WM_WINDOW_TYPE, atom, 8)?,
                frame: gp(w, a._NET_FRAME_EXTENTS, card, 4)?,
                gtk: gp(w, a._GTK_FRAME_EXTENTS, card, 4)?,
                attrs: c.get_window_attributes(w).map_err(&e)?,
                geom: c.get_geometry(w).map_err(&e)?,
                pos: c.translate_coordinates(w, self.root, 0, 0).map_err(&e)?,
                tree: c.query_tree(w).map_err(&e)?,
                res: if self.has_res { c.res_query_client_ids(&specs[i]).ok() } else { None },
            });
        }
        let mut out = Vec::with_capacity(ids.len());
        for (&id, p) in ids.iter().zip(pending) {
            // A window that vanished mid-way fails its replies: skip it.
            let (Ok(attrs), Ok(geom), Ok(pos), Ok(tree)) = (p.attrs.reply(), p.geom.reply(), p.pos.reply(), p.tree.reply()) else {
                continue;
            };
            let v32 = |r: Result<xproto::GetPropertyReply, _>| -> Vec<u32> {
                r.ok().and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
            };
            let bytes = |r: Result<xproto::GetPropertyReply, _>| r.map(|r| r.value).unwrap_or_default();
            let net_name = bytes(p.net_name.reply());
            let title = if net_name.is_empty() {
                wm::latin1(&bytes(p.name.reply()))
            } else {
                String::from_utf8_lossy(&net_name).into_owned()
            };
            let states = v32(p.state.reply());
            let kinds = v32(p.kind.reply());
            let server_pid = match p.res {
                None => ServerPid::Unsupported,
                Some(c) => c.reply().map(|r| server_pid_from(&r.ids)).unwrap_or(ServerPid::Unknown),
            };
            out.push(WindowProps {
                id,
                top_level: if tree.parent == self.root { id } else { tree.parent },
                net_wm_pid: v32(p.pid.reply()).first().copied(),
                server_pid: Some(server_pid),
                title,
                class: wm::parse_wm_class(&bytes(p.class.reply())),
                client_rect: [pos.dst_x as i32, pos.dst_y as i32, geom.width as i32, geom.height as i32],
                frame_extents: wm::extents(&v32(p.frame.reply())),
                gtk_frame_extents: wm::extents(&v32(p.gtk.reply())),
                viewable: attrs.map_state == MapState::VIEWABLE,
                hidden: states.contains(&a._NET_WM_STATE_HIDDEN),
                kind: self.kind(&kinds),
            });
        }
        // Frames nested deeper than one level (rare): climb to the root's child.
        for w in out.iter_mut() {
            let mut cur = w.top_level;
            for _ in 0..8 {
                match c.query_tree(cur).ok().and_then(|c| c.reply().ok()) {
                    Some(t) if t.parent != self.root && t.parent != 0 => cur = t.parent,
                    _ => break,
                }
            }
            w.top_level = cur;
        }
        Ok(out)
    }

    fn kind(&self, kinds: &[u32]) -> WindowKind {
        let a = &self.atoms;
        match kinds.first() {
            None => WindowKind::Normal,
            Some(&k) if k == a._NET_WM_WINDOW_TYPE_NORMAL => WindowKind::Normal,
            Some(&k) if k == a._NET_WM_WINDOW_TYPE_DIALOG => WindowKind::Dialog,
            Some(&k) if k == a._NET_WM_WINDOW_TYPE_DESKTOP => WindowKind::Desktop,
            Some(&k) if k == a._NET_WM_WINDOW_TYPE_DOCK => WindowKind::Dock,
            Some(_) => WindowKind::Other,
        }
    }

    /// Managed windows with owners resolved (pid plus /proc start time).
    pub fn windows(&self) -> Result<Vec<Window>, String> {
        Ok(wm::resolve(self.window_props()?, &ProcProbe))
    }

    /// App instances the user can share in Private mode, topmost first.
    pub fn shareable_apps(&self) -> Result<Vec<AppInfo>, String> {
        Ok(wm::shareable_apps(&self.windows()?, &self.own, &wm::proc_name))
    }

    /// The app instance of the active window (`_NET_ACTIVE_WINDOW`), for
    /// `client.state`. The core sends its name only when it is the target.
    pub fn frontmost(&self) -> Option<TargetBinding> {
        self.frontmost_with_name().map(|(b, _)| b)
    }

    /// The app instance and name (`WM_CLASS` class/instance, else `/proc/<pid>/comm`)
    /// of the active window (`_NET_ACTIVE_WINDOW`).
    pub fn frontmost_with_name(&self) -> Option<(TargetBinding, String)> {
        let w = *self.prop32(self.root, self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW.into()).first()?;
        if w == 0 {
            return None;
        }
        let net = self.prop32(w, self.atoms._NET_WM_PID, AtomEnum::CARDINAL.into()).first().copied();
        let class_bytes = self.prop_bytes(w, AtomEnum::WM_CLASS.into(), AtomEnum::STRING.into());
        let props = WindowProps {
            id: w,
            net_wm_pid: net,
            server_pid: Some(self.server_pid(w)),
            class: wm::parse_wm_class(&class_bytes),
            ..Default::default()
        };
        let pid = props.pid()?;
        let start_time = ProcProbe.start_time(pid)?;
        let binding = TargetBinding { pid, start_time };
        let mut name = props.app_name();
        if name.trim().is_empty() {
            name = wm::proc_name(pid).unwrap_or_else(|| format!("pid {pid}"));
        }
        Some((binding, name))
    }

    /// Current pointer location in global points (`QueryPointer` on root).
    pub fn pointer(&self) -> Option<Point> {
        let r = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some(Point { x: r.root_x as f64, y: r.root_y as f64 })
    }

    /// Activate (un-minimize, switch workspace if needed, raise, and focus) a
    /// managed top-level X11 window via EWMH `_NET_ACTIVE_WINDOW`.
    pub fn activate_window(&self, win_id: u32) -> Result<(), String> {
        use x11rb::protocol::xproto::{
            ClientMessageEvent, ConfigureWindowAux, EventMask, StackMode,
        };
        use x11rb::wrapper::ConnectionExt as _;

        // Switch to the window's virtual desktop first when applicable.
        let win_desk = self
            .prop32(win_id, self.atoms._NET_WM_DESKTOP, AtomEnum::CARDINAL.into())
            .first()
            .copied();
        let cur_desk = self
            .prop32(self.root, self.atoms._NET_CURRENT_DESKTOP, AtomEnum::CARDINAL.into())
            .first()
            .copied();
        if let (Some(wd), Some(cd)) = (win_desk, cur_desk)
            && wd != 0xFFFF_FFFF
            && wd != cd
        {
            let ev = ClientMessageEvent::new(
                32,
                self.root,
                self.atoms._NET_CURRENT_DESKTOP,
                [wd, x11rb::CURRENT_TIME, 0, 0, 0],
            );
            let _ = self.conn.send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                ev,
            );
        }

        // Send EWMH _NET_ACTIVE_WINDOW (source indication 2 = pager/tool,
        // which GNOME/Mutter honors even from background apps).
        let active_ev = ClientMessageEvent::new(
            32,
            win_id,
            self.atoms._NET_ACTIVE_WINDOW,
            [2, x11rb::CURRENT_TIME, 0, 0, 0],
        );
        self.conn
            .send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                active_ev,
            )
            .map_err(err("activate _NET_ACTIVE_WINDOW"))?;
        let _ = self.conn.map_window(win_id);
        let _ = self
            .conn
            .configure_window(win_id, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
        self.conn.sync().map_err(err("activate sync"))?;
        Ok(())
    }

    /// Ensure Freefall's own overlay / transient popover windows carry EWMH
    /// `_NET_WM_STATE_SKIP_TASKBAR` and `_NET_WM_STATE_SKIP_PAGER` (plus
    /// `_NET_WM_STATE_STICKY` for `sticky_titles`) so GNOME/Mutter keeps them
    /// out of Ubuntu's dock, Alt+Tab, and Activities Overview.
    pub fn apply_own_window_hints(&self, skip_taskbar_titles: &[&str], sticky_titles: &[&str]) {
        use x11rb::protocol::xproto::{ClientMessageEvent, EventMask};

        let Ok(wins) = self.windows() else {
            return;
        };
        let a = &self.atoms;
        let mut sent = false;
        for w in &wins {
            if !self.own.is_own(w) {
                continue;
            }
            let want_skip = skip_taskbar_titles.iter().any(|&t| w.props.title == t);
            let want_sticky = sticky_titles.iter().any(|&t| w.props.title == t);
            if !want_skip && !want_sticky {
                continue;
            }
            let states = self.prop32(w.props.id, a._NET_WM_STATE, AtomEnum::ATOM.into());
            let has_tb = states.contains(&a._NET_WM_STATE_SKIP_TASKBAR);
            let has_pg = states.contains(&a._NET_WM_STATE_SKIP_PAGER);
            let has_st = states.contains(&a._NET_WM_STATE_STICKY);

            if want_skip && (!has_tb || !has_pg) {
                let ev = ClientMessageEvent::new(
                    32,
                    w.props.id,
                    a._NET_WM_STATE,
                    [1, a._NET_WM_STATE_SKIP_TASKBAR, a._NET_WM_STATE_SKIP_PAGER, 2, 0],
                );
                let _ = self.conn.send_event(
                    false,
                    self.root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    ev,
                );
                sent = true;
            }
            if want_sticky && !has_st {
                let ev = ClientMessageEvent::new(
                    32,
                    w.props.id,
                    a._NET_WM_STATE,
                    [1, a._NET_WM_STATE_STICKY, 0, 2, 0],
                );
                let _ = self.conn.send_event(
                    false,
                    self.root,
                    EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                    ev,
                );
                sent = true;
            }
        }
        if sent {
            let _ = self.conn.flush();
        }
    }

    fn rect_of(&self, w: u32) -> Option<([f64; 4], bool, bool)> {
        let attrs = self.conn.get_window_attributes(w).ok()?;
        let geom = self.conn.get_geometry(w).ok()?;
        let pos = self.conn.translate_coordinates(w, self.root, 0, 0).ok()?;
        let (attrs, geom, pos) = (attrs.reply().ok()?, geom.reply().ok()?, pos.reply().ok()?);
        let b = geom.border_width as f64;
        Some((
            [pos.dst_x as f64 - b, pos.dst_y as f64 - b, geom.width as f64 + 2.0 * b, geom.height as f64 + 2.0 * b],
            attrs.map_state == MapState::VIEWABLE,
            attrs.override_redirect,
        ))
    }

    /// On-screen rects (global points) of Freefall's own opaque windows:
    /// managed ones of this process (excluding transparent click-through
    /// overlays registered on [`OwnWindows`]), explicitly registered ids, and
    /// unmanaged popups of this process (override-redirect children of the root).
    pub fn own_rects(&self, windows: &[Window]) -> Vec<[f64; 4]> {
        let mut out: Vec<[f64; 4]> = windows
            .iter()
            .filter(|w| {
                w.on_screen
                    && self.own.is_own(w)
                    && !self.own.is_transparent_overlay(w)
            })
            .map(|w| w.rect)
            .collect();
        for id in self.own.registered() {
            if let Some((r, true, _)) = self.rect_of(id) {
                out.push(r);
            }
        }
        if let Ok(Ok(tree)) = self.conn.query_tree(self.root).map(|c| c.reply()) {
            let attrs: Vec<_> = tree.children.iter().map(|&w| self.conn.get_window_attributes(w).ok()).collect();
            let popups: Vec<u32> = tree
                .children
                .iter()
                .zip(attrs)
                .filter_map(|(&w, c)| c?.reply().ok().filter(|a| a.override_redirect && a.map_state == MapState::VIEWABLE).map(|_| w))
                .filter(|&w| Some(w) != self.overlay)
                .collect();
            for w in popups {
                let net = self.prop32(w, self.atoms._NET_WM_PID, AtomEnum::CARDINAL.into()).first().copied();
                let props = WindowProps { id: w, net_wm_pid: net, server_pid: Some(self.server_pid(w)), ..Default::default() };
                if self.own.contains(w, props.pid())
                    && let Some((r, _, _)) = self.rect_of(w)
                {
                    out.push(r);
                }
            }
        }
        out
    }

    fn format_of(&self, depth: u8, visual: u32) -> Result<(PixelFormat, u8, u8), String> {
        let setup = self.conn.setup();
        let pf = setup.pixmap_formats.iter().find(|f| f.depth == depth).ok_or(format!("x11: no pixmap format for depth {depth}"))?;
        let vis = setup
            .roots
            .iter()
            .flat_map(|s| s.allowed_depths.iter())
            .flat_map(|d| d.visuals.iter())
            .find(|v| v.visual_id == visual)
            .or_else(|| {
                // Pixmaps report no visual: any TrueColor visual of that depth.
                setup.roots.iter().flat_map(|s| s.allowed_depths.iter()).filter(|d| d.depth == depth).flat_map(|d| d.visuals.iter()).next()
            })
            .ok_or(format!("x11: no visual for depth {depth}"))?;
        let fmt = PixelFormat::from_masks(
            pf.bits_per_pixel,
            vis.red_mask,
            vis.green_mask,
            vis.blue_mask,
            setup.image_byte_order == ImageOrder::MSB_FIRST,
        )?;
        Ok((fmt, pf.bits_per_pixel, pf.scanline_pad))
    }

    /// `GetImage` (Z_PIXMAP, all planes) of a drawable area.
    pub fn get_image(&self, drawable: u32, rect: [i64; 4], visual: Option<u32>) -> Result<Image, String> {
        let [x, y, w, h] = rect;
        let r = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, drawable, x as i16, y as i16, w as u16, h as u16, !0)
            .map_err(err("get image"))?
            .reply()
            .map_err(err("get image"))?;
        let (fmt, bpp, pad) = self.format_of(r.depth, visual.unwrap_or(r.visual))?;
        Image::new(w as usize, h as usize, image::stride(w as usize, bpp, pad), fmt, r.data)
    }

    /// The root image of `region` (global points), clipped to the screen.
    fn root_image(&self, region: [i64; 4]) -> Result<Image, String> {
        let s = &self.conn.setup().roots[0];
        let (sw, sh) = (s.width_in_pixels as i64, s.height_in_pixels as i64);
        let [x, y, w, h] = region;
        let (x0, y0, x1, y1) = (x.max(0), y.max(0), (x + w).min(sw), (y + h).min(sh));
        if x1 <= x0 || y1 <= y0 {
            return Err("capture region is off screen".into());
        }
        if (x0, y0, x1, y1) == (x, y, x + w, y + h) {
            return self.get_image(self.root, region, None);
        }
        let part = self.get_image(self.root, [x0, y0, x1 - x0, y1 - y0], None)?;
        let mut img = Image::black(w as usize, h as usize);
        img.blit(&part, x0 - x, y0 - y, [0, 0, w, h]);
        Ok(img)
    }

    /// Private mode with a compositor: each of the target's top-level
    /// windows from its own pixmap, bottom to top, on black.
    fn compose_from_pixmaps(&self, targets: &[&Window], region: [i64; 4]) -> Result<Image, String> {
        let [rx, ry, rw, rh] = region;
        let mut canvas = Image::black(rw as usize, rh as usize);
        let mut done = HashSet::new();
        for w in targets {
            let top = w.props.top_level;
            if !done.insert(top) {
                continue;
            }
            let attrs = self.conn.get_window_attributes(top).map_err(err("attrs"))?.reply().map_err(err("attrs"))?;
            let geom = self.conn.get_geometry(top).map_err(err("geometry"))?.reply().map_err(err("geometry"))?;
            let b = geom.border_width as i64;
            let size = [0, 0, geom.width as i64 + 2 * b, geom.height as i64 + 2 * b];
            let pixmap = self.conn.generate_id().map_err(err("id"))?;
            self.conn
                .composite_name_window_pixmap(top, pixmap)
                .map_err(err("name pixmap"))?
                .check()
                .map_err(err("name pixmap (window not redirected)"))?;
            let img = self.get_image(pixmap, size, Some(attrs.visual));
            let _ = self.conn.free_pixmap(pixmap);
            let img = img?;
            // Only the window's visible rect: no CSD shadow, nothing around it.
            let clip = image::rect_to_pixels(w.rect, [rx as f64, ry as f64, rw as f64, rh as f64], 1.0);
            canvas.blit(&img, geom.x as i64 - rx, geom.y as i64 - ry, clip);
        }
        Ok(canvas)
    }

    /// Private mode without a compositor: the root image, masked to the
    /// parts of the target's windows that no other window covers.
    fn root_masked_to_visible(&self, targets: &[&Window], region: [i64; 4]) -> Result<Image, String> {
        let [rx, ry, rw, rh] = region;
        let regionf = [rx as f64, ry as f64, rw as f64, rh as f64];
        let tops: Vec<(u32, [f64; 4])> = targets.iter().map(|w| (w.props.top_level, w.rect)).collect();
        let tree = self.conn.query_tree(self.root).map_err(err("tree"))?.reply().map_err(err("tree"))?;
        let mut layers: Vec<Layer> = Vec::new();
        for &child in &tree.children {
            if Some(child) == self.overlay {
                continue;
            }
            let mine: Vec<[f64; 4]> = tops.iter().filter(|(t, _)| *t == child).map(|(_, r)| *r).collect();
            if !mine.is_empty() {
                layers.extend(mine.into_iter().map(|r| Layer::Keep(image::rect_to_pixels(r, regionf, 1.0))));
            } else if let Some((r, true, _)) = self.rect_of(child) {
                layers.push(Layer::Cover(image::rect_to_pixels(r, regionf, 1.0)));
            }
        }
        let mut img = self.root_image(region)?;
        let mask = visibility_mask(rw as usize, rh as usize, &layers);
        img.apply_mask(&mask);
        Ok(img)
    }
}

/// One root child in stacking order, in frame pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Layer {
    /// A window of the target: its pixels may show.
    Keep([i64; 4]),
    /// Anything else: hides what is under it.
    Cover([i64; 4]),
}

/// 1 where a target window shows and nothing above it covers it, else 0.
pub fn visibility_mask(w: usize, h: usize, layers_bottom_to_top: &[Layer]) -> Vec<u8> {
    let mut mask = vec![0u8; w * h];
    for l in layers_bottom_to_top {
        let (r, v) = match *l {
            Layer::Keep(r) => (r, 1),
            Layer::Cover(r) => (r, 0),
        };
        let (x0, y0) = (r[0].clamp(0, w as i64) as usize, r[1].clamp(0, h as i64) as usize);
        let (x1, y1) = ((r[0] + r[2]).clamp(0, w as i64) as usize, (r[1] + r[3]).clamp(0, h as i64) as usize);
        if x1 > x0 {
            for y in y0..y1 {
                mask[y * w + x0..y * w + x1].fill(v);
            }
        }
    }
    mask
}

fn server_pid_from(ids: &[x11rb::protocol::res::ClientIdValue]) -> ServerPid {
    ids.iter()
        .find(|v| u32::from(v.spec.mask) & u32::from(ClientIdMask::LOCAL_CLIENT_PID) != 0)
        .and_then(|v| v.value.first().copied())
        .map_or(ServerPid::Unknown, ServerPid::Known)
}

/// RandR monitors to wire displays: primary first, ids from 1, scale 1.
pub fn displays_from_monitors(mut mons: Vec<(bool, [f64; 4])>) -> Vec<DisplayInfo> {
    mons.sort_by_key(|(primary, b)| (!*primary, b[0] as i64, b[1] as i64));
    mons.into_iter()
        .enumerate()
        .map(|(i, (_, b))| DisplayInfo { id: i as u32 + 1, width_pt: b[2], height_pt: b[3], scale: 1.0, origin: [b[0], b[1]] })
        .collect()
}

/// Region in global points to whole pixels (outward).
pub fn region_pixels(region: [f64; 4]) -> [i64; 4] {
    image::rect_to_pixels(region, [0.0, 0.0, 0.0, 0.0], 1.0)
}

/// The X11 `Capture` backend.
pub struct X11Capture {
    desktop: Arc<Desktop>,
    target: Option<TargetBinding>,
    rgb: Vec<u8>,
    last_luma: Option<Vec<u8>>,
    /// Long-edge cap in pixels (default [`image::MAX_EDGE`]).
    pub max_edge: u32,
    /// JPEG quality 0..100 (default [`image::JPEG_QUALITY`]).
    pub quality: u8,
}

impl X11Capture {
    /// `target` is the Private-mode binding (None for full screen). A
    /// Private-mode plan without a target is refused.
    pub fn new(desktop: Arc<Desktop>, target: Option<TargetBinding>) -> Self {
        X11Capture {
            desktop,
            target,
            rgb: Vec::new(),
            last_luma: None,
            max_edge: image::MAX_EDGE,
            quality: image::JPEG_QUALITY,
        }
    }

    pub fn desktop(&self) -> &Arc<Desktop> {
        &self.desktop
    }

    fn encode(&mut self, img: &Image, region: [f64; 4], owner: Option<TargetBinding>) -> Result<Frame, String> {
        let (fw, fh) = image::frame_size(region[2], region[3], 1.0, self.max_edge);
        let (w, h) = img.to_rgb(fw as usize, fh as usize, &mut self.rgb);
        self.last_luma = Some(image::luma_grid_rgb(&self.rgb, w, h));
        let jpeg = image::encode_jpeg(&self.rgb, w, h, self.quality)?;
        Ok(Frame { jpeg, width: w as u32, height: h as u32, owner })
    }

    fn private(&mut self, target: TargetBinding, plan: &CapturePlan, keep: &[[f64; 4]]) -> Result<Frame, String> {
        let windows = self.desktop.windows()?;
        let own = self.desktop.own_windows();
        let targets: Vec<&Window> =
            windows.iter().filter(|w| w.owner == Some(target) && w.on_screen && !own.is_own(w)).collect();
        if targets.is_empty() {
            return Err("private mode: the target has no window on screen, so no frame".into());
        }
        if ProcProbe.start_time(target.pid) != Some(target.start_time) {
            return Err("private mode: the target exited or its pid was reused".into());
        }
        let region = region_pixels(plan.region);
        let mut img = if self.desktop.compositing() {
            match self.desktop.compose_from_pixmaps(&targets, region) {
                Ok(img) => img,
                // e.g. the WM unredirected a full-screen window: the screen
                // then shows it directly, so the visible-parts mask is exact.
                Err(_) => self.desktop.root_masked_to_visible(&targets, region)?,
            }
        } else {
            self.desktop.root_masked_to_visible(&targets, region)?
        };
        let keep_px: Vec<[i64; 4]> = keep.iter().map(|r| image::rect_to_pixels(*r, plan.region, 1.0)).collect();
        img.mask_outside(&keep_px);
        self.encode(&img, plan.region, Some(target))
    }
}

impl Capture for X11Capture {
    fn displays(&self) -> Vec<DisplayInfo> {
        self.desktop.displays()
    }

    fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        self.desktop.display_bounds(display)
    }

    fn windows(&self) -> Vec<WindowInfo> {
        self.desktop.windows().map(|ws| wm::window_infos(&ws, self.desktop.own_windows())).unwrap_or_default()
    }

    fn grab(&mut self, _display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        match &plan.keep {
            Some(keep) => {
                let target = self.target.ok_or("private mode plan but no bound target: no frame")?;
                self.private(target, plan, keep)
            }
            None => {
                let region = region_pixels(plan.region);
                let mut img = self.desktop.root_image(region)?;
                if !self.desktop.own_windows().visible_to_capture() {
                    let windows = self.desktop.windows().unwrap_or_default();
                    let own: Vec<[i64; 4]> =
                        self.desktop.own_rects(&windows).iter().map(|r| image::rect_to_pixels(*r, plan.region, 1.0)).collect();
                    img.clear_rects(&own);
                }
                self.encode(&img, plan.region, None)
            }
        }
    }

    fn last_luma_grid(&self) -> Option<Vec<u8>> {
        self.last_luma.clone()
    }

    fn pointer(&self) -> Option<Point> {
        self.desktop.pointer()
    }

    fn frontmost(&self) -> Option<(TargetBinding, String)> {
        self.desktop.frontmost_with_name()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitors_become_displays_primary_first() {
        let d = displays_from_monitors(vec![(false, [0.0, 0.0, 1920.0, 1080.0]), (true, [1920.0, 0.0, 2560.0, 1440.0])]);
        assert_eq!(d[0].id, 1);
        assert_eq!(d[0].origin, [1920.0, 0.0]);
        assert_eq!((d[1].id, d[1].width_pt, d[1].scale), (2, 1920.0, 1.0));
    }

    #[test]
    fn covered_parts_of_the_target_are_masked() {
        // Target 0..6 x 0..2, another window covers x 2..4, a second target
        // window on top shows again at x 3..5 row 1.
        let layers = [Layer::Cover([0, 0, 8, 2]), Layer::Keep([0, 0, 6, 2]), Layer::Cover([2, 0, 2, 2]), Layer::Keep([3, 1, 2, 1])];
        let m = visibility_mask(8, 2, &layers);
        let rows: Vec<String> = m.chunks(8).map(|r| r.iter().map(|&b| if b == 1 { '#' } else { '.' }).collect()).collect();
        assert_eq!(rows, ["##..##..", "##.###.."]);
    }

    #[test]
    fn region_rounds_outward() {
        assert_eq!(region_pixels([92.0, 92.0, 616.0, 316.0]), [92, 92, 616, 316]);
        assert_eq!(region_pixels([0.5, 0.0, 10.0, 10.0]), [0, 0, 11, 10]);
    }
}
