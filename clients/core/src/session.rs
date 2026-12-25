//! One client session with the brain: send frames and element tables, run the
//! brain's commands through the mode gate, answer confirmations and queries.
//!
//! Defaults are the safe ones: dry-run mode (plan, post nothing), full-screen
//! capture unless the user picks Private mode, confirmations denied by a
//! client without UI, Esc twice stops everything.
//!
//! For GUI apps that need continuous capture, non-blocking waits, interactive
//! confirmations, and an event channel on a dedicated thread, use [`crate::driver::Driver`].

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Value, json};

use crate::backend::{AxAction, Backends};
use crate::lines::{self, Line};
use crate::media::{self, MediaKind};
use crate::plan::{self, HeldState, Mapping};
use crate::privacy::{self, CaptureScope, FrameGuard, TargetBinding};
use crate::protocol::*;
use crate::safety::{self, ConfirmPolicy, Decision, FrameHistory, InputArbiter, PointerTolerance, UserEvent};
use crate::transport::{Incoming, Transport};

#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// `client` in session.create, e.g. "freefall-windows/0.1".
    pub client_name: String,
    pub mode: Mode,
    pub scope: CaptureScope,
    pub drive_consent: bool,
    /// `confirmations` in `session.create` (default `true`).
    pub confirmations: bool,
    pub confirm: ConfirmPolicy,
    pub stale_ms: f64,
    pub pointer_tolerance: PointerTolerance,
    pub interrupt_on_user_input: Option<bool>,
}

impl ClientConfig {
    pub fn new(client_name: &str) -> Self {
        ClientConfig {
            client_name: client_name.to_string(),
            mode: Mode::DryRun,
            scope: CaptureScope::FullScreen { display: 1 },
            drive_consent: false,
            confirmations: true,
            confirm: ConfirmPolicy::Deny,
            stale_ms: 1500.0,
            pointer_tolerance: PointerTolerance::Standard,
            interrupt_on_user_input: None,
        }
    }
}

pub(crate) const KEEP_FRAMES: usize = 64;
pub(crate) const KEEP_TABLES: usize = 8;

pub struct Client<T: Transport> {
    pub cfg: ClientConfig,
    t: T,
    b: Backends,
    started: Instant,
    ids: u64,
    pub session: Option<String>,
    seq: u32,
    frames: VecDeque<(u32, Mapping)>,
    history: FrameHistory,
    guard: FrameGuard,
    tables: VecDeque<(String, Vec<AxElement>)>,
    last_table: Option<(Vec<AxElement>, [u32; 2])>,
    table_serial: u32,
    arbiter: InputArbiter,
    held: HeldState,
    in_flight: Vec<String>,
    stopped: bool,
    /// Local-only notes (never sent to the brain or a model).
    pub log: Vec<String>,
    pub said: Vec<String>,
    pub labels: Vec<String>,
    pub results: Vec<CommandResult>,
}

impl<T: Transport> Client<T> {
    pub fn new(cfg: ClientConfig, t: T, b: Backends) -> Self {
        let guard = FrameGuard::new(&cfg.scope);
        let history = FrameHistory::new(cfg.stale_ms, KEEP_FRAMES);
        let arbiter = InputArbiter::with_tolerance(cfg.pointer_tolerance.effective(cfg.mode));
        Client {
            cfg,
            t,
            b,
            started: Instant::now(),
            ids: 0,
            session: None,
            seq: 0,
            frames: VecDeque::new(),
            history,
            guard,
            tables: VecDeque::new(),
            last_table: None,
            table_serial: 0,
            arbiter,
            held: HeldState::default(),
            in_flight: Vec::new(),
            stopped: false,
            log: Vec::new(),
            said: Vec::new(),
            labels: Vec::new(),
            results: Vec::new(),
        }
    }

    pub fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }

    fn send(&mut self, kind: &str, data: &impl Serialize) -> Result<(), String> {
        self.ids += 1;
        let text = encode(kind, self.session.as_deref(), self.now(), self.ids, data);
        self.t.send_text(text)
    }

    fn binding(&self) -> Option<TargetBinding> {
        self.cfg.scope.binding()
    }

    /// Send `session.create` and wait for `session.created`.
    pub fn start(&mut self, timeout: Duration) -> Result<SessionCreated, String> {
        let mut modes = vec![Mode::DryRun];
        if self.cfg.mode != Mode::DryRun {
            modes.push(self.cfg.mode);
        }
        let (target_app, capture_mode) = match &self.cfg.scope {
            CaptureScope::Private { name, .. } => (Some(name.clone()), CaptureMode::App),
            CaptureScope::FullScreen { .. } => (None, CaptureMode::Screen),
        };
        let capabilities: Vec<String> = CAPABILITIES.iter().map(|c| c.to_string()).collect();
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
            capabilities,
            drive_consent: Some(self.cfg.drive_consent),
            capture: Some(capture_mode),
            confirmations: (!self.cfg.confirmations).then_some(false),
        };
        self.send(ev::SESSION_CREATE, &create)?;
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(BrainEvent::SessionCreated(c)) = self.pump(deadline - Instant::now())? {
                return Ok(c);
            }
        }
        Err("no session.created from the brain".into())
    }

    pub fn resume_input(&mut self) {
        self.stopped = false;
        self.arbiter.kill.reset();
    }

    pub fn user_stop(&mut self) -> Result<(), String> {
        self.stopped = true;
        let released = self.release_all();
        let ids = std::mem::take(&mut self.in_flight);
        self.send(ev::INPUT_NACK, &InputNack { scope: NackScope::Escape, cmd_ids: ids, released })
    }

    pub fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.resume_input();
        self.send(ev::INPUT_TEXT_APPEND, &json!({ "text": text }))
    }

    pub fn send_audio(&mut self, pcm16_le: &[u8], seq: u32) -> Result<(), String> {
        self.t.send_binary(media::encode(MediaKind::AudioIn, self.now(), seq, pcm16_le))
    }

    pub fn end_audio(&mut self, pointer: Option<Point>) -> Result<(), String> {
        let p = pointer.map(|p| Point { x: p.x.round(), y: p.y.round() });
        self.send(ev::INPUT_AUDIO_END, &InputAudioEnd { pointer: p })
    }

    pub fn start_live(&mut self, provider: Option<String>) -> Result<(), String> {
        self.resume_input();
        self.send(ev::LIVE_START, &LiveStart { provider })
    }

    pub fn stop_live(&mut self) -> Result<(), String> {
        self.send(ev::LIVE_STOP, &json!({}))
    }

    pub fn task_action(&mut self, kind: &str, task_id: Value) -> Result<(), String> {
        self.send(kind, &TaskAction { task_id })
    }

    /// Capture and send one frame if the scope allows it, then the target's
    /// element table (Private mode). Returns whether a frame was sent.
    pub fn capture_once(&mut self) -> Result<bool, String> {
        if self.stopped || self.guard.tripped().is_some() {
            return Ok(false);
        }
        let display = self.cfg.scope.display();
        let bounds = self.b.capture.display_bounds(display).ok_or("unknown display")?;
        let windows = self.b.capture.windows();
        let plan = match privacy::plan_capture(&self.cfg.scope, bounds, &windows) {
            Ok(p) => p,
            Err(why) => {
                self.log.push(format!("no frame: {why:?}"));
                return Ok(false);
            }
        };
        let frame = self.b.capture.grab(display, &plan)?;
        if !self.guard.allow(frame.owner, self.b.probe.as_ref()) {
            self.log.push(format!("capture stopped: {}", self.guard.tripped().unwrap_or("guard")));
            return Ok(false);
        }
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
            changed_rect: None,
            region: private.then_some(plan.region),
            windows: plan.windows,
        };
        self.send(ev::FRAME_META, &meta)?;
        self.history.record(seq, ts, None);
        self.frames.push_back((seq, Mapping { region: plan.region, frame: size }));
        while self.frames.len() > KEEP_FRAMES {
            self.frames.pop_front();
        }
        if let Some(target) = self.binding() {
            self.send_table(target, seq, plan.region, size)?;
        }
        Ok(true)
    }

    fn send_table(&mut self, target: TargetBinding, seq: u32, region: [f64; 4], size: [u32; 2]) -> Result<(), String> {
        let tree = self.b.ax.tree(target, region, size)?;
        let (elements, truncated) = privacy::element_table(&tree, target, size);
        if self.last_table.as_ref() == Some(&(elements.clone(), size))
            && let Some((table, _)) = self.tables.back()
        {
            let table = table.clone();
            return self.send(
                ev::AX_ELEMENTS,
                &AxElements { table, frame_seq: seq, frame: size, elements: None, truncated: None, unchanged: Some(true) },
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

    /// Receive and handle at most one message.
    pub fn pump(&mut self, timeout: Duration) -> Result<Option<BrainEvent>, String> {
        let text = match self.t.recv(timeout)? {
            None | Some(Incoming::Binary(_)) => return Ok(None),
            Some(Incoming::Closed) => return Err("brain closed the session".into()),
            Some(Incoming::Text(t)) => t,
        };
        let event = BrainEvent::parse(&text)?;
        self.handle(&event)?;
        Ok(Some(event))
    }

    fn handle(&mut self, event: &BrainEvent) -> Result<(), String> {
        match event {
            BrainEvent::SessionCreated(c) => self.session = Some(c.session.clone()),
            BrainEvent::Label(l) => self.labels.push(l.label.clone()),
            BrainEvent::Say(s) => self.said.push(s.text.clone()),
            BrainEvent::Error(e) => self.log.push(format!("brain error {}: {}", e.code, e.message)),
            BrainEvent::Commands(c) => {
                let cmds: Vec<WireCommand> = c
                    .cmds
                    .iter()
                    .cloned()
                    .map(|mut w| {
                        if w.frame_seq.is_none() {
                            w.frame_seq = c.frame_seq;
                        }
                        w
                    })
                    .collect();
                self.in_flight = cmds.iter().map(|c| c.cmd_id.clone()).collect();
                let results: Vec<CommandResult> = cmds.iter().map(|c| self.execute(c)).collect();
                self.in_flight.clear();
                self.results.extend(results.iter().cloned());
                self.send(ev::COMMAND_RESULTS, &CommandResults { results })?;
            }
            BrainEvent::ConfirmRequest(r) => {
                let approved = self.cfg.confirm == ConfirmPolicy::Approve && !self.stopped;
                self.log.push(format!("confirm {:?}: {}", approved, r.summary));
                self.send(ev::CONFIRM_REPLY, &ConfirmReply { confirm_id: r.confirm_id.clone(), approved })?;
            }
            BrainEvent::AxQuery(q) => {
                // Only within current capture scope: bound target in Private mode;
                // frontmost app (if backend reports it) in FullScreen mode.
                let mapping = self.frames.back().map(|(_, m)| *m);
                let target_info = match &self.cfg.scope {
                    CaptureScope::Private { binding, name, .. } => Some((*binding, name.clone())),
                    CaptureScope::FullScreen { .. } => self.b.capture.frontmost(),
                };
                let (app, elements, windows, frame) = match (target_info, mapping) {
                    (Some((target, name)), Some(m)) => {
                        let tree = self.b.ax.tree(target, m.region, m.frame)?;
                        let (els, _) = privacy::element_table(&tree, target, m.frame);
                        let wins = privacy::window_rects_in_frame(&self.b.capture.windows(), target, m.region, m.frame);
                        (Some(name), els, (!wins.is_empty()).then_some(wins), Some(m.frame))
                    }
                    (Some((_, name)), None) => (Some(name), Vec::new(), None, None),
                    _ => (None, Vec::new(), None, None),
                };
                self.send(ev::AX_RESULT, &AxResult { query_id: q.query_id.clone(), app, elements, windows, frame })?;
            }
            BrainEvent::SafetyStarted(_)
            | BrainEvent::SafetyFinished(_)
            | BrainEvent::InkDraw(_)
            | BrainEvent::TaskUpdated(_)
            | BrainEvent::ClockReport(_)
            | BrainEvent::LiveState(_)
            | BrainEvent::LiveTranscript(_)
            | BrainEvent::LiveActivity(_)
            | BrainEvent::Other(_) => {}
        }
        Ok(())
    }

    fn execute(&mut self, c: &WireCommand) -> CommandResult {
        let outcome = self.run(c);
        let at = self.now();
        match outcome {
            Ok(observed) => CommandResult { cmd_id: c.cmd_id.clone(), ok: true, at, error: None, observed: Some(observed) },
            Err(error) => CommandResult { cmd_id: c.cmd_id.clone(), ok: false, at, error: Some(error), observed: None },
        }
    }

    fn run(&mut self, c: &WireCommand) -> Result<Value, String> {
        if self.stopped {
            return Err("mode_unavailable".into());
        }
        let effective_mode = if c.mode == Some(Mode::DryRun) { Mode::DryRun } else { self.cfg.mode };
        safety::check_mode(self.cfg.mode, c.mode, self.cfg.drive_consent, self.binding().is_some())?;
        let seq = c.frame_seq.or(c.seq);
        let mapping = seq
            .and_then(|s| self.frames.iter().find(|(fs, _)| *fs == s).map(|(_, m)| *m))
            .or_else(|| if seq.is_none() { self.frames.back().map(|(_, m)| *m) } else { None });
        let (w, h) = mapping.map(|m| (Some(m.frame[0] as i64), Some(m.frame[1] as i64))).unwrap_or((None, None));
        let line = lines::parse_with_bounds(&c.line, w, h).map_err(|e| format!("bad_command: {e}"))?;
        if effective_mode == Mode::Guide && !line.is_guide_safe() {
            return Err(safety::GUIDE_REFUSAL.into());
        }
        if line.is_element() {
            return self.run_element(c, &line, effective_mode);
        }
        if let Some(pt) = line.point()
            && self.history.is_stale(seq, self.now(), Some(pt), 48)
        {
            return Err("stale_target".into());
        }
        if line.is_show() {
            return Ok(json!({ "via": "overlay" }));
        }
        if !line.posts_input() {
            return Ok(json!({ "via": "noop" }));
        }
        if let Line::Open { target: app } = &line {
            return if effective_mode == Mode::DryRun {
                Ok(json!({ "via": "dry-run", "open": "app" }))
            } else {
                let via = self.b.input.open(app, effective_mode, self.binding())?;
                Ok(json!({ "via": via, "open": app }))
            };
        }
        let target = self.binding();
        if line.point().is_some() && mapping.is_none() {
            return Err("no_frame_mapping".into());
        }
        let mut plan_held = self.held.clone();
        let events = plan::plan_with_held(&line, mapping.as_ref(), &mut plan_held)?;
        if effective_mode == Mode::DryRun {
            self.held = plan_held;
            let planned: Vec<String> = events.iter().take(12).map(ToString::to_string).collect();
            return Ok(json!({ "via": "dry-run", "planned": planned }));
        }
        let via = self.b.input.post(&events, effective_mode, target)?;
        self.held = plan_held;
        Ok(json!({ "via": via }))
    }

    fn run_element(&mut self, c: &WireCommand, line: &Line, effective_mode: Mode) -> Result<Value, String> {
        let target = self.binding().ok_or("no_target_app")?;
        let r = c.element.as_ref().ok_or("bad_command: element line without a table")?;
        let n = line.element().ok_or("bad_command: not an element command")?;
        if n != r.n {
            return Err("bad_command: element id differs from the table reference".into());
        }
        let (_, table) = self.tables.iter().find(|(t, _)| *t == r.table).ok_or("stale_target")?;
        let el = table.iter().find(|e| e.n == Some(n)).cloned().ok_or("stale_target")?;
        // Re-read: the element must still be there with the same role, name and frame.
        let m = self.frames.back().map(|(_, m)| *m).ok_or("no_frame_mapping")?;
        let tree = self.b.ax.tree(target, m.region, m.frame)?;
        let (now, _) = privacy::element_table(&tree, target, m.frame);
        let same = |e: &AxElement| {
            e.role == el.role
                && (e.title.as_ref(), e.label.as_ref(), e.placeholder.as_ref(), e.id.as_ref())
                    == (el.title.as_ref(), el.label.as_ref(), el.placeholder.as_ref(), el.id.as_ref())
                && (e.x - el.x).abs() <= 1
                && (e.y - el.y).abs() <= 1
                && (e.w - el.w).abs() <= 1
                && (e.h - el.h).abs() <= 1
        };
        let current = now.into_iter().find(same).ok_or("stale_target")?;
        let read_back = json!({ "role": current.role, "title": current.title, "label": current.label });
        if matches!(line, Line::PointElement { .. }) {
            return Ok(json!({ "via": "overlay", "element": read_back }));
        }
        let action = match line {
            Line::PressElement { .. } => AxAction::Press,
            Line::FocusElement { .. } => AxAction::Focus,
            Line::TypeElement { text, .. } => AxAction::Insert(text.clone()),
            _ => unreachable!(),
        };
        if current.enabled == Some(false) && action != AxAction::Focus {
            return Err("element_disabled".into());
        }
        if effective_mode == Mode::DryRun {
            let verb = match action {
                AxAction::Press => "press",
                AxAction::Focus => "focus",
                AxAction::Insert(_) => "insert",
            };
            return Ok(json!({ "via": "dry-run", "planned": [format!("ax {verb} #{n}")], "element": read_back }));
        }
        let via = self.b.ax.act(target, &current, &action)?;
        Ok(json!({ "via": via, "element": read_back }))
    }

    fn release_all(&mut self) -> Vec<String> {
        let (names, evs) = self.held.release_all();
        if !evs.is_empty() && !matches!(self.cfg.mode, Mode::DryRun | Mode::Guide) {
            let _ = self.b.input.post(&evs, self.cfg.mode, self.binding());
        }
        names
    }

    /// Feed one user input event from the OS monitor. Esc twice stops the
    /// session; other user input NACKs what is in flight.
    pub fn on_user_event(&mut self, e: UserEvent) -> Result<Decision, String> {
        let interrupts = safety::interrupts_on_input(self.cfg.mode, self.cfg.interrupt_on_user_input);
        let busy = interrupts && (!self.in_flight.is_empty() || !self.held.is_empty());
        let d = self.arbiter.observe(e, busy);
        let scope = match d {
            Decision::Ignore => return Ok(d),
            Decision::Interrupt => NackScope::UserInput,
            Decision::KillAll => {
                self.stopped = true;
                NackScope::Escape
            }
        };
        let released = self.release_all();
        let nack = InputNack { scope, cmd_ids: self.in_flight.clone(), released };
        self.send(ev::INPUT_NACK, &nack)?;
        Ok(d)
    }

    /// `client.state` with the pointer and held keys. `frontmost` is the
    /// frontmost app instance; only the target's name is ever sent in Private mode.
    pub fn send_state(&mut self, held: Vec<String>, pointer: Point, frontmost: Option<TargetBinding>) -> Result<(), String> {
        let state = ClientState {
            held,
            frontmost_app: privacy::frontmost_for_wire(frontmost, &self.cfg.scope),
            pointer,
            drive_consent: Some(self.cfg.drive_consent),
        };
        self.send(ev::CLIENT_STATE, &state)
    }
}
