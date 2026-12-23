//! Freefall client for Linux.
//!
//! The session, protocol, safety and privacy rules come from
//! `freefall-client-core`. This crate adds the Linux backends:
//!
//! - X11 ([`x11`]): displays from RandR; managed windows from EWMH with the
//!   owner's pid from the X server (X-Resource) plus the /proc start time
//!   ([`wm`]); full screen from the root window with Freefall's own windows
//!   blacked out; Private mode from the bound process's own window pixmaps
//!   (XComposite), or the root image masked to its uncovered parts. Frames
//!   are downscaled and JPEG-encoded by [`image`].
//! - Accessibility ([`a11y`]): AT-SPI over D-Bus, the target's application
//!   only, mapped by [`atspi`].
//! - Input ([`input`]): dry run only in this milestone; nothing is posted.
//! - User input ([`input_tap`]): XInput2 raw events for Esc twice and user
//!   takeover; the push-to-talk hotkey ([`hotkey`]) is a passive key grab.
//! - Wayland (the ScreenCast and RemoteDesktop portals) is future work:
//!   [`real_backends`] says so on a Wayland session.
//!
//! For the desktop app:
//!
//! ```no_run
//! # #[cfg(target_os = "linux")]
//! # fn demo() -> Result<(), String> {
//! use freefall_linux::{connect_desktop, real_backends_on, wm::OwnWindows};
//! let own = OwnWindows::new();            // this process's windows never show in frames
//! own.register(0x0420_0007);              // plus any window id the app wants hidden
//! let desktop = connect_desktop(own)?;    // Arc<Desktop>: displays, apps, frontmost
//! let apps = desktop.shareable_apps()?;   // the Private-mode picker
//! let target = apps.first().map(|a| a.binding);
//! let backends = real_backends_on(desktop.clone(), target);
//! let front = desktop.frontmost();        // for Client::send_state
//! # let _ = (backends, front);
//! # Ok(()) }
//! ```

pub mod atspi;
pub mod display;
pub mod image;
pub mod input;
pub mod proc;
pub mod wm;

#[cfg(target_os = "linux")]
pub mod a11y;
#[cfg(target_os = "linux")]
pub mod cli;
#[cfg(target_os = "linux")]
pub mod doctor;
#[cfg(target_os = "linux")]
pub mod hotkey;
#[cfg(target_os = "linux")]
pub mod input_tap;
#[cfg(target_os = "linux")]
pub mod x11;

use freefall_client_core::backend::Backends;

pub const CLIENT_NAME: &str = "freefall-linux/0.1";

/// Open the X11 desktop, or say why the real backends cannot run here.
#[cfg(target_os = "linux")]
pub fn connect_desktop(own: wm::OwnWindows) -> Result<std::sync::Arc<x11::Desktop>, String> {
    match display::detect(&|k| std::env::var(k).ok()) {
        display::DisplayServer::X11 => x11::Desktop::connect(own),
        display::DisplayServer::Wayland => Err("this is a Wayland session; the Linux client supports X11 only for now \
             (the ScreenCast portal is future work). Log in with \"GNOME on Xorg\", or run with --fake"
            .into()),
        display::DisplayServer::None => Err("no graphical session (DISPLAY is not set); run with --fake".into()),
    }
}

/// The real backends on an open desktop with a shared [`input_tap::AgentInputGuard`]
/// so XTEST input does not trigger `InputTap` user takeover.
#[cfg(target_os = "linux")]
pub fn real_backends_on_with_guard(
    desktop: std::sync::Arc<x11::Desktop>,
    target: Option<freefall_client_core::privacy::TargetBinding>,
    guard: input_tap::AgentInputGuard,
) -> Backends {
    let input_backend: Box<dyn freefall_client_core::backend::Input + Send> =
        match input::X11Input::connect(desktop.clone(), guard) {
            Ok(x) => Box::new(x),
            Err(_) => Box::new(input::DryRunInput),
        };
    Backends {
        capture: Box::new(x11::X11Capture::new(desktop, target)),
        ax: Box::new(a11y::AtspiAccessibility::new()),
        input: input_backend,
        probe: Box::new(proc::ProcProbe),
    }
}

/// The real backends on an open desktop. `target` is the Private-mode app
/// instance (None for full screen); capture refuses Private-mode plans
/// without it.
#[cfg(target_os = "linux")]
pub fn real_backends_on(
    desktop: std::sync::Arc<x11::Desktop>,
    target: Option<freefall_client_core::privacy::TargetBinding>,
) -> Backends {
    real_backends_on_with_guard(desktop, target, input_tap::AgentInputGuard::new())
}

/// The real backends for a full-screen session of this process.
pub fn real_backends() -> Result<Backends, String> {
    #[cfg(target_os = "linux")]
    {
        Ok(real_backends_on(connect_desktop(wm::OwnWindows::new())?, None))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("the Linux backends run on Linux only; run with --fake".into())
    }
}
