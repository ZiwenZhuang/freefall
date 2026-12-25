//! OS-neutral session driver on a dedicated `std::thread`.
//!
//! Owns the WebSocket [`Transport`], the OS [`Backends`], continuous capture
//! with [`FrameGate`] and heartbeats, a one-at-a-time command queue with
//! generation tickets and non-blocking `wait`, user-input arbitration, and
//! confirmation timeouts. Pure `std::sync::mpsc` — no async runtime.
//!
//! API contract: `docs/linux/driver-api.md`.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use crate::backend::{AxAction, Backends};
use crate::frame_gate::FrameGate;
use crate::lines::{self, Line};
use crate::media::{self, MediaKind};
use crate::plan::{self, HeldState, Mapping};
use crate::privacy::{self, CaptureScope, FrameGuard, TargetBinding};
use crate::protocol::*;
use crate::safety::{
    self, ConfirmPolicy, Decision, FrameHistory, InputArbiter, PointerTolerance, UserEvent,
    UserEventKind,
};
use crate::session::{KEEP_FRAMES, KEEP_TABLES};
use crate::transport::{self, Incoming, Transport, WsTransport};

/// Configuration for a driver session.
#[derive(Debug, Clone)]
pub struct DriverConfig {
    /// `client` field in `session.create`, e.g. `"freefall-linux/0.2"`.
    pub client_name: String,
    pub mode: Mode,
    pub scope: CaptureScope,
    pub drive_consent: bool,
    /// Whether to ask the user before risky actions (`session.create.confirmations`).
    /// Default: `true`.
    pub confirmations: bool,
    /// Policy when `confirm_via_events` is `false` (headless / CLI).
    /// Default: `ConfirmPolicy::Deny`.
    pub confirm_policy: ConfirmPolicy,
    /// When `true`, `confirm.request` is emitted as [`DriverEvent::ConfirmRequest`]
    /// and answered via [`DriverHandle::confirm`] (or timed out to `false`).
    /// When `false`, answered immediately from `confirm_policy`.
    pub confirm_via_events: bool,
    /// Whether continuous screen capture runs while connected. Default: `true`.
    pub capture_enabled: bool,
    /// Max capture rate in frames per second. Default: `4.0`.
    pub max_fps: f64,
    /// Heartbeat interval when the screen is unchanged. Default: `1s`.
    pub heartbeat: Duration,
    /// Stale-target threshold in ms. Default: `1500.0`.
    pub stale_ms: f64,
    /// Override whether user input interrupts commands. `None` = by mode
    /// (`true` for Drive/DryRun, `false` for Background/Guide).
    pub interrupt_on_user_input: Option<bool>,
    /// Pointer motion tolerance (applied in Drive and DryRun; Background uses Standard).
    /// Default: `PointerTolerance::Standard`.
    pub pointer_tolerance: PointerTolerance,
    /// Emit [`DriverEvent::VoiceOut`] for incoming voice PCM frames. Default: `true`.
    pub speak_live: bool,
    /// WebSocket connect and `session.created` handshake timeout. Default: `5s`.
    pub connect_timeout: Duration,
}

impl DriverConfig {
    pub fn new(client_name: impl Into<String>) -> Self {
        DriverConfig {
            client_name: client_name.into(),
            mode: Mode::DryRun,
            scope: CaptureScope::FullScreen { display: 1 },
            drive_consent: false,
            confirmations: true,
            confirm_policy: ConfirmPolicy::Deny,
            confirm_via_events: true,
            capture_enabled: true,
            max_fps: 4.0,
            heartbeat: Duration::from_secs(1),
            stale_ms: 1500.0,
            interrupt_on_user_input: None,
            pointer_tolerance: PointerTolerance::Standard,
            speak_live: true,
            connect_timeout: Duration::from_secs(5),
        }
    }
}

/// Runtime settings patch sent via [`DriverHandle::set_settings`].
#[derive(Debug, Clone, Default)]
pub struct DriverSettings {
    pub capture_enabled: Option<bool>,
    pub speak_live: Option<bool>,
    pub pointer_tolerance: Option<PointerTolerance>,
    pub confirmations: Option<bool>,
    pub stale_ms: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskActionKind {
    Activate,
    Dismiss,
    Finish,
}

impl TaskActionKind {
    fn event_name(self) -> &'static str {
        match self {
            TaskActionKind::Activate => ev::TASK_ACTIVATE,
            TaskActionKind::Dismiss => ev::TASK_DISMISS,
            TaskActionKind::Finish => ev::TASK_FINISH,
        }
    }
}

/// Where Guide showed something, in global points (mirrors Swift `GuideMark`).
#[derive(Debug, Clone, PartialEq)]
pub struct GuideMark {
    /// `"point"` | `"circle"` | `"arrow"` | `"highlight"` | `"clear"`
    pub kind: String,
    pub point: Option<Point>,
    /// `[x, y, w, h]` in global points (for `arrow`: `[x1, y1, x2 - x1, y2 - y1]`).
    pub rect: Option<[f64; 4]>,
    pub label: Option<String>,
}

/// Resolved ink draw event from `ink.draw`.
#[derive(Debug, Clone, PartialEq)]
pub struct InkDrawEvent {
    pub raw: InkDraw,
    /// `[x, y, w, h]` in global points, computed from the latest frame mapping.
    pub rect: Option<[f64; 4]>,
    pub text: Option<String>,
    pub ttl_ms: u64,
}

/// Events emitted by the driver thread to the app.
#[derive(Debug, Clone, PartialEq)]
pub enum DriverEvent {
    Connected(SessionCreated),
    Disconnected(String),
    Label(LabelUpdated),
    TaskUpdated(TaskUpdated),
    CommandDone {
        cmd: WireCommand,
        result: CommandResult,
        via: String,
        /// Global target point (in display points) for pixel/element commands,
        /// used by the overlay companion to fly to planned/acted points.
        target: Option<Point>,
        /// Local-only note (never sent to the brain).
        local_note: Option<String>,
    },
    Clock(ClockReport),
    Say(String),
    Ink(InkDrawEvent),
    Guide(GuideMark),
    ConfirmRequest {
        confirm_id: String,
        cmd_id: Option<String>,
        summary: String,
        /// Countdown in seconds, capped at 10.0.
        countdown_s: f64,
    },
    LiveState(LiveState),
    LiveTranscript(LiveTranscript),
    LiveActivity(LiveActivity),
    VoiceOut {
        ts: f64,
        seq: u32,
        pcm16_le: Vec<u8>,
    },
    Safety {
        event: SafetyEvent,
        finished: bool,
    },
    /// Single Esc pressed: UI should stop speaking and clear ink.
    Escape,
    Error(ErrorEvent),
    Log(String),
}

enum DriverCommand {
    SendText(String),
    Stop,
    ResumeInput,
    SetSpeech(bool),
    SetSettings(DriverSettings),
    AudioChunk { pcm16_le: Vec<u8>, seq: u32 },
    AudioEnd { pointer: Option<Point> },
    LiveStart { provider: Option<String> },
    LiveStop,
    Confirm { confirm_id: String, approved: bool },
    UserInput(UserEvent),
    SetFrontmost { binding: Option<TargetBinding>, name: Option<String> },
    SetPointer(Point),
    TaskAction { action: TaskActionKind, task_id: String },
    Close,
}

/// Thread-safe handle to control a running [`Driver`]. Cheap to clone.
#[derive(Clone)]
pub struct DriverHandle {
    tx: Sender<DriverCommand>,
}

impl DriverHandle {
    fn send(&self, cmd: DriverCommand) -> Result<(), String> {
        self.tx.send(cmd).map_err(|_| "driver closed".to_string())
    }

    pub fn send_text(&self, text: impl Into<String>) -> Result<(), String> {
        self.send(DriverCommand::SendText(text.into()))
    }

    pub fn stop(&self) -> Result<(), String> {
        self.send(DriverCommand::Stop)
    }

    pub fn resume_input(&self) -> Result<(), String> {
        self.send(DriverCommand::ResumeInput)
    }

    pub fn set_speech(&self, speak_live: bool) -> Result<(), String> {
        self.send(DriverCommand::SetSpeech(speak_live))
    }

    pub fn set_settings(&self, patch: DriverSettings) -> Result<(), String> {
        self.send(DriverCommand::SetSettings(patch))
    }

    pub fn audio_chunk(&self, pcm16_le: Vec<u8>, seq: u32) -> Result<(), String> {
        self.send(DriverCommand::AudioChunk { pcm16_le, seq })
    }

    pub fn audio_end(&self, pointer: Option<Point>) -> Result<(), String> {
        self.send(DriverCommand::AudioEnd { pointer })
    }

    pub fn live_start(&self, provider: Option<String>) -> Result<(), String> {
        self.send(DriverCommand::LiveStart { provider })
    }

    pub fn live_stop(&self) -> Result<(), String> {
        self.send(DriverCommand::LiveStop)
    }

    pub fn confirm(&self, confirm_id: impl Into<String>, approved: bool) -> Result<(), String> {
        self.send(DriverCommand::Confirm { confirm_id: confirm_id.into(), approved })
    }

    pub fn user_input(&self, event: UserEvent) -> Result<(), String> {
        self.send(DriverCommand::UserInput(event))
    }

    pub fn set_frontmost(
        &self,
        binding: Option<TargetBinding>,
        name: Option<String>,
    ) -> Result<(), String> {
        self.send(DriverCommand::SetFrontmost { binding, name })
    }

    pub fn set_pointer(&self, pointer: Point) -> Result<(), String> {
        self.send(DriverCommand::SetPointer(pointer))
    }

    pub fn task_action(
        &self,
        action: TaskActionKind,
        task_id: impl Into<String>,
    ) -> Result<(), String> {
        self.send(DriverCommand::TaskAction { action, task_id: task_id.into() })
    }

    pub fn close(&self) {
        let _ = self.tx.send(DriverCommand::Close);
    }
}

/// Entry point for spawning a session driver thread.
pub struct Driver;

impl Driver {
    /// Validate `url` (loopback `ws://` only), connect on the driver thread,
    /// perform `session.create`, and start continuous capture + command pumping.
    pub fn spawn(
        cfg: DriverConfig,
        url: impl Into<String>,
        backends: Backends,
    ) -> Result<(DriverHandle, Receiver<DriverEvent>), String> {
        let url = url.into();
        transport::validate_brain_url(&url)?;
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        thread::Builder::new()
            .name("freefall-driver".into())
            .spawn(move || {
                let transport = match WsTransport::connect(&url, cfg.connect_timeout) {
                    Ok(t) => t,
                    Err(e) => {
                        let _ = ev_tx.send(DriverEvent::Disconnected(e));
                        return;
                    }
                };
                let mut runner = DriverLoop::new(cfg, transport, backends, cmd_rx, ev_tx);
                runner.run();
            })
            .map_err(|e| format!("failed to spawn driver thread: {e}"))?;
        Ok((DriverHandle { tx: cmd_tx }, ev_rx))
    }

    /// Spawn using a caller-supplied transport (e.g. `MemTransport` in tests).
    pub fn spawn_with_transport<T: Transport + Send + 'static>(
        cfg: DriverConfig,
        transport: T,
        backends: Backends,
    ) -> (DriverHandle, Receiver<DriverEvent>) {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (ev_tx, ev_rx) = mpsc::channel();
        thread::Builder::new()
            .name("freefall-driver".into())
            .spawn(move || {
                let mut runner = DriverLoop::new(cfg, transport, backends, cmd_rx, ev_tx);
                runner.run();
            })
            .expect("spawn driver thread");
        (DriverHandle { tx: cmd_tx }, ev_rx)
    }
}

struct ActiveWait {
    cmd: WireCommand,
    ticket: u64,
    deadline: Instant,
}

struct PendingConfirm {
    deadline: Instant,
}

struct DriverLoop<T: Transport> {
    cfg: DriverConfig,
    t: T,
    b: Backends,
    cmd_rx: Receiver<DriverCommand>,
    ev_tx: Sender<DriverEvent>,
    started: Instant,
    ids: u64,
    session: Option<String>,
    seq: u32,
    frames: VecDeque<(u32, Mapping)>,
    history: FrameHistory,
    guard: FrameGuard,
    gate: FrameGate,
    last_jpeg: Option<Vec<u8>>,
    last_capture_attempt: Option<Instant>,
    last_frame_sent: Option<Instant>,
    tables: VecDeque<(String, Vec<AxElement>)>,
    last_table: Option<(Vec<AxElement>, [u32; 2])>,
    table_serial: u32,
    arbiter: InputArbiter,
    held: HeldState,
    queue: VecDeque<WireCommand>,
    in_flight: Option<WireCommand>,
    active_wait: Option<ActiveWait>,
    generation: u64,
    stopped: bool,
    pending_confirms: HashMap<String, PendingConfirm>,
    pointer: Point,
    frontmost: Option<(TargetBinding, String)>,
    last_coarse_state: Option<ClientState>,
    last_state_check: Instant,
}

impl<T: Transport> DriverLoop<T> {
    fn new(
        cfg: DriverConfig,
        t: T,
        b: Backends,
        cmd_rx: Receiver<DriverCommand>,
        ev_tx: Sender<DriverEvent>,
    ) -> Self {
        let guard = FrameGuard::new(&cfg.scope);
        let history = FrameHistory::new(cfg.stale_ms, KEEP_FRAMES);
        let arbiter = InputArbiter::with_tolerance(cfg.pointer_tolerance.effective(cfg.mode));
        let now = Instant::now();
        DriverLoop {
            cfg,
            t,
            b,
            cmd_rx,
            ev_tx,
            started: now,
            ids: 0,
            session: None,
            seq: 0,
            frames: VecDeque::new(),
            history,
            guard,
            gate: FrameGate::default(),
            last_jpeg: None,
            last_capture_attempt: None,
            last_frame_sent: None,
            tables: VecDeque::new(),
            last_table: None,
            table_serial: 0,
            arbiter,
            held: HeldState::default(),
            queue: VecDeque::new(),
            in_flight: None,
            active_wait: None,
            generation: 0,
            stopped: false,
            pending_confirms: HashMap::new(),
            pointer: Point { x: 0.0, y: 0.0 },
            frontmost: None,
            last_coarse_state: None,
            last_state_check: now,
        }
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    fn emit(&self, ev: DriverEvent) {
        let _ = self.ev_tx.send(ev);
    }

    fn log(&self, msg: impl Into<String>) {
        self.emit(DriverEvent::Log(msg.into()));
    }

    fn binding(&self) -> Option<TargetBinding> {
        self.cfg.scope.binding()
    }

    fn is_busy(&self) -> bool {
        self.in_flight.is_some() || !self.queue.is_empty()
    }

    fn send(&mut self, kind: &str, data: &impl Serialize) -> Result<(), String> {
        self.ids += 1;
        let text = encode(kind, self.session.as_deref(), self.now(), self.ids, data);
        self.t.send_text(text)
    }

    fn run(&mut self) {
        if let Err(e) = self.send_session_create() {
            self.emit(DriverEvent::Disconnected(format!("send failed: {e}")));
            return;
        }
        let handshake_deadline = Instant::now() + self.cfg.connect_timeout;

        loop {
            // 1. Drain commands from the app
            let mut should_close = false;
            while let Ok(cmd) = self.cmd_rx.try_recv() {
                match self.handle_driver_cmd(cmd) {
                    Ok(true) => {
                        should_close = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(e) => {
                        self.emit(DriverEvent::Disconnected(format!("send failed: {e}")));
                        return;
                    }
                }
            }
            if should_close {
                return;
            }

            // 2. Check handshake timeout
            if self.session.is_none() && Instant::now() >= handshake_deadline {
                self.emit(DriverEvent::Disconnected("no session.created from the brain".into()));
                return;
            }

            // 3. Expire timed-out confirmations (timeout = no)
            if let Err(e) = self.expire_confirms() {
                self.emit(DriverEvent::Disconnected(format!("send failed: {e}")));
                return;
            }

            // 4. Complete active non-blocking `wait` if due
            if let Some(ref w) = self.active_wait
                && Instant::now() >= w.deadline
            {
                let w = self.active_wait.take().unwrap();
                if w.ticket == self.generation {
                    let at = self.now();
                    let res = CommandResult {
                        cmd_id: w.cmd.cmd_id.clone(),
                        ok: true,
                        at,
                        error: None,
                        observed: Some(json!({ "via": "noop" })),
                    };
                    if let Err(e) = self.finish_cmd(w.cmd, res, "noop".into(), None, None) {
                        self.emit(DriverEvent::Disconnected(format!("send failed: {e}")));
                        return;
                    }
                }
            }

            // 5. Pump one queued command if idle
            if self.in_flight.is_none() && !self.queue.is_empty() {
                if let Err(e) = self.pump_one() {
                    self.emit(DriverEvent::Disconnected(format!("send failed: {e}")));
                    return;
                }
            }

            // 6. Continuous capture + periodic client.state once connected
            if self.session.is_some() {
                if let Err(e) = self.maybe_capture() {
                    self.emit(DriverEvent::Disconnected(format!("capture/send failed: {e}")));
                    return;
                }
                if self.last_state_check.elapsed() >= Duration::from_millis(500) {
                    self.last_state_check = Instant::now();
                    if let Err(e) = self.maybe_publish_state() {
                        self.emit(DriverEvent::Disconnected(format!("send failed: {e}")));
                        return;
                    }
                }
            }

            // 7. Poll transport briefly so commands/timers remain responsive
            let poll = self.next_poll_timeout();
            match self.t.recv(poll) {
                Ok(Some(Incoming::Text(t))) => match BrainEvent::parse(&t) {
                    Ok(ev) => {
                        if let Err(e) = self.handle_brain_event(ev) {
                            self.emit(DriverEvent::Disconnected(format!("send failed: {e}")));
                            return;
                        }
                    }
                    Err(e) => self.log(format!("ignored bad brain frame: {e}")),
                },
                Ok(Some(Incoming::Binary(b))) => {
                    if let Ok((MediaKind::VoiceOut, ts, seq, payload)) = media::decode(&b)
                        && self.cfg.speak_live
                        && !self.stopped
                    {
                        self.emit(DriverEvent::VoiceOut {
                            ts,
                            seq,
                            pcm16_le: payload.to_vec(),
                        });
                    }
                }
                Ok(Some(Incoming::Closed)) => {
                    self.emit(DriverEvent::Disconnected("brain closed the session".into()));
                    return;
                }
                Ok(None) => {}
                Err(e) => {
                    self.emit(DriverEvent::Disconnected(e));
                    return;
                }
            }
        }
    }

    fn next_poll_timeout(&self) -> Duration {
        let mut d = Duration::from_millis(10);
        if self.in_flight.is_none() && !self.queue.is_empty() {
            return Duration::from_millis(1);
        }
        let now = Instant::now();
        if let Some(ref w) = self.active_wait {
            let rem = w.deadline.saturating_duration_since(now);
            d = d.min(rem.max(Duration::from_millis(1)));
        }
        for c in self.pending_confirms.values() {
            let rem = c.deadline.saturating_duration_since(now);
            d = d.min(rem.max(Duration::from_millis(1)));
        }
        d
    }

    fn send_session_create(&mut self) -> Result<(), String> {
        let mut modes = vec![Mode::DryRun];
        if self.cfg.mode != Mode::DryRun {
            modes.push(self.cfg.mode);
        }
        let (target_app, capture_mode) = match &self.cfg.scope {
            CaptureScope::Private { name, .. } => (Some(name.clone()), CaptureMode::App),
            CaptureScope::FullScreen { .. } => (None, CaptureMode::Screen),
        };
        let input_backend = if matches!(self.cfg.mode, Mode::DryRun | Mode::Guide) {
            "none".to_string()
        } else {
            self.b.input.name().to_string()
        };
        let create = SessionCreate {
            client: self.cfg.client_name.clone(),
            displays: self.b.capture.displays(),
            modes,
            mode: self.cfg.mode,
            input_backend,
            target_app,
            capabilities: CAPABILITIES.iter().map(|c| c.to_string()).collect(),
            drive_consent: Some(self.cfg.drive_consent),
            capture: Some(capture_mode),
            confirmations: (!self.cfg.confirmations).then_some(false),
        };
        self.send(ev::SESSION_CREATE, &create)?;
        self.log(format!("connecting to brain, mode {}", self.cfg.mode.as_str()));
        Ok(())
    }

    /// Returns `Ok(true)` if the driver should close.
    fn handle_driver_cmd(&mut self, cmd: DriverCommand) -> Result<bool, String> {
        match cmd {
            DriverCommand::SendText(text) => {
                self.resume_input();
                self.send(ev::INPUT_TEXT_APPEND, &json!({ "text": text }))?;
            }
            DriverCommand::Stop => {
                self.stopped = true;
                self.halt(Some(NackScope::Escape))?;
            }
            DriverCommand::ResumeInput => {
                self.resume_input();
            }
            DriverCommand::SetSpeech(speak_live) => {
                self.cfg.speak_live = speak_live;
            }
            DriverCommand::SetSettings(patch) => {
                if let Some(v) = patch.capture_enabled {
                    self.cfg.capture_enabled = v;
                }
                if let Some(v) = patch.speak_live {
                    self.cfg.speak_live = v;
                }
                if let Some(tol) = patch.pointer_tolerance {
                    self.cfg.pointer_tolerance = tol;
                    self.arbiter.apply(tol.effective(self.cfg.mode));
                }
                if let Some(v) = patch.confirmations {
                    self.cfg.confirmations = v;
                }
                if let Some(v) = patch.stale_ms {
                    self.cfg.stale_ms = v;
                    self.history.stale_ms = v;
                }
            }
            DriverCommand::AudioChunk { pcm16_le, seq } => {
                let frame = media::encode(MediaKind::AudioIn, self.now(), seq, &pcm16_le);
                self.t.send_binary(frame)?;
            }
            DriverCommand::AudioEnd { pointer } => {
                let p = pointer.or_else(|| self.current_pointer()).map(|p| Point {
                    x: p.x.round(),
                    y: p.y.round(),
                });
                self.send(ev::INPUT_AUDIO_END, &InputAudioEnd { pointer: p })?;
            }
            DriverCommand::LiveStart { provider } => {
                self.resume_input();
                self.send(ev::LIVE_START, &LiveStart { provider })?;
            }
            DriverCommand::LiveStop => {
                self.send(ev::LIVE_STOP, &json!({}))?;
            }
            DriverCommand::Confirm { confirm_id, approved } => {
                if self.pending_confirms.remove(&confirm_id).is_some() {
                    self.send(ev::CONFIRM_REPLY, &ConfirmReply { confirm_id, approved })?;
                }
            }
            DriverCommand::UserInput(e) => {
                if let (Some(x), Some(y)) = (e.x, e.y) {
                    self.pointer = Point { x, y };
                }
                if !e.is_ours()
                    && matches!(e.kind, UserEventKind::KeyDown { escape: true })
                {
                    self.emit(DriverEvent::Escape);
                }
                let interrupts = safety::interrupts_on_input(
                    self.cfg.mode,
                    self.cfg.interrupt_on_user_input,
                );
                let busy = interrupts && (self.is_busy() || !self.held.is_empty());
                match self.arbiter.observe(e, busy) {
                    Decision::Ignore => {}
                    Decision::Interrupt => {
                        self.halt(Some(NackScope::UserInput))?;
                    }
                    Decision::KillAll => {
                        self.halt(Some(NackScope::Escape))?;
                        self.stopped = true;
                    }
                }
            }
            DriverCommand::SetFrontmost { binding, name } => {
                self.frontmost = binding.zip(name);
            }
            DriverCommand::SetPointer(p) => {
                self.pointer = p;
            }
            DriverCommand::TaskAction { action, task_id } => {
                let id_val = task_id
                    .parse::<i64>()
                    .map(Value::from)
                    .unwrap_or_else(|_| Value::String(task_id));
                self.send(action.event_name(), &TaskAction { task_id: id_val })?;
            }
            DriverCommand::Close => {
                self.stopped = true;
                let _ = self.halt(None);
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn resume_input(&mut self) {
        self.stopped = false;
        self.arbiter.kill.reset();
    }

    fn expire_confirms(&mut self) -> Result<(), String> {
        let now = Instant::now();
        let expired: Vec<String> = self
            .pending_confirms
            .iter()
            .filter(|(_, p)| now >= p.deadline)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.pending_confirms.remove(&id);
            self.send(ev::CONFIRM_REPLY, &ConfirmReply { confirm_id: id, approved: false })?;
        }
        Ok(())
    }

    fn halt(&mut self, scope: Option<NackScope>) -> Result<(), String> {
        let mut ids = Vec::new();
        if let Some(c) = self.in_flight.take() {
            ids.push(c.cmd_id);
        }
        while let Some(c) = self.queue.pop_front() {
            ids.push(c.cmd_id);
        }
        self.active_wait = None;
        self.generation = self.generation.wrapping_add(1);
        let (released, evs) = self.held.release_all();
        if !evs.is_empty() && !matches!(self.cfg.mode, Mode::DryRun | Mode::Guide) {
            let _ = self.b.input.post(&evs, self.cfg.mode, self.binding());
        }
        if let Some(scope) = scope {
            if scope == NackScope::Escape {
                self.emit(DriverEvent::Escape);
            }
            if !ids.is_empty() || scope == NackScope::Escape || !released.is_empty() {
                self.send(
                    ev::INPUT_NACK,
                    &InputNack { scope, cmd_ids: ids.clone(), released: released.clone() },
                )?;
                self.log(format!("nack {:?} cmds={ids:?} released={released:?}", scope));
            }
        }
        Ok(())
    }

    fn current_pointer(&self) -> Option<Point> {
        self.b.capture.pointer().or(Some(self.pointer))
    }

    fn current_frontmost(&self) -> Option<(TargetBinding, String)> {
        self.b.capture.frontmost().or_else(|| self.frontmost.clone())
    }

    fn maybe_publish_state(&mut self) -> Result<(), String> {
        if self.is_busy() {
            return Ok(());
        }
        let p = self.current_pointer().unwrap_or(Point { x: 0.0, y: 0.0 });
        let front = self.current_frontmost();
        let front_ref = front.as_ref().map(|(b, n)| (*b, n.as_str()));
        let frontmost_app = privacy::frontmost_name_for_wire(front_ref, &self.cfg.scope);
        let state = ClientState {
            held: self.held.names(),
            frontmost_app,
            pointer: Point { x: p.x.round(), y: p.y.round() },
            drive_consent: Some(self.cfg.drive_consent),
        };
        let mut coarse = state.clone();
        coarse.pointer = Point {
            x: (p.x / 50.0).round() * 50.0,
            y: (p.y / 50.0).round() * 50.0,
        };
        if self.last_coarse_state.as_ref() == Some(&coarse) {
            return Ok(());
        }
        self.last_coarse_state = Some(coarse);
        self.send(ev::CLIENT_STATE, &state)
    }

    fn maybe_capture(&mut self) -> Result<(), String> {
        if !self.cfg.capture_enabled || self.stopped || self.guard.tripped().is_some() {
            return Ok(());
        }
        let min_interval = Duration::from_secs_f64(1.0 / self.cfg.max_fps.max(0.1));
        if let Some(last) = self.last_capture_attempt
            && last.elapsed() < min_interval
        {
            return Ok(());
        }
        self.last_capture_attempt = Some(Instant::now());

        let display = self.cfg.scope.display();
        let Some(bounds) = self.b.capture.display_bounds(display) else {
            return Ok(());
        };
        let windows = self.b.capture.windows();
        let plan = match privacy::plan_capture(&self.cfg.scope, bounds, &windows) {
            Ok(p) => p,
            Err(why) => {
                self.log(format!("no frame: {why:?}"));
                return Ok(());
            }
        };
        let frame = match self.b.capture.grab(display, &plan) {
            Ok(f) => f,
            Err(e) => {
                self.log(format!("capture failed: {e}"));
                return Ok(());
            }
        };
        if !self.guard.allow(frame.owner, self.b.probe.as_ref()) {
            self.log(format!("capture stopped: {}", self.guard.tripped().unwrap_or("guard")));
            return Ok(());
        }

        // Change detection: FrameGate if backend supplies a luma grid, else JPEG byte diff
        let luma_grid = self.b.capture.last_luma_grid();
        let changed_rect: Option<Vec<i64>> = if let Some(grid) = luma_grid.as_deref() {
            self.gate.feed(grid, frame.width, frame.height).map(|r| r.to_vec())
        } else if self.last_jpeg.as_deref() != Some(frame.jpeg.as_slice()) {
            self.last_jpeg = Some(frame.jpeg.clone());
            Some(vec![0, 0, frame.width as i64, frame.height as i64])
        } else {
            None
        };

        let is_heartbeat = changed_rect.is_none();
        if is_heartbeat {
            if let Some(last_sent) = self.last_frame_sent
                && last_sent.elapsed() < self.cfg.heartbeat
            {
                return Ok(());
            }
        }
        let wire_changed_rect = Some(changed_rect.unwrap_or_default());

        self.seq += 1;
        let seq = self.seq;
        let ts = self.now();
        let size = [frame.width, frame.height];
        self.t.send_binary(media::encode(MediaKind::ScreenFrame, ts, seq, &frame.jpeg))?;
        let private = plan.keep.is_some();
        let meta = FrameMeta {
            seq,
            width: frame.width,
            height: frame.height,
            display,
            scale: frame.width as f64 / plan.region[2],
            changed_rect: wire_changed_rect.clone(),
            region: private.then_some(plan.region),
            windows: plan.windows,
        };
        self.send(ev::FRAME_META, &meta)?;
        self.last_frame_sent = Some(Instant::now());
        self.history
            .record_with_grid(seq, ts, wire_changed_rect, Some(size), luma_grid);
        self.frames.push_back((seq, Mapping { region: plan.region, frame: size }));
        while self.frames.len() > KEEP_FRAMES {
            self.frames.pop_front();
        }
        if let Some(target) = self.binding() {
            self.send_table(target, seq, plan.region, size)?;
        }
        Ok(())
    }

    fn send_table(
        &mut self,
        target: TargetBinding,
        seq: u32,
        region: [f64; 4],
        size: [u32; 2],
    ) -> Result<(), String> {
        let tree = match self.b.ax.tree(target, region, size) {
            Ok(t) => t,
            Err(e) => {
                self.log(format!("ax read failed: {e}"));
                return Ok(());
            }
        };
        let (elements, truncated) = privacy::element_table(&tree, target, size);
        if self.last_table.as_ref() == Some(&(elements.clone(), size))
            && let Some((table, _)) = self.tables.back()
        {
            let table = table.clone();
            return self.send(
                ev::AX_ELEMENTS,
                &AxElements {
                    table,
                    frame_seq: seq,
                    frame: size,
                    elements: None,
                    truncated: None,
                    unchanged: Some(true),
                },
            );
        }
        self.table_serial += 1;
        let table = format!("t{}", self.table_serial);
        self.tables.push_back((table.clone(), elements.clone()));
        while self.tables.len() > KEEP_TABLES {
            self.tables.pop_front();
        }
        self.last_table = Some((elements.clone(), size));
        self.send(
            ev::AX_ELEMENTS,
            &AxElements {
                table,
                frame_seq: seq,
                frame: size,
                elements: Some(elements),
                truncated: truncated.then_some(true),
                unchanged: None,
            },
        )
    }

    fn handle_brain_event(&mut self, event: BrainEvent) -> Result<(), String> {
        match event {
            BrainEvent::SessionCreated(c) => {
                self.session = Some(c.session.clone());
                self.emit(DriverEvent::Connected(c));
                // Grab an initial frame promptly on connect
                self.maybe_capture()?;
            }
            BrainEvent::Label(l) => {
                if matches!(l.label.as_str(), "Paused" | "Listening") {
                    self.halt(None)?;
                }
                self.emit(DriverEvent::Label(l));
            }
            BrainEvent::Commands(c) => {
                for mut w in c.cmds {
                    if w.frame_seq.is_none() {
                        w.frame_seq = c.frame_seq;
                    }
                    self.queue.push_back(w);
                }
            }
            BrainEvent::SafetyStarted(s) => {
                self.emit(DriverEvent::Safety { event: s, finished: false });
            }
            BrainEvent::SafetyFinished(s) => {
                self.emit(DriverEvent::Safety { event: s, finished: true });
            }
            BrainEvent::ConfirmRequest(r) => {
                if self.cfg.confirm_via_events {
                    let countdown_s = r.countdown_s.clamp(1.0, 10.0);
                    self.pending_confirms.insert(
                        r.confirm_id.clone(),
                        PendingConfirm {
                            deadline: Instant::now() + Duration::from_secs_f64(countdown_s),
                        },
                    );
                    self.emit(DriverEvent::ConfirmRequest {
                        confirm_id: r.confirm_id,
                        cmd_id: r.cmd_id,
                        summary: r.summary,
                        countdown_s,
                    });
                } else {
                    let approved = self.cfg.confirm_policy == ConfirmPolicy::Approve && !self.stopped;
                    self.log(format!("confirm {:?}: {}", approved, r.summary));
                    self.send(
                        ev::CONFIRM_REPLY,
                        &ConfirmReply { confirm_id: r.confirm_id, approved },
                    )?;
                }
            }
            BrainEvent::InkDraw(i) => {
                let rect = self.frames.back().map(|(_, m)| {
                    let x = i.params.get("x").and_then(Value::as_f64).unwrap_or(0.0);
                    let y = i.params.get("y").and_then(Value::as_f64).unwrap_or(0.0);
                    let w = i
                        .params
                        .get("w")
                        .and_then(Value::as_f64)
                        .or_else(|| i.params.get("r").and_then(Value::as_f64).map(|r| r * 2.0))
                        .unwrap_or(40.0);
                    let h = i.params.get("h").and_then(Value::as_f64).unwrap_or(w);
                    let (ax, ay) = m.to_global_f64(x, y);
                    let (bx, by) = m.to_global_f64(x + w, y + h);
                    [ax, ay, bx - ax, by - ay]
                });
                let text = i.params.get("text").and_then(Value::as_str).map(String::from);
                let ttl_ms = i.ttl_ms.unwrap_or(1200);
                self.emit(DriverEvent::Ink(InkDrawEvent { raw: i, rect, text, ttl_ms }));
            }
            BrainEvent::Say(s) => {
                self.emit(DriverEvent::Say(s.text));
            }
            BrainEvent::TaskUpdated(t) => {
                self.emit(DriverEvent::TaskUpdated(t));
            }
            BrainEvent::ClockReport(c) => {
                self.emit(DriverEvent::Clock(c));
            }
            BrainEvent::Error(e) => {
                self.emit(DriverEvent::Error(e));
            }
            BrainEvent::LiveState(l) => {
                self.emit(DriverEvent::LiveState(l));
            }
            BrainEvent::LiveTranscript(t) => {
                self.emit(DriverEvent::LiveTranscript(t));
            }
            BrainEvent::LiveActivity(a) => {
                self.emit(DriverEvent::LiveActivity(a));
            }
            BrainEvent::AxQuery(q) => {
                self.answer_ax_query(&q)?;
            }
            BrainEvent::Other(name) => {
                self.log(format!("unhandled event {name}"));
            }
        }
        Ok(())
    }

    fn answer_ax_query(&mut self, q: &AxQuery) -> Result<(), String> {
        let mapping = self.frames.back().map(|(_, m)| *m);
        let target_info = match &self.cfg.scope {
            CaptureScope::Private { binding, name, .. } => Some((*binding, name.clone())),
            CaptureScope::FullScreen { .. } => self.current_frontmost(),
        };
        let (app, elements, windows, frame) = match (target_info, mapping) {
            (Some((target, name)), Some(m)) => {
                let tree = self.b.ax.tree(target, m.region, m.frame).unwrap_or_default();
                let (els, _) = privacy::element_table(&tree, target, m.frame);
                let wins =
                    privacy::window_rects_in_frame(&self.b.capture.windows(), target, m.region, m.frame);
                (Some(name), els, (!wins.is_empty()).then_some(wins), Some(m.frame))
            }
            (Some((_, name)), None) => (Some(name), Vec::new(), None, None),
            _ => (None, Vec::new(), None, None),
        };
        self.send(
            ev::AX_RESULT,
            &AxResult { query_id: q.query_id.clone(), app, elements, windows, frame },
        )
    }

    fn pump_one(&mut self) -> Result<(), String> {
        let Some(cmd) = self.queue.pop_front() else {
            return Ok(());
        };
        self.in_flight = Some(cmd.clone());
        let ticket = self.generation;

        if self.stopped {
            return self.fail_cmd(cmd, "mode_unavailable");
        }
        let effective_mode = if cmd.mode == Some(Mode::DryRun) {
            Mode::DryRun
        } else {
            self.cfg.mode
        };
        if let Err(e) = safety::check_mode(
            self.cfg.mode,
            cmd.mode,
            self.cfg.drive_consent,
            self.binding().is_some(),
        ) {
            return self.fail_cmd(cmd, &e);
        }

        let seq = cmd.frame_seq.or(cmd.seq);
        let mapping = seq
            .and_then(|s| self.frames.iter().find(|(fs, _)| *fs == s).map(|(_, m)| *m))
            .or_else(|| if seq.is_none() { self.frames.back().map(|(_, m)| *m) } else { None });
        let (w, h) = mapping
            .map(|m| (Some(m.frame[0] as i64), Some(m.frame[1] as i64)))
            .unwrap_or((None, None));
        let line = match lines::parse_with_bounds(&cmd.line, w, h) {
            Ok(l) => l,
            Err(e) => return self.fail_cmd(cmd, &format!("bad_command: {e}")),
        };

        if effective_mode == Mode::Guide && !line.is_guide_safe() {
            return self.fail_cmd(cmd, safety::GUIDE_REFUSAL);
        }

        let target_point = line.point().and_then(|(x, y)| {
            mapping.map(|m| {
                let (gx, gy) = m.to_global_f64(x as f64, y as f64);
                Point { x: gx, y: gy }
            })
        });

        if line.is_element() {
            let (res, via, target, mark) = self.run_element(&cmd, &line, effective_mode);
            if let Some(m) = mark {
                self.emit(DriverEvent::Guide(m));
            }
            return self.finish_cmd(cmd, res, via, target, None);
        }

        if line.posts_input()
            && let Some(pt) = line.point()
            && self.history.is_stale(seq, self.now(), Some(pt), 48)
        {
            return self.fail_cmd(cmd, "stale_target");
        }

        // Non-blocking `wait`: schedule deadline and return to event loop so Stop can interrupt it
        if let Line::Wait { ms } = line {
            self.active_wait = Some(ActiveWait {
                cmd,
                ticket,
                deadline: Instant::now() + Duration::from_millis(ms),
            });
            return Ok(());
        }

        if line.is_show() {
            if let Some(mark) = guide_mark_for(&line, mapping.as_ref(), None) {
                self.emit(DriverEvent::Guide(mark));
            }
            let res = CommandResult {
                cmd_id: cmd.cmd_id.clone(),
                ok: true,
                at: self.now(),
                error: None,
                observed: Some(json!({ "via": "overlay" })),
            };
            return self.finish_cmd(cmd, res, "overlay".into(), target_point, None);
        }

        if !line.posts_input() {
            let res = CommandResult {
                cmd_id: cmd.cmd_id.clone(),
                ok: true,
                at: self.now(),
                error: None,
                observed: Some(json!({ "via": "noop" })),
            };
            return self.finish_cmd(cmd, res, "noop".into(), target_point, None);
        }

        if let Line::Open { target } = &line {
            return if effective_mode == Mode::DryRun {
                let res = CommandResult {
                    cmd_id: cmd.cmd_id.clone(),
                    ok: true,
                    at: self.now(),
                    error: None,
                    observed: Some(json!({ "via": "dry-run", "open": "app" })),
                };
                self.finish_cmd(cmd, res, "dry-run".into(), None, None)
            } else {
                match self.b.input.open(target, effective_mode, self.binding()) {
                    Ok(via) => {
                        let res = CommandResult {
                            cmd_id: cmd.cmd_id.clone(),
                            ok: true,
                            at: self.now(),
                            error: None,
                            observed: Some(json!({ "via": via, "open": target })),
                        };
                        self.finish_cmd(cmd, res, via.to_string(), None, None)
                    }
                    Err(e) => self.fail_cmd(cmd, &e),
                }
            };
        }

        if line.point().is_some() && mapping.is_none() {
            return self.fail_cmd(cmd, "no_frame_mapping");
        }

        let mut plan_held = self.held.clone();
        let events = match plan::plan_with_held(&line, mapping.as_ref(), &mut plan_held) {
            Ok(e) => e,
            Err(e) => return self.fail_cmd(cmd, &e),
        };
        if effective_mode == Mode::DryRun {
            self.held = plan_held;
            let planned: Vec<String> = events.iter().take(12).map(ToString::to_string).collect();
            let res = CommandResult {
                cmd_id: cmd.cmd_id.clone(),
                ok: true,
                at: self.now(),
                error: None,
                observed: Some(json!({ "via": "dry-run", "planned": planned })),
            };
            return self.finish_cmd(cmd, res, "dry-run".into(), target_point, None);
        }
        match self.b.input.post(&events, effective_mode, self.binding()) {
            Ok(via) => {
                self.held = plan_held;
                let res = CommandResult {
                    cmd_id: cmd.cmd_id.clone(),
                    ok: true,
                    at: self.now(),
                    error: None,
                    observed: Some(json!({ "via": via })),
                };
                self.finish_cmd(cmd, res, via.to_string(), target_point, None)
            }
            Err(e) => self.fail_cmd(cmd, &e),
        }
    }

    fn run_element(
        &mut self,
        cmd: &WireCommand,
        line: &Line,
        effective_mode: Mode,
    ) -> (CommandResult, String, Option<Point>, Option<GuideMark>) {
        let at = self.now();
        let fail = |err: &str| {
            (
                CommandResult {
                    cmd_id: cmd.cmd_id.clone(),
                    ok: false,
                    at,
                    error: Some(err.into()),
                    observed: None,
                },
                "none".into(),
                None,
                None,
            )
        };
        let Some(target) = self.binding() else {
            return fail("no_target_app");
        };
        let Some(r) = cmd.element.as_ref() else {
            return fail("bad_command: element line without a table");
        };
        let Some(n) = line.element() else {
            return fail("bad_command: not an element command");
        };
        if n != r.n {
            return fail("bad_command: element id differs from the table reference");
        }
        let Some((_, table)) = self.tables.iter().find(|(t, _)| *t == r.table) else {
            return fail("stale_target");
        };
        let Some(el) = table.iter().find(|e| e.n == Some(n)).cloned() else {
            return fail("stale_target");
        };
        let Some(m) = self.frames.back().map(|(_, m)| *m) else {
            return fail("no_frame_mapping");
        };
        let tree = match self.b.ax.tree(target, m.region, m.frame) {
            Ok(t) => t,
            Err(e) => return fail(&e),
        };
        let (now_els, _) = privacy::element_table(&tree, target, m.frame);
        let same = |e: &AxElement| {
            e.role == el.role
                && (e.title.as_ref(), e.label.as_ref(), e.placeholder.as_ref(), e.id.as_ref())
                    == (el.title.as_ref(), el.label.as_ref(), el.placeholder.as_ref(), el.id.as_ref())
                && (e.x - el.x).abs() <= 1
                && (e.y - el.y).abs() <= 1
                && (e.w - el.w).abs() <= 1
                && (e.h - el.h).abs() <= 1
        };
        let Some(current) = now_els.into_iter().find(same) else {
            return fail("stale_target");
        };
        let (cx, cy) = m.to_global_f64(
            current.x as f64 + current.w as f64 / 2.0,
            current.y as f64 + current.h as f64 / 2.0,
        );
        let center = Some(Point { x: cx, y: cy });
        let read_back =
            json!({ "role": current.role, "title": current.title, "label": current.label });
        if matches!(line, Line::PointElement { .. }) {
            let (ax, ay) = m.to_global_f64(current.x as f64, current.y as f64);
            let (bx, by) =
                m.to_global_f64((current.x + current.w) as f64, (current.y + current.h) as f64);
            let rect = [ax, ay, bx - ax, by - ay];
            let mark = guide_mark_for(line, Some(&m), Some(rect));
            return (
                CommandResult {
                    cmd_id: cmd.cmd_id.clone(),
                    ok: true,
                    at: self.now(),
                    error: None,
                    observed: Some(json!({ "via": "overlay", "element": read_back })),
                },
                "overlay".into(),
                center,
                mark,
            );
        }
        let action = match line {
            Line::PressElement { .. } => AxAction::Press,
            Line::FocusElement { .. } => AxAction::Focus,
            Line::TypeElement { text, .. } => AxAction::Insert(text.clone()),
            _ => unreachable!(),
        };
        if current.enabled == Some(false) && action != AxAction::Focus {
            return fail("element_disabled");
        }
        if effective_mode == Mode::DryRun {
            let verb = match action {
                AxAction::Press => "press",
                AxAction::Focus => "focus",
                AxAction::Insert(_) => "insert",
            };
            return (
                CommandResult {
                    cmd_id: cmd.cmd_id.clone(),
                    ok: true,
                    at: self.now(),
                    error: None,
                    observed: Some(json!({
                        "via": "dry-run",
                        "planned": [format!("ax {verb} #{n}")],
                        "element": read_back,
                    })),
                },
                "dry-run".into(),
                center,
                None,
            );
        }
        match self.b.ax.act(target, &current, &action) {
            Ok(via) => (
                CommandResult {
                    cmd_id: cmd.cmd_id.clone(),
                    ok: true,
                    at: self.now(),
                    error: None,
                    observed: Some(json!({ "via": via, "element": read_back })),
                },
                via.to_string(),
                center,
                None,
            ),
            Err(e) => fail(&e),
        }
    }

    fn fail_cmd(&mut self, cmd: WireCommand, err: &str) -> Result<(), String> {
        let res = CommandResult {
            cmd_id: cmd.cmd_id.clone(),
            ok: false,
            at: self.now(),
            error: Some(err.into()),
            observed: None,
        };
        self.finish_cmd(cmd, res, "none".into(), None, None)
    }

    fn finish_cmd(
        &mut self,
        cmd: WireCommand,
        res: CommandResult,
        via: String,
        target: Option<Point>,
        local_note: Option<String>,
    ) -> Result<(), String> {
        if self.in_flight.as_ref().map(|c| c.cmd_id.as_str()) != Some(cmd.cmd_id.as_str()) {
            return Ok(());
        }
        self.in_flight = None;
        self.send(ev::COMMAND_RESULTS, &CommandResults { results: vec![res.clone()] })?;
        self.emit(DriverEvent::CommandDone { cmd, result: res, via, target, local_note });
        Ok(())
    }
}

/// Convert a show command (`point`, `circle`, `arrow`, `highlight`, `clear`) to a
/// [`GuideMark`] in global points (mirrors Swift `ClientSession.mark`).
pub fn guide_mark_for(
    line: &Line,
    mapping: Option<&Mapping>,
    element_rect: Option<[f64; 4]>,
) -> Option<GuideMark> {
    let g = |x: i64, y: i64| -> Option<Point> {
        let m = mapping?;
        let (gx, gy) = m.to_global_f64(x as f64, y as f64);
        Some(Point { x: gx, y: gy })
    };
    match line {
        Line::PointAt { x, y, label } => {
            let p = g(*x, *y)?;
            Some(GuideMark {
                kind: "point".into(),
                point: Some(p),
                rect: Some([p.x, p.y, 0.0, 0.0]),
                label: Some(label.clone()),
            })
        }
        Line::PointElement { label, .. } => {
            let r = element_rect?;
            let center = Point { x: r[0] + r[2] / 2.0, y: r[1] + r[3] / 2.0 };
            Some(GuideMark {
                kind: "point".into(),
                point: Some(center),
                rect: Some(r),
                label: Some(label.clone()),
            })
        }
        Line::Circle { x, y, r } => {
            let m = mapping?;
            let p = g(*x, *y)?;
            let rad = (*r as f64) * m.region[2] / (m.frame[0].max(1) as f64);
            Some(GuideMark {
                kind: "circle".into(),
                point: Some(p),
                rect: Some([p.x - rad, p.y - rad, 2.0 * rad, 2.0 * rad]),
                label: None,
            })
        }
        Line::Arrow { x1, y1, x2, y2 } => {
            let a = g(*x1, *y1)?;
            let b = g(*x2, *y2)?;
            Some(GuideMark {
                kind: "arrow".into(),
                point: Some(b),
                rect: Some([a.x, a.y, b.x - a.x, b.y - a.y]),
                label: None,
            })
        }
        Line::Highlight { x, y, w, h } => {
            let a = g(*x, *y)?;
            let b = g(*x + *w - 1, *y + *h - 1)?;
            Some(GuideMark {
                kind: "highlight".into(),
                point: None,
                rect: Some([a.x, a.y, b.x - a.x, b.y - a.y]),
                label: None,
            })
        }
        Line::ClearInk => Some(GuideMark {
            kind: "clear".into(),
            point: None,
            rect: None,
            label: None,
        }),
        _ => None,
    }
}
