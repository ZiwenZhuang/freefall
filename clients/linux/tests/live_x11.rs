//! Live X11 + AT-SPI integration tests. Marked `#[ignore]` so `cargo test` stays
//! hermetic on headless CI; run on an X11 desktop with:
//! `cargo test --locked --manifest-path clients/Cargo.toml -p freefall-linux -- --ignored`

#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use freefall_client_core::backend::{Accessibility, Capture};
use freefall_client_core::frame_gate::{COLS, ROWS};
use freefall_client_core::privacy::{self, CaptureScope, TargetBinding};
use freefall_linux::a11y::{AtspiAccessibility, WalkLimits};
use freefall_linux::hotkey::HotkeyGrab;
use freefall_linux::input_tap::InputTap;
use freefall_linux::wm::OwnWindows;
use freefall_linux::x11::{Desktop, X11Capture};

#[test]
#[ignore = "requires a live X11 display"]
fn live_desktop_displays_windows_pointer_and_capture() {
    let own = OwnWindows::new();
    let desktop = Desktop::connect(own.clone()).expect("connect to live X11");
    let displays = desktop.displays();
    assert!(!displays.is_empty(), "at least one RandR display");
    let bounds = desktop.display_bounds(1).expect("display 1 bounds");
    assert!(bounds[2] > 0.0 && bounds[3] > 0.0);

    let ptr = desktop.pointer().expect("query_pointer");
    assert!(ptr.x.is_finite() && ptr.y.is_finite());

    let mut cap = X11Capture::new(desktop.clone(), None);
    let plan = privacy::plan_capture(&CaptureScope::FullScreen { display: 1 }, bounds, &cap.windows())
        .expect("full-screen capture plan");
    let t0 = Instant::now();
    let frame = cap.grab(1, &plan).expect("grab full-screen frame");
    let elapsed = t0.elapsed();
    assert_eq!(&frame.jpeg[..2], [0xff, 0xd8], "valid JPEG SOI");
    assert!(frame.width > 0 && frame.height > 0);
    assert!(frame.owner.is_none());
    let grid = cap.last_luma_grid().expect("luma grid populated");
    assert_eq!(grid.len(), COLS * ROWS);
    eprintln!("live full-screen grab: {}x{}, {} KB in {} ms", frame.width, frame.height, frame.jpeg.len() / 1024, elapsed.as_millis());

    // Toggle "Let the model see Freefall" and grab again.
    own.set_visible_to_capture(true);
    let frame2 = cap.grab(1, &plan).expect("grab with own visible");
    assert_eq!(&frame2.jpeg[..2], [0xff, 0xd8]);
}

#[test]
#[ignore = "requires a live X11 display"]
fn live_private_mode_capture_and_fail_closed() {
    let desktop = Desktop::connect(OwnWindows::new()).expect("connect to live X11");
    let bounds = desktop.display_bounds(1).expect("display 1 bounds");
    let apps = desktop.shareable_apps().expect("shareable apps");

    // Fail closed: bogus target binding must never produce a frame.
    let bogus = TargetBinding { pid: 999_999, start_time: 12345 };
    let mut bad_cap = X11Capture::new(desktop.clone(), Some(bogus));
    let bogus_plan = privacy::CapturePlan {
        region: bounds,
        keep: Some(vec![[0.0, 0.0, 100.0, 100.0]]),
        windows: Some(1),
    };
    assert!(bad_cap.grab(1, &bogus_plan).is_err(), "bogus target must fail closed");

    // If a shareable app is on screen, capture it in Private mode.
    if let Some(app) = apps.iter().find(|a| a.windows_on_screen > 0) {
        let scope = CaptureScope::Private { display: 1, binding: app.binding, name: app.name.clone() };
        let mut cap = X11Capture::new(desktop.clone(), Some(app.binding));
        let ws = cap.windows();
        if let Ok(plan) = privacy::plan_capture(&scope, bounds, &ws) {
            let frame = cap.grab(1, &plan).expect("private mode grab");
            assert_eq!(frame.owner, Some(app.binding));
            assert_eq!(&frame.jpeg[..2], [0xff, 0xd8]);
            eprintln!("live private grab of {} (pid {}): {}x{}, {} KB", app.name, app.binding.pid, frame.width, frame.height, frame.jpeg.len() / 1024);
        }
    }
}

#[test]
#[ignore = "requires a live AT-SPI bus"]
fn live_atspi_bus_and_tree() {
    let bus = freefall_linux::a11y::connect_bus(Duration::from_secs(2)).expect("connect to AT-SPI bus");
    let apps = freefall_linux::a11y::applications(&bus).expect("list AT-SPI apps");
    eprintln!("AT-SPI apps on bus: {}", apps.len());

    // Walking a bogus target returns an empty tree (never another app's).
    let mut ax = AtspiAccessibility::new();
    ax.limits = WalkLimits { budget: Duration::from_millis(500), ..WalkLimits::default() };
    let empty = ax.tree(TargetBinding { pid: 999_999, start_time: 1 }, [0.0, 0.0, 1920.0, 1080.0], [1280, 720]).unwrap();
    assert!(empty.is_empty());
}

#[test]
#[ignore = "requires a live X11 display"]
fn live_input_tap_starts_and_stops_cleanly() {
    let (mut tap, _rx) = InputTap::start().expect("start XInput2 tap");
    std::thread::sleep(Duration::from_millis(50));
    tap.stop();
}

#[test]
#[ignore = "requires a live X11 display"]
fn live_hotkey_grabs_and_ungrabs_cleanly() {
    let (mut grab, _rx) = HotkeyGrab::start_ctrl_space().expect("grab Ctrl+Space");
    std::thread::sleep(Duration::from_millis(50));
    grab.stop();
    // Re-grabbing immediately proves the previous grab was cleanly released.
    let (grab2, _rx2) = HotkeyGrab::start_ctrl_space().expect("re-grab Ctrl+Space after stop");
    drop(grab2);
}

#[test]
#[ignore = "requires a live X11 display"]
fn live_xtest_connects_and_guards_modes() {
    use freefall_client_core::backend::Input;
    use freefall_client_core::plan::PlannedEvent;
    use freefall_client_core::protocol::Mode;
    use freefall_linux::input::{X11Input, XTEST_INPUT};
    use freefall_linux::input_tap::AgentInputGuard;

    let desktop = Desktop::connect(OwnWindows::new()).expect("connect X11 desktop");
    let guard = AgentInputGuard::new();
    let mut input = X11Input::connect(desktop, guard).expect("connect XTEST input backend");
    assert_eq!(input.name(), XTEST_INPUT);
    assert!(input.post(&[PlannedEvent::Sleep { ms: 1 }], Mode::DryRun, None).is_err());
    assert!(input.post(&[PlannedEvent::Sleep { ms: 1 }], Mode::Guide, None).is_err());
    assert_eq!(input.post(&[PlannedEvent::Sleep { ms: 1 }], Mode::Drive, None).unwrap(), "xtest");
    assert_eq!(input.post(&[PlannedEvent::Sleep { ms: 1 }], Mode::Background, None).unwrap(), "xtest-bg");
}
