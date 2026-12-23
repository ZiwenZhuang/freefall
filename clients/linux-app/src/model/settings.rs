//! Persisted app settings (`$XDG_CONFIG_HOME/freefall/settings.json`),
//! mirroring `AppState.swift` UserDefaults keys and defaults.

use crate::model::providers::{DEFAULT_BRAIN_URL, DEFAULT_LIVE_PROVIDER, live_provider_for_app};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const LINUX_DRY_RUN_NOTE: &str =
    "Linux preview: actions are planned and shown, not performed yet.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputMode {
    #[serde(rename = "dry-run")]
    DryRun,
    #[default]
    #[serde(rename = "background")]
    Background,
    #[serde(rename = "drive")]
    Drive,
    #[serde(rename = "guide")]
    Guide,
}

impl InputMode {
    pub const ALL: [InputMode; 4] = [
        InputMode::DryRun,
        InputMode::Background,
        InputMode::Drive,
        InputMode::Guide,
    ];

    pub fn raw(self) -> &'static str {
        match self {
            Self::DryRun => "dry-run",
            Self::Background => "background",
            Self::Drive => "drive",
            Self::Guide => "guide",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::DryRun => "Dry-run",
            Self::Background => "Background",
            Self::Drive => "Drive",
            Self::Guide => "Guide",
        }
    }

    pub fn capitalized(self) -> &'static str {
        self.title()
    }

    pub fn from_raw(s: &str) -> Self {
        match s {
            "dry-run" => Self::DryRun,
            "background" => Self::Background,
            "drive" => Self::Drive,
            "guide" => Self::Guide,
            _ => Self::Background,
        }
    }

    pub fn note(self) -> String {
        match self {
            Self::DryRun => "Shows what it would do. Nothing is clicked.".to_string(),
            Self::Background => format!(
                "Acts in your apps while you keep working. Your pointer stays put. {LINUX_DRY_RUN_NOTE}"
            ),
            Self::Drive => format!(
                "Uses your real mouse and keyboard. Move to take over. {LINUX_DRY_RUN_NOTE}"
            ),
            Self::Guide => {
                "Explains, points and draws. You do the clicking; it never acts.".to_string()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaptureMode {
    #[default]
    #[serde(rename = "screen")]
    Screen,
    #[serde(rename = "app")]
    App,
}

impl CaptureMode {
    pub fn raw(self) -> &'static str {
        match self {
            Self::Screen => "screen",
            Self::App => "app",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PointerTolerance {
    #[serde(rename = "sensitive")]
    Sensitive,
    #[default]
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "assistive")]
    Assistive,
}

impl PointerTolerance {
    pub const ALL: [PointerTolerance; 3] = [
        PointerTolerance::Sensitive,
        PointerTolerance::Standard,
        PointerTolerance::Assistive,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Sensitive => "Sensitive",
            Self::Standard => "Standard",
            Self::Assistive => "Assistive",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::Sensitive => "The smallest pointer move stops a task.",
            Self::Standard => "A short pointer move stops a task.",
            Self::Assistive => {
                "For gamepad, head and other assistive pointers: drift is ignored, a deliberate move still stops a task."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoiceEngine {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "openai")]
    OpenAi,
}

impl VoiceEngine {
    pub fn title(self) -> &'static str {
        match self {
            Self::System => "On this computer",
            Self::OpenAi => "OpenAI (cloud)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub mode: InputMode,
    #[serde(rename = "brainURL")]
    pub brain_url: String,
    pub provider: String,
    pub model: String,
    #[serde(rename = "customBaseURL")]
    pub custom_base_url: String,
    #[serde(rename = "driveConsent")]
    pub drive_consent: bool,
    #[serde(rename = "confirmRisky")]
    pub confirm_risky: bool,
    pub countdown: i32,
    #[serde(rename = "showBuddy")]
    pub show_buddy: bool,
    #[serde(rename = "followCursor")]
    pub follow_cursor: bool,
    pub speed: f64,
    #[serde(rename = "seeFreefall")]
    pub let_model_see_freefall: bool,
    pub onboarded: bool,
    #[serde(rename = "captureMode")]
    pub capture_mode: CaptureMode,
    #[serde(rename = "privateApp")]
    pub private_app: String,
    #[serde(rename = "disclosureAccepted")]
    pub disclosure_accepted: bool,
    #[serde(rename = "liveProvider")]
    pub live_provider: String,
    #[serde(rename = "sttProvider")]
    pub stt_provider: String,
    #[serde(rename = "sttBaseURL")]
    pub stt_base_url: String,
    #[serde(rename = "autoStartBrain")]
    pub auto_start_brain: bool,
    #[serde(rename = "voiceOn")]
    pub voice_on: bool,
    #[serde(rename = "voiceEngine")]
    pub voice_engine: VoiceEngine,
    #[serde(rename = "voiceName")]
    pub voice_name: String,
    #[serde(rename = "voiceRate")]
    pub voice_rate: f64,
    #[serde(rename = "pointerTolerance")]
    pub pointer_tolerance: PointerTolerance,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mode: InputMode::Background,
            brain_url: DEFAULT_BRAIN_URL.to_string(),
            provider: "OpenAI".to_string(),
            model: "gpt-6-luna".to_string(),
            custom_base_url: String::new(),
            drive_consent: false,
            confirm_risky: true,
            countdown: 3,
            show_buddy: true,
            follow_cursor: true,
            speed: 0.5,
            let_model_see_freefall: false,
            onboarded: false,
            capture_mode: CaptureMode::Screen,
            private_app: String::new(),
            disclosure_accepted: false,
            live_provider: DEFAULT_LIVE_PROVIDER.to_string(),
            stt_provider: String::new(),
            stt_base_url: String::new(),
            auto_start_brain: true,
            voice_on: true,
            voice_engine: VoiceEngine::System,
            voice_name: String::new(),
            voice_rate: 0.5,
            pointer_tolerance: PointerTolerance::Standard,
        }
    }
}

impl AppSettings {
    pub fn sanitize(&mut self) {
        self.countdown = self.countdown.clamp(1, 10);
        self.speed = self.speed.clamp(0.0, 1.0);
        self.voice_rate = self.voice_rate.clamp(0.0, 1.0);
        self.live_provider = live_provider_for_app(&self.live_provider);
        if !self.drive_consent && self.mode == InputMode::Drive {
            self.mode = InputMode::Background;
        }
    }

    pub fn load_from(path: &Path) -> Self {
        let mut s = std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AppSettings>(&raw).ok())
            .unwrap_or_default();
        s.sanitize();
        s
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        atomic_write(path, json.as_bytes())
    }
}

pub fn config_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("freefall");
    }
    home_dir().join(".config").join("freefall")
}

pub fn data_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("freefall");
    }
    home_dir().join(".local").join("share").join("freefall")
}

pub fn state_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_STATE_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("freefall");
    }
    home_dir().join(".local").join("state").join("freefall")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

pub fn brain_record_path() -> PathBuf {
    data_dir().join("brain.json")
}

pub fn brain_log_path() -> PathBuf {
    state_dir().join("brain.log")
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let tmp = parent.join(format!(
        ".{}.tmp.{}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("file"),
        std::process::id()
    ));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_match_spec() {
        let s = AppSettings::default();
        assert_eq!(s.mode, InputMode::Background);
        assert_eq!(s.brain_url, "ws://127.0.0.1:8765/v1/session");
        assert_eq!(s.provider, "OpenAI");
        assert_eq!(s.model, "gpt-6-luna");
        assert!(!s.drive_consent);
        assert!(s.confirm_risky);
        assert_eq!(s.countdown, 3);
        assert!(s.show_buddy);
        assert!(s.follow_cursor);
        assert!((s.speed - 0.5).abs() < 1e-6);
        assert!(!s.let_model_see_freefall);
        assert!(!s.onboarded);
        assert_eq!(s.capture_mode, CaptureMode::Screen);
        assert!(s.private_app.is_empty());
        assert!(!s.disclosure_accepted);
        assert_eq!(s.live_provider, "gemini-live:gemini-4-live");
        assert!(s.auto_start_brain);
        assert!(s.voice_on);
        assert_eq!(s.voice_engine, VoiceEngine::System);
        assert!(s.voice_name.is_empty());
        assert!((s.voice_rate - 0.5).abs() < 1e-6);
        assert_eq!(s.pointer_tolerance, PointerTolerance::Standard);
    }

    #[test]
    fn settings_roundtrip_and_sanitize() {
        let dir = std::env::temp_dir().join(format!("ff-settings-test-{}", std::process::id()));
        let path = dir.join("settings.json");
        let s = AppSettings {
            mode: InputMode::Drive,
            drive_consent: false,
            countdown: 99,
            live_provider: "bogus:nope".into(),
            ..Default::default()
        };
        s.save_to(&path).unwrap();
        let loaded = AppSettings::load_from(&path);
        assert_eq!(loaded.mode, InputMode::Background);
        assert_eq!(loaded.countdown, 10);
        assert_eq!(loaded.live_provider, DEFAULT_LIVE_PROVIDER);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mode_notes_include_linux_preview_for_background_and_drive() {
        assert!(InputMode::Background.note().contains(LINUX_DRY_RUN_NOTE));
        assert!(InputMode::Drive.note().contains(LINUX_DRY_RUN_NOTE));
        assert!(!InputMode::DryRun.note().contains(LINUX_DRY_RUN_NOTE));
        assert!(!InputMode::Guide.note().contains(LINUX_DRY_RUN_NOTE));
    }
}
