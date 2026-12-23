//! Behavioral tests for `freefall_client_core::driver` (porting Swift
//! ClientTests, GuideTests, LiveProtocolTests, SafetyTests, FrameGateTests).

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use freefall_client_core::driver::{Driver, DriverConfig, DriverEvent, DriverHandle, TaskActionKind};
use freefall_client_core::fakes::{self, FakeHandles};
use freefall_client_core::frame_gate::{COLS, ROWS};
use freefall_client_core::media::{self, MediaKind};
use freefall_client_core::privacy::{AxNode, CaptureScope, TargetBinding};
use freefall_client_core::protocol::*;
use freefall_client_core::safety::{self, PointerTolerance, UserEvent, UserEventKind};
use freefall_client_core::transport::{Incoming, MemTransport, Transport, mem_pair};
use serde_json::{Value, json};

const APP: TargetBinding = TargetBinding { pid: 4242, start_time: 1 };
const OTHER: TargetBinding = TargetBinding { pid: 99, start_time: 7 };
const T: Duration = Duration::from_secs(2);

struct ScriptedBrain(MemTransport);

impl ScriptedBrain {
    fn send(&mut self, kind: &str, data: Value) {
        let env = json!({ "type": kind, "id": "evt_b", "session": "s_1", "ts": 1.0, "data": data });
        self.0.send_text(env.to_string()).unwrap();
    }

    fn send_voice(&mut self, seq: u32, pcm: &[u8]) {
        self.0.send_binary(media::encode(MediaKind::VoiceOut, 1.0, seq, pcm)).unwrap();
    }

    fn next(&mut self, timeout: Duration) -> Option<(String, Value)> {
        match self.0.recv(timeout).unwrap()? {
            Incoming::Text(t) => {
                let v: Value = serde_json::from_str(&t).unwrap();
                Some((v["type"].as_str().unwrap().to_string(), v["data"].clone()))
            }
            Incoming::Binary(b) => {
                let (kind, _, seq, payload) = media::decode(&b).unwrap();
                Some(("media".into(), json!({ "kind": kind as u8, "seq": seq, "len": payload.len() })))
            }
            Incoming::Closed => Some(("closed".into(), Value::Null)),
        }
    }

    fn wait_for(&mut self, kind: &str) -> Value {
        let deadline = Instant::now() + T;
        while Instant::now() < deadline {
            if let Some((k, d)) = self.next(Duration::from_millis(50))
                && k == kind
            {
                return d;
            }
        }
        panic!("brain never received {kind}");
    }
}

fn wait_event<F: Fn(&DriverEvent) -> bool>(rx: &Receiver<DriverEvent>, pred: F) -> DriverEvent {
    let deadline = Instant::now() + T;
    while Instant::now() < deadline {
        if let Ok(ev) = rx.recv_timeout(Duration::from_millis(50))
            && pred(&ev)
        {
            return ev;
        }
    }
    panic!("driver never emitted expected event");
}

fn spawn_driver(
    mut cfg: DriverConfig,
    private: bool,
) -> (DriverHandle, Receiver<DriverEvent>, ScriptedBrain, FakeHandles) {
    let (client_end, brain_end) = mem_pair();
    let (backends, handles) = fakes::backends(private.then_some(APP));
    if private {
        cfg.scope = CaptureScope::Private { display: 1, binding: APP, name: "FixtureApp".into() };
    }
    let mut brain = ScriptedBrain(brain_end);
    brain.send("session.created", json!({ "session": "s_1", "brain": "freefall/0.2" }));
    let (handle, rx) = Driver::spawn_with_transport(cfg, client_end, backends);
    wait_event(&rx, |e| matches!(e, DriverEvent::Connected(_)));
    (handle, rx, brain, handles)
}

#[test]
fn session_create_parity_fields_and_capabilities() {
    let mut cfg = DriverConfig::new("freefall-linux/0.2");
    cfg.mode = Mode::Guide;
    cfg.confirmations = false;
    cfg.capture_enabled = false;
    let (h, _rx, mut brain, _) = spawn_driver(cfg, false);
    let create = brain.wait_for("session.create");
    assert_eq!(create["mode"], json!("guide"));
    assert_eq!(create["modes"], json!(["dry-run", "guide"]));
    assert_eq!(create["input_backend"], json!("none"));
    assert_eq!(create["capture"], json!("screen"));
    assert_eq!(create["confirmations"], json!(false));
    assert_eq!(create["drive_consent"], json!(false));
    let caps: Vec<&str> = create["capabilities"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    for expected in ["ax.query", "ax.elements", "live", "voice.out"] {
        assert!(caps.contains(&expected), "missing cap {expected}: {caps:?}");
    }
    h.close();
}

#[test]
fn guide_mode_refuses_acting_commands_and_emits_overlay_marks() {
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.mode = Mode::Guide;
    let (h, rx, mut brain, fakes) = spawn_driver(cfg, false);
    brain.wait_for("media.frame.meta");

    // Event-level frame_seq fills missing per-command frame_seq
    brain.send(
        "computer.commands",
        json!({
            "frame_seq": 1,
            "turn": "t1",
            "cmds": [
                { "cmd_id": "g1", "line": "point 640 400 \"Click here\"" },
                { "cmd_id": "g2", "line": "circle 200 100 30" },
                { "cmd_id": "g3", "line": "click 640 400" },
                { "cmd_id": "g4", "line": "open \"Safari\"" },
                { "cmd_id": "g5", "line": "clear" }
            ]
        }),
    );

    let r1 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!((r1["cmd_id"].as_str(), r1["ok"].as_bool(), r1["observed"]["via"].as_str()), (Some("g1"), Some(true), Some("overlay")));

    let r2 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!((r2["cmd_id"].as_str(), r2["ok"].as_bool(), r2["observed"]["via"].as_str()), (Some("g2"), Some(true), Some("overlay")));

    let r3 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!(r3["ok"], json!(false));
    assert_eq!(r3["error"], json!(safety::GUIDE_REFUSAL));

    let r4 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!(r4["ok"], json!(false));
    assert_eq!(r4["error"], json!(safety::GUIDE_REFUSAL));

    let r5 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!((r5["cmd_id"].as_str(), r5["ok"].as_bool(), r5["observed"]["via"].as_str()), (Some("g5"), Some(true), Some("overlay")));

    assert!(fakes.posted.lock().unwrap().is_empty(), "guide never posts input");

    // Collect Guide events
    let mut marks = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline && marks.len() < 3 {
        if let Ok(DriverEvent::Guide(m)) = rx.recv_timeout(Duration::from_millis(20)) {
            marks.push(m);
        }
    }
    assert_eq!(marks.len(), 3);
    assert_eq!(marks[0].kind, "point");
    assert_eq!(marks[0].label.as_deref(), Some("Click here"));
    assert_eq!(marks[1].kind, "circle");
    assert_eq!(marks[2].kind, "clear");
    h.close();
}

#[test]
fn async_wait_stop_nacks_inflight_and_queued_and_releases_held_keys_then_resumes() {
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.mode = Mode::DryRun;
    let (h, rx, mut brain, _) = spawn_driver(cfg, false);
    brain.wait_for("media.frame.meta");

    // Hold a key, then wait 5s, then a queued click
    brain.send(
        "computer.commands",
        json!({
            "frame_seq": 1,
            "cmds": [
                { "cmd_id": "c1", "line": "hold shift" },
                { "cmd_id": "c2", "line": "wait 5000" },
                { "cmd_id": "c3", "line": "click 100 100" }
            ]
        }),
    );

    // Wait for c1 to finish
    let r1 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!(r1["cmd_id"], json!("c1"));
    assert_eq!(r1["ok"], json!(true));

    // Give driver a moment to enter c2 (wait 5000), then stop!
    std::thread::sleep(Duration::from_millis(40));
    h.stop().unwrap();

    let nack = brain.wait_for("computer.input.nack");
    assert_eq!(nack["scope"], json!("escape"));
    assert_eq!(nack["cmd_ids"], json!(["c2", "c3"]));
    assert_eq!(nack["released"], json!(["shift"]));

    // Commands while stopped fail with mode_unavailable
    brain.send("computer.commands", json!({ "frame_seq": 1, "cmds": [{ "cmd_id": "c4", "line": "click 10 10" }] }));
    let r4 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!(r4["ok"], json!(false));
    assert_eq!(r4["error"], json!("mode_unavailable"));

    // send_text resumes input
    h.send_text("try again").unwrap();
    assert_eq!(brain.wait_for("input.text.append")["text"], json!("try again"));

    brain.send("computer.commands", json!({ "frame_seq": 1, "cmds": [{ "cmd_id": "c5", "line": "click 10 10" }] }));
    let r5 = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!(r5["cmd_id"], json!("c5"));
    assert_eq!(r5["ok"], json!(true));

    // Single Esc emits DriverEvent::Escape
    h.user_input(UserEvent::new(UserEventKind::KeyDown { escape: true }, 0, 10.0)).unwrap();
    wait_event(&rx, |e| matches!(e, DriverEvent::Escape));
    h.close();
}

#[test]
fn confirm_request_caps_countdown_answers_and_times_out_to_no() {
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.capture_enabled = false;
    let (h, rx, mut brain, _) = spawn_driver(cfg, false);

    // Countdown capped at 10s, answered yes
    brain.send(
        "confirm.request",
        json!({ "confirm_id": "k1", "cmd_id": "c1", "summary": "Send email", "countdown_s": 60 }),
    );
    let ev = wait_event(&rx, |e| matches!(e, DriverEvent::ConfirmRequest { .. }));
    match ev {
        DriverEvent::ConfirmRequest { confirm_id, countdown_s, summary, .. } => {
            assert_eq!(confirm_id, "k1");
            assert_eq!(countdown_s, 10.0);
            assert_eq!(summary, "Send email");
        }
        _ => unreachable!(),
    }
    h.confirm("k1", true).unwrap();
    assert_eq!(brain.wait_for("confirm.reply"), json!({ "confirm_id": "k1", "approved": true }));

    // Timeout defaults to no (countdown clamped to min 1.0s)
    brain.send(
        "confirm.request",
        json!({ "confirm_id": "k2", "summary": "Delete file", "countdown_s": 0.1 }),
    );
    wait_event(&rx, |e| matches!(e, DriverEvent::ConfirmRequest { confirm_id, .. } if confirm_id == "k2"));
    assert_eq!(brain.wait_for("confirm.reply"), json!({ "confirm_id": "k2", "approved": false }));
    h.close();
}

#[test]
fn live_voice_audio_clock_ink_safety_task_error_and_task_actions() {
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.capture_enabled = true;
    let (h, rx, mut brain, _) = spawn_driver(cfg, false);
    brain.wait_for("media.frame.meta");

    // Live start/stop + audio in + audio end + task action
    h.live_start(Some("gemini-live:gemini-4-live".into())).unwrap();
    assert_eq!(brain.wait_for("live.start")["provider"], json!("gemini-live:gemini-4-live"));
    h.audio_chunk(vec![1, 2, 3, 4], 7).unwrap();
    let media = brain.wait_for("media");
    assert_eq!((media["kind"].as_u64(), media["seq"].as_u64(), media["len"].as_u64()), (Some(2), Some(7), Some(4)));
    h.audio_end(Some(Point { x: 100.4, y: 200.6 })).unwrap();
    assert_eq!(brain.wait_for("input.audio.end")["pointer"], json!({ "x": 100.0, "y": 201.0 }));
    h.live_stop().unwrap();
    brain.wait_for("live.stop");
    h.task_action(TaskActionKind::Finish, "42").unwrap();
    assert_eq!(brain.wait_for("task.finish")["task_id"], json!(42));

    // Incoming events: voice out, live.*, task.updated, clock.report, ink.draw, safety, error
    brain.send_voice(3, &[10, 20, 30, 40]);
    let v = wait_event(&rx, |e| matches!(e, DriverEvent::VoiceOut { .. }));
    assert!(matches!(v, DriverEvent::VoiceOut { seq: 3, pcm16_le, .. } if pcm16_le == vec![10, 20, 30, 40]));

    brain.send("live.state", json!({ "on": true, "provider": "gemini-live", "fps": 1.0 }));
    wait_event(&rx, |e| matches!(e, DriverEvent::LiveState(l) if l.on));

    brain.send("live.transcript", json!({ "role": "user", "text": "hello", "final": true }));
    wait_event(&rx, |e| matches!(e, DriverEvent::LiveTranscript(t) if t.text == "hello"));

    brain.send("live.activity", json!({ "who": "agent", "active": false, "interrupted": true }));
    wait_event(&rx, |e| matches!(e, DriverEvent::LiveActivity(a) if a.interrupted == Some(true)));

    brain.send("task.updated", json!({ "task_id": 9, "state": "done", "title": "Search", "notes": "one result" }));
    wait_event(&rx, |e| matches!(e, DriverEvent::TaskUpdated(t) if t.task_id_string() == "9" && t.notes == vec!["one result"]));

    brain.send("clock.report", json!({ "cmd_id": "c1", "obs": 10.0, "inf": 200.0 }));
    wait_event(&rx, |e| matches!(e, DriverEvent::Clock(c) if c.cmd_id == "c1" && c.inf == Some(200.0)));

    brain.send("ink.draw", json!({ "shape": "rect", "params": { "x": 10, "y": 20, "w": 40, "h": 30, "text": "here" }, "ttl_ms": 1500 }));
    wait_event(&rx, |e| matches!(e, DriverEvent::Ink(i) if i.rect.is_some() && i.text.as_deref() == Some("here") && i.ttl_ms == 1500));

    brain.send("computer.safety.finished", json!({ "cmd_id": "c2", "outcome": "block", "reason": "password field" }));
    wait_event(&rx, |e| matches!(e, DriverEvent::Safety { finished: true, event } if event.outcome.as_deref() == Some("block")));

    brain.send("error", json!({ "code": "dry_run_only", "message": "scripted model" }));
    wait_event(&rx, |e| matches!(e, DriverEvent::Error(err) if err.code == "dry_run_only"));

    h.close();
}

#[test]
fn frame_gate_and_heartbeat_and_ax_query_within_scope() {
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.max_fps = 50.0;
    cfg.heartbeat = Duration::from_millis(80);
    let (client_end, brain_end) = mem_pair();
    let (backends, fakes) = fakes::backends(None);
    // Supply a luma grid before starting so FrameGate runs from the very first frame
    *fakes.luma_grid.lock().unwrap() = Some(vec![100u8; COLS * ROWS]);
    let mut brain = ScriptedBrain(brain_end);
    brain.send("session.created", json!({ "session": "s_1", "brain": "freefall/0.2" }));
    let (h, rx) = Driver::spawn_with_transport(cfg, client_end, backends);
    wait_event(&rx, |e| matches!(e, DriverEvent::Connected(_)));

    let meta1 = brain.wait_for("media.frame.meta");
    assert_eq!(meta1["changed_rect"], json!([0, 0, 1280, 800]));

    // Unchanged grid -> next frame sent is a heartbeat with changed_rect: []
    let meta2 = brain.wait_for("media.frame.meta");
    assert_eq!(meta2["changed_rect"], json!([]));

    // FullScreen ax.query answers for the frontmost app when set
    fakes.tree.lock().unwrap().push(AxNode {
        role: "button".into(),
        title: Some("Go".into()),
        enabled: true,
        owner: Some(OTHER),
        rect: [10, 10, 50, 20],
        ..Default::default()
    });
    h.set_frontmost(Some(OTHER), Some("Browser".into())).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    brain.send("ax.query", json!({ "query_id": "q1" }));
    let res = brain.wait_for("ax.result");
    assert_eq!(res["app"], json!("Browser"));
    assert_eq!(res["elements"].as_array().unwrap().len(), 1);
    h.close();
}

#[test]
fn pointer_tolerance_and_background_on_whole_screen() {
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.mode = Mode::Background;
    cfg.pointer_tolerance = PointerTolerance::Assistive;
    let (h, _rx, mut brain, fakes) = spawn_driver(cfg, false);
    brain.wait_for("media.frame.meta");

    // Background mode on whole screen is allowed (no longer refuses with no_target_app)
    brain.send("computer.commands", json!({ "frame_seq": 1, "cmds": [{ "cmd_id": "b1", "line": "click 100 100" }] }));
    let r = brain.wait_for("computer.command.results")["results"][0].clone();
    assert_eq!(r["ok"], json!(true));
    assert!(!fakes.posted.lock().unwrap().is_empty());
    h.close();
}

#[test]
fn command_done_reports_global_target_for_pixel_and_element_commands() {
    // 1. Dry-run pixel command and non-targeted command
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.mode = Mode::DryRun;
    let (h, rx, mut brain, _) = spawn_driver(cfg, false);
    brain.wait_for("media.frame.meta");

    brain.send(
        "computer.commands",
        json!({
            "frame_seq": 1,
            "cmds": [
                { "cmd_id": "p1", "line": "click 640 400" },
                { "cmd_id": "s1", "line": "say \"hello\"" }
            ]
        }),
    );

    let ev1 = wait_event(&rx, |e| matches!(e, DriverEvent::CommandDone { cmd, .. } if cmd.cmd_id == "p1"));
    match ev1 {
        DriverEvent::CommandDone { target, result, .. } => {
            assert!(result.ok);
            assert_eq!(target, Some(Point { x: 640.5, y: 400.5 }));
        }
        _ => unreachable!(),
    }

    let ev2 = wait_event(&rx, |e| matches!(e, DriverEvent::CommandDone { cmd, .. } if cmd.cmd_id == "s1"));
    match ev2 {
        DriverEvent::CommandDone { target, result, .. } => {
            assert!(result.ok);
            assert_eq!(target, None);
        }
        _ => unreachable!(),
    }
    h.close();

    // 2. Dry-run element command in Private mode (cropped region)
    let mut cfg = DriverConfig::new("freefall-test/0.2");
    cfg.mode = Mode::DryRun;
    let (client_end, brain_end) = mem_pair();
    let (backends, fakes) = fakes::backends(Some(APP));
    fakes.tree.lock().unwrap().push(AxNode {
        role: "button".into(),
        title: Some("Search".into()),
        enabled: true,
        owner: Some(APP),
        rect: [600, 300, 80, 30],
        ..Default::default()
    });
    cfg.scope = CaptureScope::Private { display: 1, binding: APP, name: "FixtureApp".into() };
    let mut brain = ScriptedBrain(brain_end);
    brain.send("session.created", json!({ "session": "s_1", "brain": "freefall/0.2" }));
    let (h, rx) = Driver::spawn_with_transport(cfg, client_end, backends);
    wait_event(&rx, |e| matches!(e, DriverEvent::Connected(_)));
    let meta = brain.wait_for("media.frame.meta");
    let region = meta["region"].as_array().unwrap();
    let rx0 = region[0].as_f64().unwrap();
    let ry0 = region[1].as_f64().unwrap();
    let rw = region[2].as_f64().unwrap();
    let rh = region[3].as_f64().unwrap();
    brain.wait_for("ax.elements");

    brain.send(
        "computer.commands",
        json!({
            "frame_seq": 1,
            "cmds": [
                { "cmd_id": "e1", "line": "press #1", "element": { "table": "t1", "n": 1 } }
            ]
        }),
    );

    let ev = wait_event(&rx, |e| matches!(e, DriverEvent::CommandDone { cmd, .. } if cmd.cmd_id == "e1"));
    match ev {
        DriverEvent::CommandDone { target, result, .. } => {
            assert!(result.ok);
            let t = target.expect("element command should report global target center");
            let expected_x = rx0 + (640.0 + 0.5) * (rw / 1280.0);
            let expected_y = ry0 + (315.0 + 0.5) * (rh / 800.0);
            assert!((t.x - expected_x).abs() < 1e-6, "got {t:?}, expected ({expected_x}, {expected_y})");
            assert!((t.y - expected_y).abs() < 1e-6, "got {t:?}, expected ({expected_x}, {expected_y})");
        }
        _ => unreachable!(),
    }
    h.close();
}
