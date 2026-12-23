//! Spoken replies (`spd-say` on Linux; OpenAI cloud voice configuration & fallback).

use crate::model::settings::VoiceEngine;
use std::process::{Child, Command, Stdio};

pub const OPENAI_VOICES: [&str; 9] = [
    "alloy", "ash", "coral", "echo", "fable", "nova", "onyx", "sage", "shimmer",
];

#[derive(Clone, Debug, PartialEq)]
pub struct SpeechConfig {
    pub enabled: bool,
    pub engine: VoiceEngine,
    pub voice_name: String,
    pub rate: f64,
}

impl Default for SpeechConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: VoiceEngine::System,
            voice_name: String::new(),
            rate: 0.5,
        }
    }
}

/// Map `0.0..=1.0` rate slider to `spd-say` `-r` (`-100..=100`, 0.5 -> 0).
pub fn rate_to_spd_say(rate: f64) -> i32 {
    let r = rate.clamp(0.0, 1.0);
    ((r - 0.5) * 160.0).round().clamp(-100.0, 100.0) as i32
}

/// Validate OpenAI voice name, falling back to `"alloy"`.
pub fn openai_voice_or_default(name: &str) -> &'static str {
    let lc = name.trim().to_ascii_lowercase();
    OPENAI_VOICES
        .iter()
        .copied()
        .find(|&v| v == lc)
        .unwrap_or("alloy")
}

/// List local speech-dispatcher voices (if available).
pub fn list_system_voices() -> Vec<String> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("spd-say").arg("--list-synthesis-voices").output()
            && out.status.success()
        {
            let s = String::from_utf8_lossy(&out.stdout);
            return s
                .lines()
                .skip(1)
                .filter_map(|line| {
                    let mut parts = line.split_whitespace();
                    let name = parts.next()?;
                    let lang = parts.next().unwrap_or("");
                    if lang.is_empty() {
                        Some(name.to_string())
                    } else {
                        Some(format!("{name} ({lang})"))
                    }
                })
                .take(24)
                .collect();
        }
    }
    Vec::new()
}

pub struct Speaker {
    child: Option<Child>,
}

impl Default for Speaker {
    fn default() -> Self {
        Self::new()
    }
}

impl Speaker {
    pub fn new() -> Self {
        Self { child: None }
    }

    pub fn speak(&mut self, text: &str, cfg: &SpeechConfig) {
        if !cfg.enabled || text.trim().is_empty() {
            return;
        }
        self.stop();
        // On Linux, `spd-say` handles local speech (and acts as immediate fallback
        // when OpenAI cloud voice is selected without a streaming HTTP client).
        let rate = rate_to_spd_say(cfg.rate).to_string();
        let mut cmd = Command::new("spd-say");
        cmd.args(["-r", &rate]);
        if cfg.engine == VoiceEngine::System && !cfg.voice_name.trim().is_empty() {
            let voice_id = cfg
                .voice_name
                .split_whitespace()
                .next()
                .unwrap_or(&cfg.voice_name);
            cmd.args(["-y", voice_id]);
        }
        cmd.arg(text)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if let Ok(child) = cmd.spawn() {
            self.child = Some(child);
        }
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        #[cfg(target_os = "linux")]
        {
            let _ = Command::new("spd-say")
                .arg("--cancel")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_and_voice_mapping() {
        assert_eq!(rate_to_spd_say(0.5), 0);
        assert!(rate_to_spd_say(0.0) < 0);
        assert!(rate_to_spd_say(1.0) > 0);
        assert_eq!(openai_voice_or_default("Nova"), "nova");
        assert_eq!(openai_voice_or_default("unknown"), "alloy");
    }
}
