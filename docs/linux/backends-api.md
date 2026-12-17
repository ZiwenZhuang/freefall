# `freefall-linux` public API

Contract between `freefall-linux` (backends agent) and `freefall-linux-app` (app agent).
All X11 / D-Bus modules (`x11`, `a11y`, `input_tap`, `hotkey`, `doctor`, `cli`) are gated behind `#[cfg(target_os = "linux")]`. Pure modules (`wm`, `image`, `atspi`, `display`, `input`, `proc`) compile on every OS.

## Top-level entry points (`freefall_linux`)

```rust
pub const CLIENT_NAME: &str = "freefall-linux/0.1";

/// Open the X11 desktop (`$DISPLAY`). Returns a clear user-facing error on
/// Wayland or when `DISPLAY` is unset.
#[cfg(target_os = "linux")]
pub fn connect_desktop(own: wm::OwnWindows) -> Result<Arc<x11::Desktop>, String>;

/// Build `freefall_client_core::backend::Backends` on an open `Desktop`.
/// `target` is `Some(binding)` for Private mode, `None` for full screen.
/// Dry-run milestone: `input` is `DryRunInput` (`"x11-dryrun"`); `ax.act()` refuses.
#[cfg(target_os = "linux")]
pub fn real_backends_on(
    desktop: Arc<x11::Desktop>,
    target: Option<TargetBinding>,
) -> Backends;

/// Convenience: `connect_desktop(OwnWindows::new())` + `real_backends_on(..., None)`.
pub fn real_backends() -> Result<Backends, String>;
```

## Own windows (`freefall_linux::wm::OwnWindows`)

Cloneable, thread-safe handle shared between the app UI and `Desktop` / `X11Capture`:

```rust
impl OwnWindows {
    /// Tracks this process's pid (`std::process::id()`).
    pub fn new() -> Self;
    pub fn for_pid(pid: u32) -> Self;
    pub fn pid(&self) -> u32;

    /// Register / unregister an X11 window ID (e.g. from winit/eframe) so it is
    /// excluded from capture even if `_NET_WM_PID` is unset.
    pub fn register(&self, window: u32);
    pub fn unregister(&self, window: u32);
    pub fn registered(&self) -> Vec<u32>;

    /// "Let the model see Freefall" toggle (Settings > Privacy). Default: `false`.
    /// When `true`, full-screen capture does not black out Freefall's own windows.
    /// Private mode still never shares Freefall itself.
    pub fn set_visible_to_capture(&self, visible: bool);
    pub fn visible_to_capture(&self) -> bool;
}
```

## Desktop, displays, apps, frontmost, pointer (`freefall_linux::x11::Desktop`)

`Desktop` is `Send + Sync` (keep in `Arc<Desktop>`):

```rust
impl Desktop {
    pub fn connect(own: OwnWindows) -> Result<Arc<Desktop>, String>;
    pub fn own_windows(&self) -> &OwnWindows;

    /// RandR monitors, primary first, ids from 1, scale 1.0.
    pub fn displays(&self) -> Vec<DisplayInfo>;
    pub fn display_bounds(&self, display: u32) -> Option<[f64; 4]>;

    /// Shareable app instances (normal/dialog windows, deduped by `TargetBinding`,
    /// topmost first, excluding Freefall, desktops and docks) for the Private-mode picker.
    pub fn shareable_apps(&self) -> Result<Vec<AppInfo>, String>;

    /// Active window (`_NET_ACTIVE_WINDOW`) binding, or binding + app name.
    pub fn frontmost(&self) -> Option<TargetBinding>;
    pub fn frontmost_with_name(&self) -> Option<(TargetBinding, String)>;

    /// Current pointer location in global points (`QueryPointer` on root).
    pub fn pointer(&self) -> Option<Point>;

    pub fn compositing(&self) -> bool;
    pub fn has_server_pids(&self) -> bool;
    pub fn wm_name(&self) -> Option<String>;
}
```

`wm::AppInfo`:
```rust
pub struct AppInfo {
    pub binding: TargetBinding,
    /// `WM_CLASS` class (or instance, or `/proc/<pid>/comm`).
    pub name: String,
    /// Title of its topmost window.
    pub title: String,
    pub windows_on_screen: usize,
}
```

`X11Capture` implements `freefall_client_core::backend::Capture`, including:
- `last_luma_grid(&self) -> Option<Vec<u8>>` (256 × 160 luma grid for `FrameGate`)
- `pointer(&self) -> Option<Point>`
- `frontmost(&self) -> Option<(TargetBinding, String)>`

## Global input tap (`freefall_linux::input_tap`)

Listen-only XInput2 raw events on the root window (no grabs). Runs on a dedicated thread and shuts down cleanly on `Drop`:

```rust
pub const XK_ESCAPE: u32 = 0xff1b;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub super_key: bool,
}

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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapEvent {
    pub kind: TapEventKind,
    pub modifiers: Modifiers,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub t: f64,
}

impl TapEvent {
    pub fn is_escape_down(&self) -> bool;
    /// Direct conversion for `DriverHandle::user_input(ev.to_user_event())`.
    pub fn to_user_event(&self) -> freefall_client_core::safety::UserEvent;
}

pub struct InputTap { /* ... */ }
impl InputTap {
    pub fn start() -> Result<(Self, std::sync::mpsc::Receiver<TapEvent>), String>;
    pub fn stop(&mut self); // also called on Drop
}
```

## Push-to-talk hotkey (`freefall_linux::hotkey`)

Passive `XGrabKey` on the root window across all CapsLock/NumLock variants, with XKB detectable autorepeat + fallback filtering. Ungrabs and joins its thread on `Drop`:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed,
    Released,
}

pub struct HotkeyGrab { /* ... */ }
impl HotkeyGrab {
    /// Grab `Control+Space` on `$DISPLAY`.
    pub fn start_ctrl_space() -> Result<(Self, std::sync::mpsc::Receiver<HotkeyEvent>), String>;
    pub fn start(
        modifiers: x11rb::protocol::xproto::ModMask,
        keysym: u32,
    ) -> Result<(Self, std::sync::mpsc::Receiver<HotkeyEvent>), String>;
    pub fn stop(&mut self); // also called on Drop
}
```

## Doctor checks (`freefall_linux::doctor`)

Reusable by the app's Permissions / onboarding screen:

```rust
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
    pub fix: Option<String>,
    pub optional: bool,
}

pub fn toolkit_accessibility() -> Option<bool>;
pub fn secret_service_available() -> Result<bool, String>;
pub fn checks(brain_url: &str) -> Vec<Check>;
```

## Input backend (`freefall_linux::input`)

```rust
pub const DRY_RUN_INPUT: &str = "x11-dryrun";
pub struct DryRunInput; // implements Input; refuses Background and Drive modes
```
