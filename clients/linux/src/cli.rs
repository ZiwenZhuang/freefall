//! The `freefall-linux` command line: the core runner's arguments, plus
//!
//! ```text
//! freefall-linux doctor                       what works on this desktop, and how to fix what does not
//! freefall-linux apps                         app instances Private mode can bind to
//! freefall-linux probe [--out frame.jpg] [--pid N] [--display N]
//!                                             capture one frame; with --pid, Private mode and its element table
//! freefall-linux [core args] [--private-pid N]
//!                                             a session; --private NAME binds to a real app instance by name
//! ```
//!
//! Without `--fake`, `--private NAME` resolves NAME (WM_CLASS or pid) to one
//! running app instance; ambiguity is refused. `--private-pid N` binds to pid
//! N directly.

use std::time::{Duration, Instant};

use freefall_client_core::backend::Backends;
use freefall_client_core::fakes;
use freefall_client_core::privacy::{self, CaptureScope, ProcessProbe, TargetBinding};
use freefall_client_core::protocol::{BrainEvent, Point};
use freefall_client_core::runner::{self, Args};
use freefall_client_core::session::{Client, ClientConfig};
use freefall_client_core::transport::WsTransport;

use crate::proc::ProcProbe;
use crate::wm::{self, OwnWindows};
use crate::{CLIENT_NAME, connect_desktop, doctor, real_backends_on};

pub const USAGE: &str = "usage: freefall-linux doctor | apps | probe [--out FILE] [--pid N] [--display N]\n       \
     freefall-linux [--fake] [--brain URL] [--text TEXT] [--mode dry-run|background] [--private NAME | --private-pid N] [--seconds N]";

/// Split `--private-pid N` out of the core runner's arguments.
pub fn split_private_pid(args: &[String]) -> Result<(Vec<String>, Option<u32>), String> {
    let mut rest = Vec::new();
    let mut pid = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--private-pid" {
            let v = it.next().ok_or("--private-pid needs a value")?;
            pid = Some(v.parse().map_err(|_| "--private-pid must be a number")?);
        } else {
            rest.push(a.clone());
        }
    }
    Ok((rest, pid))
}

/// Binary entry point. Returns the exit code.
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("doctor") => return doctor::run(),
        Some("apps") => apps(),
        Some("probe") => probe(&args[1..]),
        _ => session(&args),
    };
    match code {
        Ok(()) => 0,
        Err((code, e)) => {
            eprintln!("{e}");
            code
        }
    }
}

type Fail = (i32, String);

fn usage(e: String) -> Fail {
    (2, e)
}

fn apps() -> Result<(), Fail> {
    let desktop = connect_desktop(OwnWindows::new()).map_err(usage)?;
    let apps = desktop.shareable_apps().map_err(|e| (1, e))?;
    println!("{:>8}  {:<28} {:>7}  title", "pid", "name", "windows");
    for a in apps {
        println!("{:>8}  {:<28} {:>7}  {}", a.binding.pid, a.name, a.windows_on_screen, a.title);
    }
    Ok(())
}

/// Resolve the Private-mode target on this desktop.
fn resolve_target(desktop: &crate::x11::Desktop, name: Option<&str>, pid: Option<u32>) -> Result<Option<(TargetBinding, String)>, String> {
    let apps = desktop.shareable_apps()?;
    if let Some(pid) = pid {
        let start_time = ProcProbe.start_time(pid).ok_or(format!("no process {pid}"))?;
        let binding = TargetBinding { pid, start_time };
        if pid == std::process::id() {
            return Err("Private mode cannot share Freefall itself".into());
        }
        let label = apps
            .iter()
            .find(|a| a.binding == binding)
            .map(|a| a.name.clone())
            .or_else(|| name.map(str::to_string))
            .or_else(|| wm::proc_name(pid))
            .unwrap_or_else(|| format!("pid {pid}"));
        return Ok(Some((binding, label)));
    }
    match name {
        None => Ok(None),
        Some(n) => wm::find_app(&apps, n).map(|a| Some((a.binding, a.name.clone()))),
    }
}

fn session(args: &[String]) -> Result<(), Fail> {
    let (rest, pid) = split_private_pid(args).map_err(usage)?;
    let a = runner::parse_args(&rest).map_err(|e| usage(format!("{e}\n{USAGE}")))?;
    let lines = if a.fake {
        if pid.is_some() {
            return Err(usage("--private-pid binds to a real app; it cannot be used with --fake".into()));
        }
        runner::run(CLIENT_NAME, &a, fakes::backends(a.private.as_ref().map(|_| runner::FAKE_TARGET)).0)
    } else {
        let desktop = connect_desktop(OwnWindows::new()).map_err(usage)?;
        let target = resolve_target(&desktop, a.private.as_deref(), pid).map_err(usage)?;
        let backends = real_backends_on(desktop.clone(), target.as_ref().map(|t| t.0));
        run(&a, target, backends, &desktop)
    };
    match lines {
        Ok(lines) => {
            for l in lines {
                println!("{l}");
            }
            Ok(())
        }
        Err(e) => Err((1, format!("error: {e}"))),
    }
}

/// The core runner's loop with a real Private-mode binding, `client.state`
/// with the frontmost app once a second, and the local log at the end.
pub fn run(a: &Args, target: Option<(TargetBinding, String)>, backends: Backends, desktop: &crate::x11::Desktop) -> Result<Vec<String>, String> {
    let mut cfg = ClientConfig::new(CLIENT_NAME);
    cfg.mode = a.mode;
    if let Some((binding, name)) = &target {
        cfg.scope = CaptureScope::Private { display: 1, binding: *binding, name: name.clone() };
    }
    let t = WsTransport::connect(&a.brain, Duration::from_secs(5))?;
    let mut c = Client::new(cfg, t, backends);
    let created = c.start(Duration::from_secs(5))?;
    let mut out = vec![format!("session {} with {}", created.session, created.brain)];
    if let Some((b, name)) = &target {
        out.push(format!("private mode: {name} (pid {}, start {})", b.pid, b.start_time));
    }
    let mut frames = 0u32;
    let mut tick = |c: &mut Client<WsTransport>| -> Result<(), String> {
        frames += c.capture_once()? as u32;
        let ptr = desktop.pointer().unwrap_or(Point { x: 0.0, y: 0.0 });
        c.send_state(Vec::new(), ptr, desktop.frontmost())
    };
    tick(&mut c)?;
    if let Some(text) = &a.text {
        c.send_text(text)?;
    }
    let deadline = Instant::now() + Duration::from_secs(a.seconds);
    let mut last_frame = Instant::now();
    let mut ended = a.text.is_none();
    while Instant::now() < deadline && !ended {
        if let Some(BrainEvent::TaskUpdated(t)) = c.pump(Duration::from_millis(200))?
            && matches!(t.state.as_str(), "done" | "stopped")
        {
            ended = true;
        }
        if last_frame.elapsed() >= Duration::from_secs(1) {
            tick(&mut c)?;
            last_frame = Instant::now();
        }
    }
    out.push(format!("frames sent: {frames}"));
    for r in &c.results {
        let observed = r.observed.as_ref().map(|o| o.to_string()).unwrap_or_default();
        out.push(format!("{} ok={} {}{}", r.cmd_id, r.ok, r.error.clone().unwrap_or_default(), observed));
    }
    out.extend(c.said.iter().map(|s| format!("say: {s}")));
    out.extend(c.log.iter().map(|l| format!("log: {l}")));
    if !ended {
        out.push("timed out before the task ended".into());
    }
    Ok(out)
}

fn probe(args: &[String]) -> Result<(), Fail> {
    let (mut out, mut pid, mut display) = (None::<String>, None::<u32>, 1u32);
    let mut it = args.iter();
    while let Some(f) = it.next() {
        let mut v = || it.next().cloned().ok_or(usage(format!("{f} needs a value")));
        match f.as_str() {
            "--out" => out = Some(v()?),
            "--pid" => pid = Some(v()?.parse().map_err(|_| usage("--pid must be a number".into()))?),
            "--display" => display = v()?.parse().map_err(|_| usage("--display must be a number".into()))?,
            _ => return Err(usage(format!("unknown argument {f}\n{USAGE}"))),
        }
    }
    let desktop = connect_desktop(OwnWindows::new()).map_err(usage)?;
    let target = resolve_target(&desktop, None, pid).map_err(usage)?;
    let scope = match &target {
        Some((binding, name)) => CaptureScope::Private { display, binding: *binding, name: name.clone() },
        None => CaptureScope::FullScreen { display },
    };
    let mut b = real_backends_on(desktop.clone(), target.as_ref().map(|t| t.0));
    for d in b.capture.displays() {
        println!("display {}: {}x{} at {:?} scale {}", d.id, d.width_pt, d.height_pt, d.origin, d.scale);
    }
    let bounds = b.capture.display_bounds(display).ok_or((1, format!("no display {display}")))?;
    let windows = b.capture.windows();
    println!("windows: {} listed, {} on screen", windows.len(), windows.iter().filter(|w| w.on_screen).count());
    let plan = privacy::plan_capture(&scope, bounds, &windows).map_err(|e| (1, format!("no frame: {e:?}")))?;
    let t0 = Instant::now();
    let frame = b.capture.grab(display, &plan).map_err(|e| (1, e))?;
    let took = t0.elapsed();
    println!(
        "frame: {}x{} jpeg {} KB in {} ms, region {:?}, owner {:?}",
        frame.width,
        frame.height,
        frame.jpeg.len() / 1024,
        took.as_millis(),
        plan.region,
        frame.owner
    );
    if let Some(path) = &out {
        std::fs::write(path, &frame.jpeg).map_err(|e| (1, format!("cannot write {path}: {e}")))?;
        println!("wrote {path}");
    }
    if let Some((binding, name)) = target {
        let mut ax = crate::a11y::AtspiAccessibility::new();
        let t0 = Instant::now();
        let raw = ax.read(binding, Some(plan.region));
        let took = t0.elapsed();
        let raw = raw.map_err(|e| (1, format!("accessibility: {e}")))?;
        let nodes = crate::a11y::to_nodes(&raw, binding, plan.region, [frame.width, frame.height]);
        let (table, truncated) = privacy::element_table(&nodes, binding, [frame.width, frame.height]);
        println!("elements of {name}: {} in {} ms{}", table.len(), took.as_millis(), if truncated || ax.last_truncated() { " (truncated)" } else { "" });
        for e in table {
            let name = e.title.or(e.label).unwrap_or_default();
            let value = e.value.map(|v| format!(" = {v:?}")).unwrap_or_default();
            let disabled = if e.enabled == Some(false) { " (disabled)" } else { "" };
            println!("{:>4} {:<9} {:<40} [{} {} {} {}]{}{}", e.n.unwrap_or(0), e.role, format!("{name:?}"), e.x, e.y, e.w, e.h, value, disabled);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn private_pid_is_split_from_core_args() {
        let (rest, pid) = split_private_pid(&s(&["--text", "hi", "--private-pid", "42", "--seconds", "3"])).unwrap();
        assert_eq!((rest, pid), (s(&["--text", "hi", "--seconds", "3"]), Some(42)));
        assert!(split_private_pid(&s(&["--private-pid"])).is_err());
        assert!(split_private_pid(&s(&["--private-pid", "x"])).is_err());
        assert!(runner::parse_args(&split_private_pid(&s(&["--fake", "--private-pid", "1"])).unwrap().0).is_ok());
    }
}
