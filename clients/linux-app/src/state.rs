//! `AppState`: runtime state, settings persistence, history, brain launch,
//! disclosure gate, demo runs, push-to-talk, Live mode and `--shot` sample data
//! (port of `A/AppState.swift` and `A/Shots.swift`).

use crate::audio::{MicStreamer, VoicePlayer};
use crate::brain::{BrainProcess, EnsureOutcome};
use crate::keys;
use crate::model::buddy::BuddyState;
use crate::model::buddy_model::{BuddyAction, BuddyModel, InkItem, InkKind};
use crate::model::disclosure;
use crate::model::format::now_unix_secs;
use crate::model::history::{Step, StepStatus, TaskRecord, load_history, save_history};
use crate::model::providers::{
    effective_mode, effective_stt_spec, is_cleartext_remote_base_url, is_custom_provider,
    is_valid_brain_url, is_valid_custom_base_url, key_accounts_for_brain, live_provider_for_app,
    local_endpoint, provider_named, spec, stt_key_account,
};
use crate::model::settings::{
    AppSettings, CaptureMode, InputMode, PointerTolerance, history_path, settings_path,
};
use crate::model::words::step_words;
use crate::permissions::{PermissionsState, poll_permissions};
use crate::speech::{Speaker, SpeechConfig, list_system_voices};
use crate::tray::TrayViewModel;
use eframe::egui::{Pos2, Rect, pos2, vec2};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};

pub const DEMO_PROMPT: &str =
    "Find the most obvious button on screen and say what it does. Dry run: do not change anything.";
pub const INSTANT_DEMO_TEXT: &str = "scroll down";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ConnectionStatus {
    #[default]
    Off,
    Connecting,
    Connected,
    Unreachable(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DemoState {
    #[default]
    Idle,
    Running,
    Done {
        planned: usize,
        said: String,
    },
    Failed(String),
}

/// Session configuration passed to the session driver factory.
#[derive(Clone, Debug)]
pub struct SessionLaunchConfig {
    pub url: String,
    pub mode: InputMode,
    pub drive_consent: bool,
    pub capture_mode: CaptureMode,
    pub target_app: Option<String>,
    pub confirmations: bool,
    pub capture_enabled: bool,
    pub pointer_tolerance: PointerTolerance,
    pub include_own_windows: bool,
    pub speak_live: bool,
}

/// Normalized events delivered from the active session driver to `AppState`.
#[derive(Clone, Debug)]
pub enum AppSessionEvent {
    Connected,
    Disconnected(String),
    Label {
        label: String,
        detail: Option<String>,
    },
    TaskUpdated {
        id: String,
        title: String,
        state: String,
        notes: Vec<String>,
    },
    CommandDone {
        cmd_id: String,
        line: String,
        ok: bool,
        via: String,
        target: Option<Pos2>,
        error: Option<String>,
        local_note: Option<String>,
    },
    Clock {
        cmd_id: String,
        see: u64,
        send: u64,
        think: u64,
        act: u64,
        app: u64,
        check: u64,
    },
    Say(String),
    Ink {
        kind: InkKind,
        rect: Rect,
        from: Pos2,
        to: Pos2,
        text: String,
        ttl_ms: u64,
    },
    GuidePoint {
        point: Pos2,
        label: Option<String>,
    },
    GuideClear,
    ConfirmRequest {
        confirm_id: String,
        summary: String,
        countdown_s: f64,
    },
    LiveState {
        on: bool,
        provider: Option<String>,
        fps: Option<f64>,
        error: Option<String>,
    },
    LiveTranscript {
        role: String,
        text: String,
    },
    LiveInterrupted,
    LiveUserActive,
    VoiceOut(Vec<u8>),
    SafetyBlocked(String),
    Escape,
    Error(String),
}

/// Thin trait abstracting the active session handle so `AppState` stays decoupled
/// and unit-testable (implemented by the real `freefall-client-core::driver` bridge).
pub trait SessionClient: Send {
    fn send_text(&self, text: String);
    fn stop(&self);
    fn resume_input(&self);
    fn audio_chunk(&self, pcm16_le: Vec<u8>, seq: u32);
    fn audio_end(&self, pointer: Option<(f64, f64)>);
    fn live_start(&self, provider: Option<String>);
    fn live_stop(&self);
    fn confirm(&self, confirm_id: String, approved: bool);
    fn set_speak_live(&self, speak_live: bool);
    fn user_input(&self, event: freefall_client_core::safety::UserEvent);
    fn set_frontmost(
        &self,
        binding: Option<freefall_client_core::privacy::TargetBinding>,
        name: Option<String>,
    );
    fn set_pointer(&self, x: f64, y: f64);
    fn close(&self);
    fn poll_events(&self) -> Vec<AppSessionEvent>;
}

pub type SessionFactory =
    Box<dyn Fn(&SessionLaunchConfig) -> Result<Box<dyn SessionClient>, String> + Send + Sync>;

pub struct AppState {
    pub settings: AppSettings,
    pub tasks: Vec<TaskRecord>,
    pub buddy: BuddyModel,

    pub status: ConnectionStatus,
    pub label: BuddyState,
    pub draft: String,
    pub listening: bool,
    pub live: bool,
    pub live_detail: Option<String>,
    pub brain_note: Option<String>,
    pub demo: DemoState,
    pub needs_disclosure: bool,

    pub permissions: PermissionsState,
    pub shareable_apps: Vec<String>,
    pub system_voices: Vec<String>,

    /// Set to true when `connect()` needs the Disclosure window opened.
    pub request_show_disclosure: bool,
    /// Set to true when user clicks Quit.
    pub request_quit: bool,
    /// False in `--shot` mode so sample state never overwrites user files.
    pub persist: bool,

    pending_text: Vec<String>,
    forced_mode: Option<InputMode>,
    demo_said: String,
    demo_task_id: Option<String>,
    pub demo_instant: bool,
    connection_attempt: u64,

    brain: Arc<Mutex<BrainProcess>>,
    brain_rx: Option<mpsc::Receiver<(u64, String, EnsureOutcome)>>,
    session: Option<Box<dyn SessionClient>>,
    session_factory: Option<SessionFactory>,

    mic: MicStreamer,
    audio_seq: u32,
    voice_player: VoicePlayer,
    speaker: Speaker,
    pub pointer: Pos2,
    pub now_mono: f64,
    pub now_unix: f64,
}

impl AppState {
    pub fn load(session_factory: Option<SessionFactory>) -> Self {
        let settings = AppSettings::load_from(&settings_path());
        let tasks = load_history(&history_path());
        let mut buddy = BuddyModel::default();
        buddy.visible = settings.show_buddy;
        buddy.follow_pointer = settings.follow_cursor;

        Self {
            settings,
            tasks,
            buddy,
            status: ConnectionStatus::Off,
            label: BuddyState::Idle,
            draft: String::new(),
            listening: false,
            live: false,
            live_detail: None,
            brain_note: None,
            demo: DemoState::Idle,
            needs_disclosure: false,
            permissions: poll_permissions(),
            shareable_apps: Vec::new(),
            system_voices: list_system_voices(),
            request_show_disclosure: false,
            request_quit: false,
            persist: true,
            pending_text: Vec::new(),
            forced_mode: None,
            demo_said: String::new(),
            demo_task_id: None,
            demo_instant: false,
            connection_attempt: 0,
            brain: Arc::new(Mutex::new(BrainProcess::new())),
            brain_rx: None,
            session: None,
            session_factory,
            mic: MicStreamer::new(),
            audio_seq: 0,
            voice_player: VoicePlayer::new(),
            speaker: Speaker::new(),
            pointer: pos2(400.0, 300.0),
            now_mono: 0.0,
            now_unix: now_unix_secs(),
        }
    }

    /// Build deterministic sample state matching `A/Shots.swift:84-117` for `--shot`.
    pub fn sample_for_shot(shot: &str) -> Self {
        let now = 1_760_000_000.0; // fixed timestamp for deterministic shots
        let mut s = Self {
            settings: AppSettings::default(),
            tasks: Vec::new(),
            buddy: BuddyModel::default(),
            status: ConnectionStatus::Connected,
            label: BuddyState::Waiting,
            draft: String::new(),
            listening: false,
            live: false,
            live_detail: None,
            brain_note: None,
            demo: DemoState::Idle,
            needs_disclosure: false,
            permissions: PermissionsState {
                microphone: true,
                screen: false,
                accessibility: false,
            },
            shareable_apps: vec![
                "Files".into(),
                "Firefox".into(),
                "Terminal".into(),
                "Text Editor".into(),
            ],
            system_voices: vec!["English (en)".into(), "English US (en-us)".into()],
            request_show_disclosure: false,
            request_quit: false,
            persist: false,
            pending_text: Vec::new(),
            forced_mode: None,
            demo_said: String::new(),
            demo_task_id: None,
            demo_instant: false,
            connection_attempt: 0,
            brain: Arc::new(Mutex::new(BrainProcess::new())),
            brain_rx: None,
            session: None,
            session_factory: None,
            mic: MicStreamer::new(),
            audio_seq: 0,
            voice_player: VoicePlayer::new(),
            speaker: Speaker::new(),
            pointer: pos2(400.0, 300.0),
            now_mono: 0.8,
            now_unix: now,
        };
        s.settings.mode = InputMode::Background;
        s.settings.disclosure_accepted = true;
        s.settings.onboarded = true;

        s.tasks = vec![
            TaskRecord {
                id: "9".into(),
                title: "Search for Jev".into(),
                state: "active".into(),
                started: now - 6.0,
                ended: None,
                mode: "background".into(),
                notes: vec![],
                steps: vec![
                    Step {
                        id: "c1".into(),
                        line: r#"say "search for Jev""#.into(),
                        text: r#"Heard "search for Jev""#.into(),
                        status: StepStatus::Done,
                        ok: true,
                        ..Default::default()
                    }
                    .with_clocks([120, 60, 520, 40, 80, 80]),
                    Step {
                        id: "c2".into(),
                        line: "click 712 116".into(),
                        text: "Clicked the search field".into(),
                        status: StepStatus::Done,
                        ok: true,
                        ..Default::default()
                    }
                    .with_clocks([90, 40, 610, 60, 210, 130]),
                    Step {
                        id: "c3".into(),
                        line: r#"type "Jev""#.into(),
                        text: r#"Typed "Jev""#.into(),
                        status: StepStatus::Done,
                        ok: true,
                        ..Default::default()
                    }
                    .with_clocks([80, 40, 430, 90, 120, 80]),
                    Step {
                        id: "c4".into(),
                        line: "click 852 116".into(),
                        text: "Press Search".into(),
                        status: StepStatus::Waiting,
                        ok: true,
                        ..Default::default()
                    },
                    Step {
                        id: "c5".into(),
                        line: r#"done "Check the results""#.into(),
                        text: "Check the results".into(),
                        status: StepStatus::Todo,
                        ok: true,
                        ..Default::default()
                    },
                ],
            },
            TaskRecord {
                id: "8".into(),
                title: "Search for Jev".into(),
                state: "done".into(),
                started: now - 600.0,
                ended: Some(now - 591.6),
                mode: "background".into(),
                notes: vec![
                    "Typed Jev in Directory and pressed Search after the 3 s confirm. One result, Jev Lindqvist.".into(),
                ],
                steps: vec![
                    Step {
                        id: "a1".into(),
                        line: "click 712 116".into(),
                        text: "Clicked the search field".into(),
                        status: StepStatus::Done,
                        ok: true,
                        ..Default::default()
                    }
                    .with_clocks([90, 40, 610, 120, 180, 100]),
                    Step {
                        id: "a2".into(),
                        line: r#"type "Jev""#.into(),
                        text: "Typed into the field".into(),
                        status: StepStatus::Done,
                        ok: true,
                        ..Default::default()
                    }
                    .with_clocks([80, 40, 430, 90, 120, 80]),
                    Step {
                        id: "a3".into(),
                        line: "click 852 116".into(),
                        text: "Pressed Search".into(),
                        status: StepStatus::Done,
                        ok: true,
                        waited_ms: Some(3000),
                        ..Default::default()
                    }
                    .with_clocks([90, 40, 410, 3260, 120, 100]),
                    Step {
                        id: "a4".into(),
                        line: r#"check "Results for Jev""#.into(),
                        text: "Confirmed one result".into(),
                        status: StepStatus::Done,
                        ok: true,
                        ..Default::default()
                    }
                    .with_clocks([60, 30, 300, 0, 0, 70]),
                ],
            },
            TaskRecord {
                id: "7".into(),
                title: "Rename the Q4 deck in Files".into(),
                state: "done".into(),
                started: now - 7200.0,
                ended: Some(now - 7200.0 + 14.0),
                mode: "background".into(),
                notes: vec![],
                steps: vec![],
            },
            TaskRecord {
                id: "6".into(),
                title: "Find the Kitehouse invoice in Mail".into(),
                state: "done".into(),
                started: now - 14400.0,
                ended: Some(now - 14400.0 + 22.0),
                mode: "dry-run".into(),
                notes: vec![],
                steps: vec![],
            },
            TaskRecord {
                id: "5".into(),
                title: "Book Thursday 3 pm with Sam".into(),
                state: "stopped".into(),
                started: now - 90000.0,
                ended: Some(now - 90000.0 + 9.0),
                mode: "background".into(),
                notes: vec![],
                steps: vec![],
            },
        ];

        match shot {
            "onboarding-try" => {
                s.settings.provider = "Demo".into();
                s.settings.model = "demo".into();
                s.demo = DemoState::Done {
                    planned: 4,
                    said: "This is a dry run. I plan every click and key, and post nothing.".into(),
                };
            }
            "onboarding-instant" => {
                s.settings.provider = "Demo".into();
                s.settings.model = "demo".into();
                s.demo_instant = true;
                s.demo = DemoState::Done {
                    planned: 1,
                    said: String::new(),
                };
            }
            "onboarding-model" => {
                s.settings.provider = "Demo".into();
                s.settings.model = "demo".into();
            }
            _ => {}
        }

        s
    }

    // ---------------------------------------------------------------- derived

    pub fn current_task(&self) -> Option<&TaskRecord> {
        self.tasks.iter().find(|t| t.is_active())
    }

    pub fn recent_tasks(&self) -> Vec<&TaskRecord> {
        self.tasks
            .iter()
            .filter(|t| !t.is_active())
            .take(3)
            .collect()
    }

    pub fn provider_spec(&self) -> String {
        spec(&self.settings.provider, &self.settings.model)
    }

    pub fn shared_app(&self) -> Option<&str> {
        let s = self.settings.private_app.trim();
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn is_sharing_now(&self) -> bool {
        self.live || self.listening || self.label != BuddyState::Idle
    }

    pub fn effective_mode(&self) -> InputMode {
        let req = self.forced_mode.unwrap_or(self.settings.mode);
        effective_mode(req, &self.settings.provider, self.settings.drive_consent)
    }

    pub fn has_openai_key(&self) -> bool {
        if !self.persist {
            return false;
        }
        keys::has_key("OPENAI_API_KEY")
    }

    pub fn has_provider_key(&self) -> bool {
        if is_custom_provider(&self.settings.provider) {
            return is_valid_custom_base_url(&self.settings.custom_base_url);
        }
        match provider_named(&self.settings.provider).key_account {
            None => true,
            Some(acc) => self.persist && keys::has_key(acc),
        }
    }

    pub fn missing_key(&self) -> Option<String> {
        let p = provider_named(&self.settings.provider);
        if p.vendor == "openai-compatible" {
            let url = self.settings.custom_base_url.trim();
            if url.is_empty() || !is_valid_custom_base_url(url) {
                return Some(
                    "Custom needs a Base URL (for example https://api.example.com/v1). Set it in Settings > Models."
                        .to_string(),
                );
            }
            if is_cleartext_remote_base_url(url) {
                return Some(
                    "Custom Base URL uses plain http:// to a remote host; use https:// (or localhost)."
                        .to_string(),
                );
            }
            return None;
        }
        let acc = p.key_account?;
        if self.persist && keys::has_key(acc) {
            None
        } else {
            Some(format!("{} needs a key. Paste it in Settings > Models.", p.name))
        }
    }

    pub fn recipients(&self, include_live: bool) -> Vec<String> {
        let lp = if include_live {
            Some(live_provider_for_app(&self.settings.live_provider))
        } else {
            None
        };
        disclosure::recipients(
            &self.settings.provider,
            &self.settings.model,
            Some(self.settings.custom_base_url.as_str()),
            lp.as_deref(),
            self.has_openai_key(),
        )
    }

    pub fn disclosure_text(&self) -> String {
        disclosure::first_run(&self.recipients(true))
    }

    pub fn sending_text(&self) -> String {
        disclosure::indicator(
            self.settings.capture_mode,
            self.shared_app(),
            &self.recipients(self.live),
            self.is_sharing_now(),
        )
    }

    pub fn menu_bar_title(&self) -> String {
        disclosure::menu_bar_title(
            self.settings.capture_mode,
            self.shared_app(),
            &self.recipients(self.live),
            self.is_sharing_now(),
        )
    }

    pub fn tray_view_model(&self, dark_panel: bool) -> TrayViewModel {
        let running = self.label != BuddyState::Idle;
        if self.status == ConnectionStatus::Connected {
            TrayViewModel {
                running,
                title: self.menu_bar_title(),
                tooltip: format!("{}. Hold ⌃Space to talk.", self.sending_text()),
                dark_outline: !dark_panel,
            }
        } else {
            TrayViewModel {
                running,
                title: String::new(),
                tooltip: "Freefall: hold ⌃Space to talk. Not sending anything.".to_string(),
                dark_outline: !dark_panel,
            }
        }
    }

    pub fn external_brain_note(&self) -> String {
        let mut note = format!("Using the brain already running at {}.", self.settings.brain_url);
        let p = provider_named(&self.settings.provider);
        if let Some(acc) = p.key_account
            && self.persist
            && keys::has_key(acc)
        {
            note.push_str(&format!(
                " Your {} key is saved in Freefall, but this brain was started outside the app and uses its own environment ({acc}).",
                p.name
            ));
        }
        note
    }

    pub fn app_choices(&self) -> Vec<String> {
        let mut out = self.shareable_apps.clone();
        out.sort_by_key(|s| s.to_ascii_lowercase());
        out.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        let saved = self.settings.private_app.trim();
        if !saved.is_empty() && !out.iter().any(|a| a.eq_ignore_ascii_case(saved)) {
            out.insert(0, saved.to_string());
        }
        out
    }

    pub fn speech_config(&self) -> SpeechConfig {
        SpeechConfig {
            enabled: self.settings.voice_on,
            engine: self.settings.voice_engine,
            voice_name: self.settings.voice_name.clone(),
            rate: self.settings.voice_rate,
        }
    }

    // ---------------------------------------------------------------- persistence

    pub fn save_settings(&self) {
        if self.persist {
            let _ = self.settings.save_to(&settings_path());
        }
    }

    pub fn save_history(&self) {
        if self.persist {
            let _ = save_history(&history_path(), &self.tasks);
        }
    }

    // ---------------------------------------------------------------- settings side effects

    pub fn set_mode(&mut self, mode: InputMode) {
        if self.settings.mode == mode {
            return;
        }
        self.settings.mode = mode;
        self.save_settings();
        if let Some(sess) = self.session.take() {
            sess.close();
            self.status = ConnectionStatus::Off;
        }
    }

    pub fn set_drive_consent(&mut self, on: bool) {
        self.settings.drive_consent = on;
        if !on && self.settings.mode == InputMode::Drive {
            self.set_mode(InputMode::Background);
        } else {
            self.save_settings();
        }
    }

    pub fn set_show_buddy(&mut self, on: bool) {
        self.settings.show_buddy = on;
        self.buddy.visible = on;
        self.save_settings();
    }

    pub fn set_follow_cursor(&mut self, on: bool) {
        self.settings.follow_cursor = on;
        self.buddy.follow_pointer = on;
        self.save_settings();
    }

    pub fn capture_changed(&mut self) {
        self.save_settings();
        if self.session.is_some() {
            self.connect();
        }
    }

    pub fn set_pointer_tolerance(&mut self, tol: PointerTolerance) {
        self.settings.pointer_tolerance = tol;
        self.save_settings();
        if self.session.is_some() {
            self.connect();
        }
    }

    pub fn speech_changed(&mut self) {
        self.save_settings();
        if let Some(sess) = &self.session {
            sess.set_speak_live(self.settings.voice_on);
        }
    }

    pub fn brain_settings_changed(&mut self) {
        self.save_settings();
        let our_running = self
            .brain
            .lock()
            .map(|mut b| b.is_running())
            .unwrap_or(false);
        if !our_running {
            if self.session.is_some() {
                self.connect();
            }
            return;
        }
        if let Ok(mut b) = self.brain.lock() {
            b.stop();
        }
        self.connect();
    }

    // ---------------------------------------------------------------- connection & session

    pub fn connect(&mut self) {
        self.connection_attempt += 1;
        let attempt = self.connection_attempt;

        if let Some(sess) = self.session.take() {
            sess.close();
        }
        if !self.settings.disclosure_accepted {
            self.status = ConnectionStatus::Off;
            self.needs_disclosure = true;
            self.request_show_disclosure = true;
            return;
        }
        let url = self.settings.brain_url.trim().to_string();
        if !is_valid_brain_url(&url) {
            let why = "Enter a valid ws:// or wss:// address in Settings > Brain.".to_string();
            self.status = ConnectionStatus::Unreachable(why.clone());
            self.brain_note = Some(why.clone());
            self.fail_pending(&why);
            return;
        }

        self.status = ConnectionStatus::Connecting;
        let is_local = local_endpoint(&url).is_some();
        let our_running = self
            .brain
            .lock()
            .map(|mut b| b.is_running())
            .unwrap_or(false);

        if !self.settings.auto_start_brain || !is_local {
            self.brain_note = if our_running {
                None
            } else {
                Some(self.external_brain_note())
            };
            self.open_session(&url);
            return;
        }

        self.brain_note = if our_running {
            None
        } else {
            Some("Starting the brain".to_string())
        };

        let mut accounts = key_accounts_for_brain(
            &self.settings.provider,
            &live_provider_for_app(&self.settings.live_provider),
        );
        let has_openai = self.persist && keys::has_key("OPENAI_API_KEY");
        let has_gemini = self.persist && keys::has_key("GEMINI_API_KEY");
        let has_deepseek = self.persist && keys::has_key("DEEPSEEK_API_KEY");
        let stt_spec = effective_stt_spec(
            &self.settings.stt_provider,
            &self.settings.provider,
            &self.settings.custom_base_url,
            has_openai,
            has_gemini,
            has_deepseek,
        );
        if let Some(stt_acc) = stt_key_account(&stt_spec)
            && !accounts.contains(&stt_acc)
        {
            accounts.push(stt_acc);
        }
        if !accounts.contains(&"STT_API_KEY") {
            accounts.push("STT_API_KEY");
        }
        let key_map: BTreeMap<String, String> = keys::keys_for(&accounts);
        let mut extra_env: BTreeMap<String, String> = BTreeMap::new();
        extra_env.insert("FREEFALL_STT".into(), stt_spec);
        let stt_url = self.settings.stt_base_url.trim();
        if !stt_url.is_empty() && is_valid_custom_base_url(stt_url) {
            extra_env.insert("FREEFALL_STT_BASE_URL".into(), stt_url.to_string());
        }
        let custom_url = self.settings.custom_base_url.trim();
        if is_custom_provider(&self.settings.provider) {
            if custom_url.is_empty() || !is_valid_custom_base_url(custom_url) {
                let why = "Enter a valid http:// or https:// Base URL for Custom in Settings > Models."
                    .to_string();
                self.status = ConnectionStatus::Unreachable(why.clone());
                self.brain_note = Some(why.clone());
                self.fail_pending(&why);
                return;
            }
            extra_env.insert(
                "FREEFALL_OPENAI_COMPATIBLE_BASE_URL".into(),
                custom_url.to_string(),
            );
        } else if !custom_url.is_empty() && is_valid_custom_base_url(custom_url) {
            // Also pass Custom Base URL if STT is pointed at `openai-compatible:*`.
            extra_env.insert(
                "FREEFALL_OPENAI_COMPATIBLE_BASE_URL".into(),
                custom_url.to_string(),
            );
        }
        let provider_spec = self.provider_spec();
        let brain = self.brain.clone();
        let (tx, rx) = mpsc::channel();
        self.brain_rx = Some(rx);

        std::thread::spawn(move || {
            let outcome = if let Ok(mut b) = brain.lock() {
                b.ensure(&url, &provider_spec, &key_map, &extra_env)
            } else {
                EnsureOutcome::Failed("Brain lock poisoned".into())
            };
            let _ = tx.send((attempt, url, outcome));
        });
    }

    fn open_session(&mut self, url: &str) {
        let cfg = SessionLaunchConfig {
            url: url.to_string(),
            mode: self.effective_mode(),
            drive_consent: self.settings.drive_consent,
            capture_mode: self.settings.capture_mode,
            target_app: if self.settings.capture_mode == CaptureMode::App {
                self.shared_app().map(str::to_string)
            } else {
                None
            },
            confirmations: self.settings.confirm_risky,
            capture_enabled: self.settings.disclosure_accepted,
            pointer_tolerance: self.settings.pointer_tolerance,
            include_own_windows: self.settings.let_model_see_freefall,
            speak_live: true,
        };
        let Some(factory) = &self.session_factory else {
            let why = "Session backend unavailable".to_string();
            self.status = ConnectionStatus::Unreachable(why.clone());
            self.fail_pending(&why);
            return;
        };
        match factory(&cfg) {
            Ok(client) => {
                self.status = ConnectionStatus::Connecting;
                self.session = Some(client);
            }
            Err(why) => {
                self.status = ConnectionStatus::Unreachable(why.clone());
                self.brain_note = Some(why.clone());
                self.fail_pending(&why);
            }
        }
    }

    fn fail_pending(&mut self, why: &str) {
        self.pending_text.clear();
        if matches!(self.demo, DemoState::Running) {
            self.demo = DemoState::Failed(why.to_string());
            self.forced_mode = None;
        }
    }

    // ---------------------------------------------------------------- user actions

    pub fn ask(&mut self, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.status == ConnectionStatus::Connected
            && let Some(sess) = &self.session
        {
            sess.send_text(trimmed.to_string());
        } else {
            self.pending_text.push(trimmed.to_string());
            if self.status != ConnectionStatus::Connecting {
                self.connect();
            }
        }
        self.draft.clear();
    }

    pub fn run_demo(&mut self) {
        if let Some(missing) = self.missing_key() {
            self.demo = DemoState::Failed(format!("{missing} Or go back and pick the Demo model."));
            return;
        }
        self.demo = DemoState::Running;
        self.demo_instant = false;
        self.demo_said.clear();
        self.demo_task_id = None;
        self.forced_mode = Some(InputMode::DryRun);
        self.pending_text = vec![DEMO_PROMPT.to_string()];
        self.connect();
    }

    pub fn run_instant_demo(&mut self) {
        self.demo = DemoState::Running;
        self.demo_instant = true;
        self.demo_said.clear();
        self.demo_task_id = None;
        self.forced_mode = Some(InputMode::DryRun);
        self.pending_text = vec![INSTANT_DEMO_TEXT.to_string()];
        self.connect();
    }

    pub fn stop(&mut self) {
        self.pending_text.clear();
        self.speaker.stop();
        self.voice_player.flush();
        if let Some(sess) = &self.session {
            sess.stop();
        }
        self.buddy.set_state(BuddyState::Paused, Some("Stopped".into()), self.now_mono);
    }

    pub fn accept_disclosure(&mut self) {
        let wanted = self.needs_disclosure;
        self.settings.disclosure_accepted = true;
        self.needs_disclosure = false;
        self.save_settings();
        if wanted || !self.pending_text.is_empty() || matches!(self.demo, DemoState::Running) {
            self.connect();
        }
    }

    pub fn set_live(&mut self, on: bool) {
        if on == self.live {
            return;
        }
        if !on {
            self.end_live(true);
            return;
        }
        if !self.settings.disclosure_accepted {
            self.needs_disclosure = true;
            self.request_show_disclosure = true;
            return;
        }
        if self.listening {
            self.stop_listening();
        }
        if let Err(err) = self.mic.start() {
            self.buddy.show_error(&err, self.now_mono);
            return;
        }
        self.live = true;
        self.live_detail = Some("Starting".to_string());
        if self.status == ConnectionStatus::Connected {
            if let Some(sess) = &self.session {
                sess.live_start(Some(live_provider_for_app(&self.settings.live_provider)));
            }
        } else if self.status != ConnectionStatus::Connecting {
            self.connect();
        }
        self.buddy.set_state(BuddyState::Listening, None, self.now_mono);
    }

    pub fn end_live(&mut self, notify: bool) {
        self.live = false;
        self.live_detail = None;
        let _ = self.mic.stop();
        if notify && let Some(sess) = &self.session {
            sess.live_stop();
        }
        self.voice_player.flush();
        self.buddy.set_mic_level(0.0);
        self.buddy.set_state(BuddyState::Idle, Some(String::new()), self.now_mono);
    }

    pub fn start_listening(&mut self) {
        self.speaker.stop();
        self.voice_player.flush();
        if self.listening || self.live {
            return;
        }
        if !self.settings.disclosure_accepted {
            self.needs_disclosure = true;
            self.request_show_disclosure = true;
            return;
        }
        if self.session.is_none() || self.status != ConnectionStatus::Connected {
            self.connect();
        }
        if let Some(sess) = &self.session {
            sess.resume_input();
        }
        if let Err(err) = self.mic.start() {
            self.buddy.show_error(&err, self.now_mono);
            return;
        }
        self.listening = true;
        self.buddy.set_state(BuddyState::Listening, None, self.now_mono);
    }

    pub fn stop_listening(&mut self) {
        if !self.listening || self.live {
            return;
        }
        let tail = self.mic.stop();
        for chunk in tail {
            self.audio_seq = self.audio_seq.wrapping_add(1);
            if let Some(sess) = &self.session {
                sess.audio_chunk(chunk.pcm16_le, self.audio_seq);
            }
        }
        self.listening = false;
        self.buddy.set_mic_level(0.0);
        if let Some(sess) = &self.session {
            let ptr = (self.pointer.x.round() as f64, self.pointer.y.round() as f64);
            sess.audio_end(Some(ptr));
        }
        self.buddy.set_state(BuddyState::Thinking, None, self.now_mono);
    }

    // ---------------------------------------------------------------- tick / event pump

    pub fn tick(&mut self, now_mono: f64, pointer: Pos2) {
        self.now_mono = now_mono;
        self.pointer = pointer;
        if self.persist {
            self.now_unix = now_unix_secs();
        }

        // 1. Poll async brain-ensure completion.
        let mut brain_done = None;
        if let Some(rx) = &self.brain_rx
            && let Ok(msg) = rx.try_recv()
        {
            brain_done = Some(msg);
        }
        if let Some((attempt, url, outcome)) = brain_done {
            self.brain_rx = None;
            if attempt == self.connection_attempt {
                match outcome {
                    EnsureOutcome::Started => {
                        self.brain_note = None;
                        self.open_session(&url);
                    }
                    EnsureOutcome::AlreadyRunning => {
                        let ours = self
                            .brain
                            .lock()
                            .map(|mut b| b.is_running())
                            .unwrap_or(false);
                        self.brain_note = if ours {
                            None
                        } else {
                            Some(self.external_brain_note())
                        };
                        self.open_session(&url);
                    }
                    EnsureOutcome::Failed(why) => {
                        self.brain_note = Some(why.clone());
                        self.status = ConnectionStatus::Unreachable(why.clone());
                        self.fail_pending(&why);
                    }
                }
            }
        }

        // 2. Poll mic chunks and forward to session.
        if self.listening || self.live {
            for chunk in self.mic.poll_chunks() {
                self.buddy.set_mic_level(chunk.level);
                self.audio_seq = self.audio_seq.wrapping_add(1);
                if let Some(sess) = &self.session {
                    sess.audio_chunk(chunk.pcm16_le, self.audio_seq);
                }
            }
        }

        // 3. Poll session events.
        let events = self
            .session
            .as_ref()
            .map(|s| s.poll_events())
            .unwrap_or_default();
        for ev in events {
            self.handle_session_event(ev);
        }

        // 4. Advance BuddyModel and forward its outbox actions.
        self.buddy.advance(pointer, now_mono);
        for action in self.buddy.drain_actions() {
            if let BuddyAction::ConfirmAnswer { id, approved } = action
                && let Some(sess) = &self.session
            {
                sess.confirm(id, approved);
            }
        }
    }

    fn handle_session_event(&mut self, ev: AppSessionEvent) {
        match ev {
            AppSessionEvent::Connected => {
                self.status = ConnectionStatus::Connected;
                let pending = std::mem::take(&mut self.pending_text);
                if let Some(sess) = &self.session {
                    for text in pending {
                        sess.send_text(text);
                    }
                    if self.live {
                        sess.live_start(Some(live_provider_for_app(&self.settings.live_provider)));
                    }
                }
            }
            AppSessionEvent::Disconnected(why) => {
                self.status = ConnectionStatus::Unreachable(why.clone());
                self.fail_pending(&why);
                if self.live {
                    self.end_live(false);
                }
            }
            AppSessionEvent::Label { label, detail } => {
                self.label = BuddyState::from_label(&label);
                self.buddy.set_label(&label, detail.as_deref(), self.now_mono);
            }
            AppSessionEvent::TaskUpdated {
                id,
                title,
                state,
                notes,
            } => {
                self.on_task_updated(id, title, state, notes);
            }
            AppSessionEvent::CommandDone {
                cmd_id,
                line,
                ok,
                via,
                target,
                error,
                local_note,
            } => {
                self.on_command_done(cmd_id, line, ok, via, target, error, local_note);
            }
            AppSessionEvent::Clock {
                cmd_id,
                see,
                send,
                think,
                act,
                app,
                check,
            } => {
                self.on_clock(&cmd_id, [see, send, think, act, app, check]);
            }
            AppSessionEvent::Say(text) => {
                self.demo_said = text.clone();
                self.buddy.say(&text, self.now_mono);
                if !self.live {
                    let cfg = self.speech_config();
                    self.speaker.speak(&text, &cfg);
                }
            }
            AppSessionEvent::Ink {
                kind,
                rect,
                from,
                to,
                text,
                ttl_ms,
            } => {
                self.buddy.draw_ink(InkItem {
                    kind,
                    rect,
                    from,
                    to,
                    text,
                    until: self.now_mono + (ttl_ms as f64 / 1000.0),
                    clip: None,
                });
            }
            AppSessionEvent::GuidePoint { point, label } => {
                self.buddy.point(point, 6.0, self.now_mono);
                if let Some(lbl) = label
                    && !lbl.trim().is_empty()
                {
                    self.buddy.draw_ink(InkItem {
                        kind: InkKind::Label,
                        rect: Rect::from_center_size(point, vec2(2.0, 2.0)),
                        from: point,
                        to: point,
                        text: lbl,
                        until: self.now_mono + 6.0,
                        clip: None,
                    });
                }
            }
            AppSessionEvent::GuideClear => {
                self.buddy.clear_ink();
            }
            AppSessionEvent::ConfirmRequest {
                confirm_id,
                summary,
                countdown_s,
            } => {
                self.buddy
                    .request_confirm(confirm_id, summary, countdown_s, self.now_mono);
            }
            AppSessionEvent::LiveState {
                on,
                provider,
                fps,
                error,
            } => {
                let detail = if let Some(err) = error.clone() {
                    self.buddy.show_error(&err, self.now_mono);
                    err
                } else {
                    let pname = provider
                        .as_deref()
                        .and_then(|p| p.rsplit(':').next())
                        .unwrap_or("Live");
                    let f = fps.unwrap_or(1.0).round() as i32;
                    format!("{pname} · {f} fps")
                };
                self.live_detail = Some(detail);
                if !on && self.live {
                    self.end_live(false);
                } else if on {
                    self.buddy.set_state(BuddyState::Listening, None, self.now_mono);
                }
            }
            AppSessionEvent::LiveTranscript { role, text } => {
                if role == "user" {
                    self.buddy.transcript(&text, self.now_mono);
                } else {
                    self.buddy.say(&text, self.now_mono);
                }
            }
            AppSessionEvent::LiveInterrupted => {
                self.voice_player.flush();
            }
            AppSessionEvent::LiveUserActive => {
                if self.buddy.state != BuddyState::Working {
                    self.buddy.set_state(BuddyState::Listening, None, self.now_mono);
                }
            }
            AppSessionEvent::VoiceOut(pcm) => {
                if self.settings.voice_on {
                    self.voice_player.play(&pcm);
                }
            }
            AppSessionEvent::SafetyBlocked(reason) => {
                let msg = if reason.trim().is_empty() {
                    "Blocked for safety"
                } else {
                    reason.trim()
                };
                self.buddy.show_error(msg, self.now_mono);
            }
            AppSessionEvent::Escape => {
                self.speaker.stop();
                self.voice_player.flush();
                self.buddy.clear_ink();
            }
            AppSessionEvent::Error(msg) => {
                self.buddy.show_error(&msg, self.now_mono);
            }
        }
    }

    fn on_task_updated(&mut self, id: String, title: String, state: String, notes: Vec<String>) {
        if state == "done" && self.buddy.state != BuddyState::Error {
            self.buddy.set_state(BuddyState::Done, None, self.now_mono);
        }
        if let Some(existing) = self.tasks.iter_mut().find(|t| t.id == id) {
            existing.state = state.clone();
            if !title.is_empty() {
                existing.title = title;
            }
            if !notes.is_empty() {
                existing.notes = notes.clone();
            }
            if (state == "done" || state == "stopped") && existing.ended.is_none() {
                existing.ended = Some(self.now_unix);
            }
        } else {
            self.tasks.insert(
                0,
                TaskRecord {
                    id: id.clone(),
                    title,
                    state: state.clone(),
                    started: self.now_unix,
                    ended: if state == "done" || state == "stopped" {
                        Some(self.now_unix)
                    } else {
                        None
                    },
                    mode: self.effective_mode().raw().to_string(),
                    notes: notes.clone(),
                    steps: Vec::new(),
                },
            );
        }
        self.save_history();
        self.demo_progress(&id, &state, &notes);
    }

    fn demo_progress(&mut self, id: &str, state: &str, notes: &[String]) {
        if !matches!(self.demo, DemoState::Running) {
            return;
        }
        if self.demo_task_id.is_none() {
            self.demo_task_id = Some(id.to_string());
        }
        if self.demo_task_id.as_deref() != Some(id) {
            return;
        }
        if state == "done" {
            let planned = self
                .tasks
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.steps.len())
                .unwrap_or(0);
            self.demo = DemoState::Done {
                planned,
                said: self.demo_said.clone(),
            };
            self.forced_mode = None;
            self.connect();
        } else if state == "stopped" {
            let msg = notes
                .last()
                .cloned()
                .unwrap_or_else(|| "The dry run stopped before it finished.".to_string());
            self.demo = DemoState::Failed(msg);
            self.forced_mode = None;
            self.connect();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_command_done(
        &mut self,
        cmd_id: String,
        line: String,
        ok: bool,
        via: String,
        target: Option<Pos2>,
        error: Option<String>,
        local_note: Option<String>,
    ) {
        let err_msg = local_note.or(error).filter(|s| !ok && !s.is_empty()).map(|note| {
            if self.settings.let_model_see_freefall && note.contains("Blocked") {
                "Blocked by another app".to_string()
            } else {
                note
            }
        });
        if let Some(msg) = &err_msg {
            self.buddy.show_error(msg, self.now_mono);
        } else if ok
            && let Some(pt) = target
            && via != "overlay"
        {
            // In dry-run the real cursor doesn't move, so hold the buddy at the
            // planned point for 1.5 s. In live Drive/Background modes, keep the
            // hold brief (0.35 s) so the orb doesn't linger over the clicked UI
            // in the next X11 screenshot.
            let hold_s = if via == "dry-run" { 1.5 } else { 0.35 };
            self.buddy.point(pt, hold_s, self.now_mono);
            if via == "dry-run" {
                self.buddy.draw_ink(InkItem {
                    kind: InkKind::Circle,
                    rect: Rect::from_center_size(pt, vec2(28.0, 28.0)),
                    from: pt,
                    to: pt,
                    text: String::new(),
                    until: self.now_mono + 2.0,
                    clip: None,
                });
            }
        }
        let step = Step {
            id: cmd_id.clone(),
            text: step_words(&line),
            line,
            status: if ok {
                StepStatus::Done
            } else {
                StepStatus::Failed
            },
            ok,
            via,
            error: err_msg,
            ..Default::default()
        };
        if let Some(active) = self.tasks.iter_mut().find(|t| t.is_active()) {
            if let Some(slot) = active.steps.iter_mut().find(|s| s.id == cmd_id) {
                *slot = step;
            } else {
                active.steps.push(step);
            }
            self.save_history();
        }
    }

    fn on_clock(&mut self, cmd_id: &str, c: [u64; 6]) {
        for task in &mut self.tasks {
            if let Some(step) = task.steps.iter_mut().find(|s| s.id == cmd_id) {
                step.see = Some(c[0]);
                step.send = Some(c[1]);
                step.think = Some(c[2]);
                step.act = Some(c[3]);
                step.app = Some(c[4]);
                step.check = Some(c[5]);
                self.save_history();
                return;
            }
        }
    }

    pub fn forward_user_input(&mut self, event: freefall_client_core::safety::UserEvent, is_escape: bool) {
        if is_escape {
            self.speaker.stop();
            self.voice_player.flush();
            self.buddy.clear_ink();
        }
        if let Some(sess) = &self.session {
            sess.user_input(event);
        }
    }

    pub fn update_desktop_state(
        &self,
        frontmost: Option<(freefall_client_core::privacy::TargetBinding, String)>,
        pointer: Pos2,
    ) {
        if let Some(sess) = &self.session {
            let (b, n) = match frontmost {
                Some((b, n)) => (Some(b), Some(n)),
                None => (None, None),
            };
            sess.set_frontmost(b, n);
            sess.set_pointer(pointer.x as f64, pointer.y as f64);
        }
    }

    pub fn shutdown(&mut self) {
        self.speaker.stop();
        self.voice_player.stop();
        let _ = self.mic.stop();
        if let Some(sess) = self.session.take() {
            sess.close();
        }
        if let Ok(mut b) = self.brain.lock() {
            b.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_done_dry_run_target_points_buddy_and_draws_circle() {
        let mut s = AppState::sample_for_shot("popover");
        s.now_mono = 10.0;
        let start_tip = s.buddy.pose.tip;
        let target = pos2(640.0, 360.0);
        s.handle_session_event(AppSessionEvent::CommandDone {
            cmd_id: "c99".into(),
            line: "click 640 360".into(),
            ok: true,
            via: "dry-run".into(),
            target: Some(target),
            error: None,
            local_note: None,
        });
        assert_eq!(s.buddy.ink.len(), 1);
        let mark = &s.buddy.ink[0];
        assert_eq!(mark.kind, InkKind::Circle);
        assert_eq!(mark.rect.center(), target);
        assert_eq!(mark.rect.size(), vec2(28.0, 28.0));
        assert!((mark.until - 12.0).abs() < 1e-6);

        // Advance well past flight duration; buddy should land at target.
        s.buddy.advance(start_tip, 12.0);
        assert!((s.buddy.pose.tip - target).length() < 1.0);
    }
}
