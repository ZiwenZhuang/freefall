//! Linux permission/readiness checks and `PermissionAdvance` state machine
//! (port of `C/PermissionAdvance.swift` and `PermissionsModel` in `AppState.swift`).

use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PermissionPane {
    Microphone,
    Screen,
    Accessibility,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PermissionsState {
    pub microphone: bool,
    pub screen: bool,
    pub accessibility: bool,
}

impl PermissionsState {
    pub fn is_granted(&self, pane: PermissionPane) -> bool {
        match pane {
            PermissionPane::Microphone => self.microphone,
            PermissionPane::Screen => self.screen,
            PermissionPane::Accessibility => self.accessibility,
        }
    }
}

/// Check Linux readiness for Microphone (`pw-record`), Screen (X11), and Accessibility (AT-SPI).
pub fn poll_permissions() -> PermissionsState {
    #[cfg(target_os = "linux")]
    {
        PermissionsState {
            microphone: has_executable("pw-record"),
            screen: x11_capture_available(),
            accessibility: atspi_enabled(),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        PermissionsState::default()
    }
}

/// Attempt to enable or open settings for the given permission pane on Linux.
pub fn open_permission_settings(pane: PermissionPane) {
    #[cfg(target_os = "linux")]
    {
        match pane {
            PermissionPane::Accessibility => {
                // Enable GNOME toolkit accessibility directly so AT-SPI activates immediately.
                let _ = Command::new("gsettings")
                    .args(["set", "org.gnome.desktop.interface", "toolkit-accessibility", "true"])
                    .status();
                spawn_detached("gnome-control-center", &["universal-access"]);
            }
            PermissionPane::Microphone => {
                spawn_detached("gnome-control-center", &["sound"]);
            }
            PermissionPane::Screen => {
                spawn_detached("gnome-control-center", &["privacy"]);
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pane;
    }
}

#[cfg(target_os = "linux")]
fn spawn_detached(prog: &str, args: &[&str]) {
    let _ = Command::new(prog)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

#[cfg(target_os = "linux")]
fn has_executable(name: &str) -> bool {
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    path.split(':')
        .map(|dir| std::path::Path::new(dir).join(name))
        .any(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn x11_capture_available() -> bool {
    if std::env::var("DISPLAY").ok().filter(|s| !s.is_empty()).is_none() {
        return false;
    }
    x11rb::connect(None).is_ok()
}

#[cfg(target_os = "linux")]
fn atspi_enabled() -> bool {
    if let Some(enabled) = freefall_linux::doctor::toolkit_accessibility() {
        return enabled;
    }
    if let Ok(conn) = zbus::blocking::Connection::session()
        && let Ok(proxy) = zbus::blocking::Proxy::new(
            &conn,
            "org.a11y.Bus",
            "/org/a11y/bus",
            "org.freedesktop.DBus.Properties",
        )
        && let Ok(val) = proxy.call::<_, _, zbus::zvariant::OwnedValue>(
            "Get",
            &("org.a11y.Status", "IsEnabled"),
        )
        && let Ok(b) = bool::try_from(val)
    {
        return b;
    }
    false
}

/// Auto-advance helper for onboarding permission pages (`C/PermissionAdvance.swift`):
/// when a page's permission transitions from false -> true, schedules an advance
/// 600 ms later; cancels if the page changes or the permission is revoked.
#[derive(Clone, Debug, Default)]
pub struct PermissionAdvance {
    tracked_page: Option<PermissionPane>,
    was_granted: bool,
    advance_at: Option<f64>,
}

impl PermissionAdvance {
    pub const DELAY_SECS: f64 = 0.6;

    /// Update with current page and grant state. Returns `true` when it is time to advance.
    pub fn update(&mut self, page: Option<PermissionPane>, granted: bool, now: f64) -> bool {
        if page != self.tracked_page {
            self.tracked_page = page;
            self.was_granted = granted;
            self.advance_at = None;
            return false;
        }
        if page.is_none() {
            return false;
        }
        if !granted {
            self.was_granted = false;
            self.advance_at = None;
            return false;
        }
        if !self.was_granted && granted {
            self.was_granted = true;
            self.advance_at = Some(now + Self::DELAY_SECS);
            return false;
        }
        if let Some(at) = self.advance_at
            && now >= at
        {
            self.advance_at = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_advance_waits_600ms_and_never_skips_or_advances_on_revoke() {
        let mut pa = PermissionAdvance::default();
        // Already granted on arrival -> does not auto-skip.
        assert!(!pa.update(Some(PermissionPane::Microphone), true, 0.0));
        assert!(!pa.update(Some(PermissionPane::Microphone), true, 1.0));

        // Transition on Screen page: false -> true -> wait 600 ms -> advance.
        assert!(!pa.update(Some(PermissionPane::Screen), false, 2.0));
        assert!(!pa.update(Some(PermissionPane::Screen), true, 2.5));
        assert!(!pa.update(Some(PermissionPane::Screen), true, 3.0));
        assert!(pa.update(Some(PermissionPane::Screen), true, 3.15));

        // Revoke cancels scheduled advance.
        assert!(!pa.update(Some(PermissionPane::Accessibility), false, 4.0));
        assert!(!pa.update(Some(PermissionPane::Accessibility), true, 4.5));
        assert!(!pa.update(Some(PermissionPane::Accessibility), false, 4.8));
        assert!(!pa.update(Some(PermissionPane::Accessibility), true, 5.2));
        assert!(!pa.update(Some(PermissionPane::Accessibility), true, 5.5));
        assert!(pa.update(Some(PermissionPane::Accessibility), true, 5.85));
    }
}
