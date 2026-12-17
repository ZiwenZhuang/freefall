//! `freefall-linux doctor`: what works on this desktop, and what to do about
//! what does not, in plain words.

use std::process::Command;
use std::time::{Duration, Instant};

use freefall_client_core::protocol::DEFAULT_BRAIN_URL;
use freefall_client_core::transport::WsTransport;

use crate::display::{self, DisplayServer};
use crate::wm::OwnWindows;

/// One check: passed, a summary, and how to fix it when it did not pass.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
    pub fix: Option<String>,
    /// Failing it does not stop the client (e.g. Xvfb for tests only).
    pub optional: bool,
}

fn check(name: &'static str, ok: bool, detail: impl Into<String>, fix: Option<&str>) -> Check {
    Check { name, ok, detail: detail.into(), fix: if ok { None } else { fix.map(str::to_string) }, optional: false }
}

fn on_path(bin: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(bin)).find(|p| p.is_file()).map(|p| p.display().to_string())
}

/// `gsettings get org.gnome.desktop.interface toolkit-accessibility`.
pub fn toolkit_accessibility() -> Option<bool> {
    let out = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "toolkit-accessibility"]).output().ok()?;
    match String::from_utf8_lossy(&out.stdout).trim() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// Check whether the Secret Service (`org.freedesktop.secrets`) is running or
/// activatable on the session D-Bus.
pub fn secret_service_available() -> Result<bool, String> {
    let conn = zbus::blocking::Connection::session().map_err(|e| format!("session bus: {e}"))?;
    let owned: bool = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "NameHasOwner",
            &("org.freedesktop.secrets",),
        )
        .map_err(|e| format!("NameHasOwner: {e}"))?
        .body()
        .deserialize()
        .map_err(|e| format!("NameHasOwner reply: {e}"))?;
    if owned {
        return Ok(true);
    }
    let activatable: Vec<String> = conn
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListActivatableNames",
            &(),
        )
        .map_err(|e| format!("ListActivatableNames: {e}"))?
        .body()
        .deserialize()
        .map_err(|e| format!("ListActivatableNames reply: {e}"))?;
    Ok(activatable.iter().any(|n| n == "org.freedesktop.secrets"))
}

/// Every check, in order.
pub fn checks(brain_url: &str) -> Vec<Check> {
    let mut out = Vec::new();
    let server = display::detect(&|k| std::env::var(k).ok());
    let server_ok = server == DisplayServer::X11;
    out.push(check(
        "display server",
        server_ok,
        match server {
            DisplayServer::X11 => format!("X11 (DISPLAY={})", std::env::var("DISPLAY").unwrap_or_default()),
            DisplayServer::Wayland => "Wayland: not supported yet (the ScreenCast portal is future work)".into(),
            DisplayServer::None => "no graphical session (DISPLAY is not set)".into(),
        },
        Some(match server {
            DisplayServer::Wayland => "log out and pick \"GNOME on Xorg\" (gear icon on the login screen), or run with --fake",
            _ => "run inside an X11 desktop session, or with --fake",
        }),
    ));
    if server_ok {
        match crate::x11::Desktop::connect(OwnWindows::new()) {
            Ok(d) => {
                let ds = d.displays();
                let summary: Vec<String> =
                    ds.iter().map(|d| format!("#{} {}x{}+{}+{}", d.id, d.width_pt, d.height_pt, d.origin[0], d.origin[1])).collect();
                out.push(check("displays", !ds.is_empty(), summary.join(", "), Some("no monitor reported by RandR")));
                let wm = d.wm_name().unwrap_or_else(|| "none".into());
                match d.windows() {
                    Ok(ws) => {
                        let on = ws.iter().filter(|w| w.on_screen).count();
                        let owned = ws.iter().filter(|w| w.owner.is_some()).count();
                        out.push(check(
                            "windows",
                            !ws.is_empty(),
                            format!("{} managed ({on} on screen, {owned} with a known process), window manager: {wm}", ws.len()),
                            Some("no window list (_NET_CLIENT_LIST_STACKING): run an EWMH window manager such as GNOME Shell"),
                        ));
                    }
                    Err(e) => out.push(check("windows", false, e, Some("the window manager does not publish a window list"))),
                }
                out.push(check(
                    "process of each window",
                    d.has_server_pids(),
                    if d.has_server_pids() { "told by the X server (X-Resource)" } else { "from _NET_WM_PID only (no X-Resource)" },
                    Some("Private mode then trusts what each app says about itself; use an X server with the X-Resource extension"),
                ));
                let comp = d.compositing();
                let mut c = check(
                    "private mode capture",
                    comp,
                    if comp { "per window, from each window's own pixmap (compositing on)" } else { "root image masked to the target's uncovered parts" },
                    Some("works, but parts of the target covered by other windows are black; a compositing window manager captures them"),
                );
                c.optional = true;
                out.push(c);
                match d.frontmost() {
                    Some(b) => out.push(check("frontmost app", true, format!("pid {}", b.pid), None)),
                    None => {
                        let mut c = check("frontmost app", false, "unknown", Some("the window manager does not set _NET_ACTIVE_WINDOW"));
                        c.optional = true;
                        out.push(c);
                    }
                }
            }
            Err(e) => out.push(check("displays", false, e, Some("check DISPLAY and that this user may open it (xhost / XAUTHORITY)"))),
        }
    }
    // Accessibility.
    let t0 = Instant::now();
    match crate::a11y::connect_bus(Duration::from_secs(2)).and_then(|bus| crate::a11y::applications(&bus)) {
        Ok(apps) => out.push(check(
            "accessibility bus",
            true,
            format!("reachable, {} accessible apps ({} ms)", apps.len(), t0.elapsed().as_millis()),
            None,
        )),
        Err(e) => out.push(check(
            "accessibility bus",
            false,
            e,
            Some("install at-spi2-core and start it with your session (it normally starts with GNOME, KDE and XFCE)"),
        )),
    }
    match toolkit_accessibility() {
        Some(on) => out.push(check(
            "toolkit accessibility",
            on,
            if on { "on (GTK apps export their elements)".to_string() } else { "off: some apps do not export their elements".to_string() },
            Some("gsettings set org.gnome.desktop.interface toolkit-accessibility true   (then restart the apps)"),
        )),
        None => {
            let mut c = check("toolkit accessibility", false, "unknown (no gsettings)", Some("enable assistive technologies in your desktop settings"));
            c.optional = true;
            out.push(c);
        }
    }
    let qt = std::env::var("QT_ACCESSIBILITY").is_ok_and(|v| v == "1") || std::env::var("QT_LINUX_ACCESSIBILITY_ALWAYS_ON").is_ok_and(|v| v == "1");
    let mut c = check(
        "Qt and Chromium apps",
        qt,
        if qt { "QT_ACCESSIBILITY=1 is set" } else { "QT_ACCESSIBILITY is not set" },
        Some("Qt apps: export QT_ACCESSIBILITY=1 in your session (e.g. ~/.profile). Chromium/Electron apps: start them with --force-renderer-accessibility"),
    );
    c.optional = true;
    out.push(c);
    // Audio, speech and keyring (used by the desktop app; optional for CLI dry runs).
    let pw_rec = on_path("pw-record");
    let pw_play = on_path("pw-play");
    let mut c = check(
        "PipeWire audio",
        pw_rec.is_some() && pw_play.is_some(),
        match (&pw_rec, &pw_play) {
            (Some(r), Some(p)) => format!("pw-record ({r}), pw-play ({p})"),
            (Some(_), None) => "pw-record found, pw-play missing".into(),
            (None, Some(_)) => "pw-play found, pw-record missing".into(),
            (None, None) => "pw-record and pw-play not installed".into(),
        },
        Some("for voice input and Live audio: install pipewire-audio-client-libraries / pipewire-bin"),
    );
    c.optional = true;
    out.push(c);

    let spd = on_path("spd-say");
    let mut c = check(
        "spoken replies",
        spd.is_some(),
        spd.map(|p| format!("spd-say ({p})")).unwrap_or_else(|| "spd-say not installed".into()),
        Some("for on-device spoken replies: install speech-dispatcher"),
    );
    c.optional = true;
    out.push(c);

    let mut c = match secret_service_available() {
        Ok(true) => check("Secret Service", true, "org.freedesktop.secrets available on session D-Bus", None),
        Ok(false) => check(
            "Secret Service",
            false,
            "org.freedesktop.secrets not running or activatable",
            Some("install and start gnome-keyring or KWallet so API keys can be stored safely"),
        ),
        Err(e) => check(
            "Secret Service",
            false,
            e,
            Some("start a D-Bus session with gnome-keyring or KWallet for API key storage"),
        ),
    };
    c.optional = true;
    out.push(c);

    // The brain.
    match WsTransport::connect(brain_url, Duration::from_secs(2)) {
        Ok(_) => out.push(check("brain", true, format!("reachable at {brain_url}"), None)),
        Err(e) => {
            let mut c = check("brain", false, format!("{brain_url}: {e}"), Some("start it: make brain   (or .venv/bin/python -m freefall.cli serve)"));
            c.optional = true;
            out.push(c);
        }
    }
    // End-to-end tests.
    let xvfb = on_path("Xvfb");
    let mut c = check(
        "Xvfb (end-to-end tests)",
        xvfb.is_some(),
        xvfb.unwrap_or_else(|| "not installed".into()),
        Some("only for the end-to-end tests: sudo apt install xvfb at-spi2-core"),
    );
    c.optional = true;
    out.push(c);
    out
}

/// Print the checks; exit 0 when every required one passed, else 1.
pub fn run() -> i32 {
    let url = std::env::var("FREEFALL_BRAIN_URL").unwrap_or_else(|_| DEFAULT_BRAIN_URL.to_string());
    let all = checks(&url);
    for c in &all {
        let mark = if c.ok { "ok  " } else if c.optional { "note" } else { "FAIL" };
        println!("[{mark}] {:<24} {}", c.name, c.detail);
        if let Some(fix) = &c.fix {
            println!("       fix: {fix}");
        }
    }
    let failed = all.iter().filter(|c| !c.ok && !c.optional).count();
    if failed == 0 {
        println!("\nReady: full-screen capture and dry runs work on this desktop.");
        0
    } else {
        println!("\n{failed} required check(s) failed.");
        1
    }
}
