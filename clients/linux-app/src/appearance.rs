//! Desktop appearance detection (GNOME `color-scheme` and `enable-animations`,
//! default light).

use std::process::Command;

/// Returns `true` when the desktop prefers dark mode (`prefer-dark`).
pub fn detect_dark_mode() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
            && out.status.success()
        {
            let s = String::from_utf8_lossy(&out.stdout);
            if s.contains("prefer-dark") {
                return true;
            }
            if s.contains("prefer-light") || s.contains("default") {
                return false;
            }
        }
    }
    false
}

/// Returns `true` when reduced motion is requested (env `FREEFALL_REDUCE_MOTION=1`
/// or GNOME `enable-animations` is `false`).
pub fn detect_reduce_motion() -> bool {
    if std::env::var("FREEFALL_REDUCE_MOTION").ok().as_deref() == Some("1") {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "enable-animations"])
            .output()
            && out.status.success()
        {
            let s = String::from_utf8_lossy(&out.stdout);
            if s.trim() == "false" {
                return true;
            }
        }
    }
    false
}
