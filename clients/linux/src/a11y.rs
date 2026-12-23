//! AT-SPI over D-Bus (zbus, blocking): the bound target's accessible tree,
//! nothing else.
//!
//! - The accessibility bus address comes from `org.a11y.Bus.GetAddress` on
//!   the session bus.
//! - Of the registry's applications, only the one whose D-Bus connection pid
//!   (`GetConnectionUnixProcessID`, told by the bus daemon, not the app) and
//!   /proc start time equal the target is walked. Children that live on
//!   another connection (embedded plugs) are not followed.
//! - Password text: neither its Text nor anything under it is read.
//! - The walk is bounded: node count, depth, children per node, a time
//!   budget, and a per-call timeout. Hidden subtrees (not SHOWING) and ones
//!   entirely outside the captured region are skipped.
//!
//! Acting (Action, EditableText, Component.GrabFocus) is not part of this
//! milestone: [`AtspiAccessibility::act`] refuses.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use freefall_client_core::backend::{Accessibility, AxAction};
use freefall_client_core::privacy::{AxNode, ProcessProbe, TargetBinding};
use freefall_client_core::protocol::AxElement;
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

use crate::atspi::{self, Accessible};
use crate::proc::ProcProbe;

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const ACTION: &str = "org.a11y.atspi.Action";
const COMPONENT: &str = "org.a11y.atspi.Component";
const EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
const TEXT: &str = "org.a11y.atspi.Text";
const REGISTRY: &str = "org.a11y.atspi.Registry";
const ROOT_PATH: &str = "/org/a11y/atspi/accessible/root";
/// AT-SPI StateType bits (first word of GetState).
const STATE_ENABLED: u32 = 8;
const STATE_SENSITIVE: u32 = 24;
const STATE_SHOWING: u32 = 25;
const STATE_VISIBLE: u32 = 30;
/// ATSPI_COORD_TYPE_SCREEN.
const COORD_SCREEN: u32 = 0;

/// Bounds of one tree walk.
#[derive(Debug, Clone, Copy)]
pub struct WalkLimits {
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_children: usize,
    pub budget: Duration,
    pub call_timeout: Duration,
    /// Longest text value read from a field, in chars.
    pub max_text: usize,
}

impl Default for WalkLimits {
    fn default() -> Self {
        // macOS walks at most 4000 nodes (AXSearch.collect).
        WalkLimits {
            max_nodes: 4000,
            max_depth: 48,
            max_children: 400,
            budget: Duration::from_millis(1500),
            call_timeout: Duration::from_millis(500),
            max_text: 200,
        }
    }
}

/// GetState's two words to (enabled, showing).
pub fn states(words: &[u32]) -> (bool, bool) {
    let w0 = words.first().copied().unwrap_or(0);
    let bit = |b: u32| w0 & (1 << b) != 0;
    (bit(STATE_ENABLED) || bit(STATE_SENSITIVE), bit(STATE_SHOWING) && bit(STATE_VISIBLE))
}

/// Screen extents to frame pixels for a frame that shows `region` (global
/// points) at `frame` size, clipped to the frame. Nothing usable (no
/// extents, empty, or outside the frame): `[-1, -1, 0, 0]`, which the
/// element table drops.
pub fn extent_to_frame(ext: Option<[i32; 4]>, region: [f64; 4], frame: [u32; 2]) -> [i64; 4] {
    const NONE: [i64; 4] = [-1, -1, 0, 0];
    let Some([x, y, w, h]) = ext else { return NONE };
    if w <= 1 || h <= 1 || region[2] <= 0.0 || region[3] <= 0.0 {
        return NONE;
    }
    let (sx, sy) = (frame[0] as f64 / region[2], frame[1] as f64 / region[3]);
    let fx0 = ((x as f64 - region[0]) * sx).round().max(0.0);
    let fy0 = ((y as f64 - region[1]) * sy).round().max(0.0);
    let fx1 = (((x + w) as f64 - region[0]) * sx).round().min(frame[0] as f64);
    let fy1 = (((y + h) as f64 - region[1]) * sy).round().min(frame[1] as f64);
    if fx1 <= fx0 || fy1 <= fy0 {
        return NONE;
    }
    [fx0 as i64, fy0 as i64, (fx1 - fx0) as i64, (fy1 - fy0) as i64]
}

/// An accessible as read from the bus, extents in screen coordinates.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawNode {
    pub path: String,
    pub role_name: String,
    pub name: String,
    pub description: String,
    pub text: Option<String>,
    pub enabled: bool,
    pub extents: Option<[i32; 4]>,
    pub children: Vec<RawNode>,
}

/// Map a raw tree to the core's nodes (frame pixels, owner = the app).
pub fn to_nodes(raw: &[RawNode], app: TargetBinding, region: [f64; 4], frame: [u32; 2]) -> Vec<AxNode> {
    fn conv(n: &RawNode, region: [f64; 4], frame: [u32; 2]) -> Accessible {
        Accessible {
            role_name: n.role_name.clone(),
            name: n.name.clone(),
            description: n.description.clone(),
            text: n.text.clone(),
            enabled: n.enabled,
            rect: extent_to_frame(n.extents, region, frame),
            children: n.children.iter().map(|c| conv(c, region, frame)).collect(),
        }
    }
    raw.iter().map(|n| atspi::to_ax(&conv(n, region, frame), app)).collect()
}

fn intersects(e: [i32; 4], region: [f64; 4]) -> bool {
    let (x0, y0, x1, y1) = (e[0] as f64, e[1] as f64, (e[0] + e[2]) as f64, (e[1] + e[3]) as f64);
    x1 > region[0] && y1 > region[1] && x0 < region[0] + region[2] && y0 < region[1] + region[3]
}

fn zerr(what: &str) -> impl Fn(zbus::Error) -> String + '_ {
    move |e| format!("at-spi {what}: {e}")
}

/// Connect to the accessibility bus.
pub fn connect_bus(call_timeout: Duration) -> Result<Connection, String> {
    let session = Connection::session().map_err(zerr("session bus"))?;
    let reply = session
        .call_method(Some("org.a11y.Bus"), "/org/a11y/bus", Some("org.a11y.Bus"), "GetAddress", &())
        .map_err(zerr("GetAddress"))?;
    let addr: String = reply.body().deserialize().map_err(|e| format!("at-spi GetAddress: {e}"))?;
    zbus::blocking::connection::Builder::address(addr.as_str())
        .map_err(zerr("bus address"))?
        .method_timeout(call_timeout)
        .build()
        .map_err(zerr("connect"))
}

/// One application on the accessibility bus.
#[derive(Debug, Clone, PartialEq)]
pub struct AppRef {
    pub bus_name: String,
    pub path: OwnedObjectPath,
    pub pid: u32,
}

/// Every registered application with its connection pid.
pub fn applications(bus: &Connection) -> Result<Vec<AppRef>, String> {
    let reply = bus.call_method(Some(REGISTRY), ROOT_PATH, Some(ACCESSIBLE), "GetChildren", &()).map_err(zerr("registry"))?;
    let apps: Vec<(String, OwnedObjectPath)> = reply.body().deserialize().map_err(|e| format!("at-spi registry: {e}"))?;
    Ok(apps
        .into_iter()
        .filter_map(|(bus_name, path)| {
            let pid: u32 = bus
                .call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "GetConnectionUnixProcessID",
                    &(bus_name.as_str(),),
                )
                .ok()?
                .body()
                .deserialize()
                .ok()?;
            Some(AppRef { bus_name, path, pid })
        })
        .collect())
}

/// The registered application of exactly this app instance.
pub fn find_app(bus: &Connection, target: TargetBinding, probe: &dyn ProcessProbe) -> Result<Option<AppRef>, String> {
    Ok(applications(bus)?
        .into_iter()
        .find(|a| a.pid == target.pid && probe.start_time(a.pid) == Some(target.start_time)))
}

struct Walk<'a> {
    bus: &'a Connection,
    app_bus: &'a str,
    limits: WalkLimits,
    region: Option<[f64; 4]>,
    deadline: Instant,
    nodes: usize,
    truncated: bool,
}

impl Walk<'_> {
    fn call<R: serde::de::DeserializeOwned + zbus::zvariant::Type, B: serde::Serialize + zbus::zvariant::DynamicType>(
        &self,
        path: &OwnedObjectPath,
        iface: &str,
        method: &str,
        body: &B,
    ) -> Option<R> {
        self.bus.call_method(Some(self.app_bus), path.as_str(), Some(iface), method, body).ok()?.body().deserialize().ok()
    }

    fn node(&mut self, path: &OwnedObjectPath, depth: usize) -> Option<RawNode> {
        if self.nodes >= self.limits.max_nodes || Instant::now() >= self.deadline {
            self.truncated = true;
            return None;
        }
        self.nodes += 1;
        let role_name: String = self.call(path, ACCESSIBLE, "GetRoleName", &())?;
        let state: Vec<u32> = self.call(path, ACCESSIBLE, "GetState", &()).unwrap_or_default();
        let (enabled, showing) = states(&state);
        // The application node itself is never SHOWING; its windows are.
        if depth > 0 && !showing {
            return None;
        }
        let props: HashMap<String, OwnedValue> = self
            .call(path, "org.freedesktop.DBus.Properties", "GetAll", &(ACCESSIBLE,))
            .unwrap_or_default();
        let s = |k: &str| props.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
        let child_count = props.get("ChildCount").and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
        let extents: Option<[i32; 4]> = if depth > 0 {
            self.call::<(i32, i32, i32, i32), _>(path, COMPONENT, "GetExtents", &(COORD_SCREEN,)).map(|(x, y, w, h)| [x, y, w, h])
        } else {
            None
        };
        if let (Some(e), Some(region)) = (extents, self.region)
            && e[2] > 0
            && e[3] > 0
            && !intersects(e, region)
        {
            return None; // entirely outside the frame: nothing in it is listed
        }
        let (role, secure) = atspi::role(&role_name);
        let mut n = RawNode {
            path: path.as_str().to_string(),
            role_name,
            name: s("Name"),
            description: s("Description"),
            enabled,
            extents,
            ..Default::default()
        };
        if secure {
            return Some(n); // password text: no Text, no children
        }
        if role == "field" {
            let text: Option<String> = self.call(path, TEXT, "GetText", &(0i32, -1i32));
            n.text = text.map(|t| t.chars().take(self.limits.max_text).collect()).filter(|t: &String| !t.is_empty());
        }
        if child_count > 0 && depth < self.limits.max_depth {
            let kids: Vec<(String, OwnedObjectPath)> = self.call(path, ACCESSIBLE, "GetChildren", &()).unwrap_or_default();
            if kids.len() > self.limits.max_children {
                self.truncated = true;
            }
            for (bus, kid) in kids.into_iter().take(self.limits.max_children) {
                if bus != self.app_bus {
                    continue; // another connection: not the target's
                }
                if let Some(c) = self.node(&kid, depth + 1) {
                    n.children.push(c);
                }
            }
        }
        Some(n)
    }
}

/// Walk one application's tree (its windows, with screen extents).
/// `region` (global points) prunes subtrees that are entirely outside it.
/// Returns the windows and whether a limit cut the walk short.
pub fn read_app(bus: &Connection, app: &AppRef, region: Option<[f64; 4]>, limits: WalkLimits) -> (Vec<RawNode>, bool) {
    let mut w = Walk { bus, app_bus: &app.bus_name, limits, region, deadline: Instant::now() + limits.budget, nodes: 0, truncated: false };
    let roots = w.node(&app.path, 0).map(|n| n.children).unwrap_or_default();
    (roots, w.truncated)
}

/// The AT-SPI `Accessibility` backend. Connects lazily and reconnects after
/// a bus error; no accessibility (bus down, app not accessible) means an
/// empty tree, never another app's.
pub struct AtspiAccessibility {
    bus: Option<Connection>,
    pub limits: WalkLimits,
    last_error: Option<String>,
    last_truncated: bool,
    last_region: Option<[f64; 4]>,
    last_frame: Option<[u32; 2]>,
}

impl Default for AtspiAccessibility {
    fn default() -> Self {
        Self::new()
    }
}

impl AtspiAccessibility {
    pub fn new() -> Self {
        AtspiAccessibility {
            bus: None,
            limits: WalkLimits::default(),
            last_error: None,
            last_truncated: false,
            last_region: None,
            last_frame: None,
        }
    }

    /// Why the last read came back empty, if it failed (local only).
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Whether a walk limit cut the last read short.
    pub fn last_truncated(&self) -> bool {
        self.last_truncated
    }

    fn bus(&mut self) -> Result<&Connection, String> {
        if self.bus.is_none() {
            self.bus = Some(connect_bus(self.limits.call_timeout)?);
        }
        Ok(self.bus.as_ref().expect("connected"))
    }

    /// The target's raw tree (screen extents), or an error saying why not.
    pub fn read(&mut self, target: TargetBinding, region: Option<[f64; 4]>) -> Result<Vec<RawNode>, String> {
        let limits = self.limits;
        let found = {
            let bus = self.bus()?;
            find_app(bus, target, &ProcProbe)
        };
        let app = match found {
            Ok(Some(app)) => app,
            Ok(None) => return Err(format!("pid {} is not on the accessibility bus (not an accessible app, or accessibility is off)", target.pid)),
            Err(e) => {
                self.bus = None; // reconnect next time
                return Err(e);
            }
        };
        let (roots, truncated) = read_app(self.bus()?, &app, region, limits);
        self.last_truncated = truncated;
        Ok(roots)
    }
}

/// Find the first non-secure `RawNode` matching `element`'s role, name/label, and frame rect.
fn find_matching_node<'a>(
    nodes: &'a [RawNode],
    element: &AxElement,
    region: [f64; 4],
    frame: [u32; 2],
) -> Option<&'a RawNode> {
    for n in nodes {
        let (role, secure) = atspi::role(&n.role_name);
        if secure {
            continue;
        }
        let rect = extent_to_frame(n.extents, region, frame);
        let title_opt = (!n.name.trim().is_empty()).then_some(n.name.trim());
        let label_opt = (!n.description.trim().is_empty()).then_some(n.description.trim());
        let name_matches = element.title.as_deref().map(str::trim) == title_opt
            && element.label.as_deref().map(str::trim) == label_opt;
        let rect_matches = rect[2] > 0
            && (rect[0] - element.x).abs() <= 2
            && (rect[1] - element.y).abs() <= 2
            && (rect[2] - element.w).abs() <= 2
            && (rect[3] - element.h).abs() <= 2;
        if role == element.role && name_matches && rect_matches && !n.path.is_empty() {
            return Some(n);
        }
        if let Some(found) = find_matching_node(&n.children, element, region, frame) {
            return Some(found);
        }
    }
    None
}

impl Accessibility for AtspiAccessibility {
    fn tree(&mut self, target: TargetBinding, region: [f64; 4], frame: [u32; 2]) -> Result<Vec<AxNode>, String> {
        self.last_region = Some(region);
        self.last_frame = Some(frame);
        match self.read(target, Some(region)) {
            Ok(raw) => {
                self.last_error = None;
                Ok(to_nodes(&raw, target, region, frame))
            }
            Err(e) => {
                self.last_error = Some(e);
                Ok(Vec::new())
            }
        }
    }

    fn act(&mut self, target: TargetBinding, element: &AxElement, action: &AxAction) -> Result<&'static str, String> {
        let (Some(region), Some(frame)) = (self.last_region, self.last_frame) else {
            return Err("no_frame_mapping".into());
        };
        let limits = self.limits;
        let app = {
            let bus = self.bus()?;
            find_app(bus, target, &ProcProbe)?
                .ok_or_else(|| format!("target pid {} is not on the accessibility bus", target.pid))?
        };
        let (roots, _) = read_app(self.bus()?, &app, Some(region), limits);
        let node = find_matching_node(&roots, element, region, frame)
            .ok_or_else(|| "stale_target".to_string())?;
        let (_, secure) = atspi::role(&node.role_name);
        if secure {
            return Err("refused: password or secure field".into());
        }
        let path = node.path.clone();
        let bus = self.bus()?;
        match action {
            AxAction::Press => {
                if bus
                    .call_method(Some(app.bus_name.as_str()), path.as_str(), Some(ACTION), "DoAction", &(0i32,))
                    .is_ok()
                {
                    return Ok("at-spi");
                }
                bus.call_method(Some(app.bus_name.as_str()), path.as_str(), Some(COMPONENT), "GrabFocus", &())
                    .map_err(zerr("Action.DoAction/GrabFocus"))?;
                Ok("at-spi")
            }
            AxAction::Focus => {
                bus.call_method(Some(app.bus_name.as_str()), path.as_str(), Some(COMPONENT), "GrabFocus", &())
                    .map_err(zerr("Component.GrabFocus"))?;
                Ok("at-spi")
            }
            AxAction::Insert(text) => {
                let _ = bus.call_method(Some(app.bus_name.as_str()), path.as_str(), Some(COMPONENT), "GrabFocus", &());
                let pos: i32 = bus
                    .call_method(Some(app.bus_name.as_str()), path.as_str(), Some(TEXT), "GetCharacterCount", &())
                    .ok()
                    .and_then(|r| r.body().deserialize().ok())
                    .unwrap_or(0);
                let len = text.chars().count().min(i32::MAX as usize) as i32;
                bus.call_method(
                    Some(app.bus_name.as_str()),
                    path.as_str(),
                    Some(EDITABLE_TEXT),
                    "InsertText",
                    &(pos, text.as_str(), len),
                )
                .map_err(zerr("EditableText.InsertText"))?;
                Ok("at-spi")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::privacy::element_table;

    #[test]
    fn state_bits() {
        let w = (1 << STATE_ENABLED) | (1 << STATE_SHOWING) | (1 << STATE_VISIBLE);
        assert_eq!(states(&[w, 0]), (true, true));
        assert_eq!(states(&[1 << STATE_SENSITIVE]), (true, false));
        assert_eq!(states(&[]), (false, false));
    }

    #[test]
    fn extents_map_to_frame_pixels() {
        // Full 3840x2160 screen in a 1280x720 frame.
        let region = [0.0, 0.0, 3840.0, 2160.0];
        assert_eq!(extent_to_frame(Some([300, 600, 150, 60]), region, [1280, 720]), [100, 200, 50, 20]);
        // Private-mode region offset, 1:1.
        let region = [92.0, 92.0, 616.0, 316.0];
        assert_eq!(extent_to_frame(Some([100, 100, 50, 20]), region, [616, 316]), [8, 8, 50, 20]);
        // Clipped at the frame edge, dropped when outside or empty.
        assert_eq!(extent_to_frame(Some([80, 100, 50, 20]), region, [616, 316]), [0, 8, 38, 20]);
        assert_eq!(extent_to_frame(Some([2000, 100, 50, 20]), region, [616, 316]), [-1, -1, 0, 0]);
        assert_eq!(extent_to_frame(Some([100, 100, 0, 20]), region, [616, 316]), [-1, -1, 0, 0]);
        assert_eq!(extent_to_frame(None, region, [616, 316]), [-1, -1, 0, 0]);
    }

    #[test]
    fn raw_tree_maps_to_the_element_table() {
        let app = TargetBinding { pid: 5, start_time: 6 };
        let node = |role: &str, name: &str, ext| RawNode { role_name: role.into(), name: name.into(), enabled: true, extents: ext, ..Default::default() };
        let mut win = node("frame", "Editor", Some([100, 100, 400, 300]));
        let mut pw = node("password text", "Password", Some([110, 150, 200, 20]));
        pw.text = Some("never".into());
        let mut entry = node("text", "Search", Some([110, 120, 200, 20]));
        entry.text = Some("hello".into());
        win.children = vec![entry, pw, node("push button", "Save", Some([400, 360, 80, 24])), node("push button", "Ghost", None)];
        let region = [92.0, 92.0, 616.0, 316.0];
        let nodes = to_nodes(&[win], app, region, [616, 316]);
        let (table, _) = element_table(&nodes, app, [616, 316]);
        let got: Vec<_> = table.iter().map(|e| (e.title.clone().unwrap(), e.value.clone(), [e.x, e.y, e.w, e.h])).collect();
        assert_eq!(
            got,
            [("Search".to_string(), Some("hello".to_string()), [18, 28, 200, 20]), ("Save".to_string(), None, [308, 268, 80, 24])]
        );
    }

    #[test]
    fn region_pruning() {
        assert!(intersects([0, 0, 10, 10], [5.0, 5.0, 10.0, 10.0]));
        assert!(!intersects([0, 0, 5, 5], [5.0, 5.0, 10.0, 10.0]));
    }

    #[test]
    fn act_requires_prior_frame_mapping_and_skips_password_nodes() {
        let mut ax = AtspiAccessibility::new();
        let el = AxElement {
            n: Some(3),
            role: "button".into(),
            title: Some("Save".into()),
            label: None,
            placeholder: None,
            id: None,
            value: None,
            enabled: Some(true),
            x: 10,
            y: 20,
            w: 80,
            h: 24,
        };
        let e = ax.act(TargetBinding { pid: 1, start_time: 1 }, &el, &AxAction::Press).unwrap_err();
        assert_eq!(e, "no_frame_mapping");

        // Matching helper finds normal button and skips password fields.
        let region = [0.0, 0.0, 1000.0, 1000.0];
        let frame = [1000, 1000];
        let pw = RawNode {
            path: "/org/a11y/pw".into(),
            role_name: "password text".into(),
            name: "Save".into(),
            enabled: true,
            extents: Some([10, 20, 80, 24]),
            ..Default::default()
        };
        let btn = RawNode {
            path: "/org/a11y/btn".into(),
            role_name: "push button".into(),
            name: "Save".into(),
            enabled: true,
            extents: Some([10, 20, 80, 24]),
            ..Default::default()
        };
        assert_eq!(find_matching_node(&[pw], &el, region, frame), None);
        assert_eq!(find_matching_node(&[btn], &el, region, frame).map(|n| n.path.as_str()), Some("/org/a11y/btn"));
    }
}
