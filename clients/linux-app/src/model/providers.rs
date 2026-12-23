//! Brain providers, model spec, URL validation, effective mode and key accounts
//! (port of `K/BrainLaunch.swift` and `LiveProviders`).

use crate::model::settings::InputMode;

pub const DEFAULT_BRAIN_URL: &str = "ws://127.0.0.1:8765/v1/session";
pub const DEFAULT_LIVE_PROVIDER: &str = "gemini-live:gemini-4-live";
pub const DEFAULT_STT_PROVIDER: &str = "openai:gpt-4o-mini-transcribe";
pub const GEMINI_STT_PROVIDER: &str = "gemini:gemini-3.5-flash-lite";
pub const DEEPSEEK_STT_PROVIDER: &str = "deepseek:asr";
pub const CUSTOM_STT_PROVIDER: &str = "openai-compatible:whisper-1";
pub const APP_VERSION: &str = "0.2.0";

pub const API_KEY_ACCOUNTS: [&str; 7] = [
    "OPENROUTER_API_KEY",
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "GEMINI_API_KEY",
    "DEEPSEEK_API_KEY",
    "OPENAI_COMPATIBLE_API_KEY",
    "STT_API_KEY",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provider {
    pub name: &'static str,
    pub vendor: &'static str,
    pub key_account: Option<&'static str>,
    pub default_model: &'static str,
    pub scripted: bool,
    pub key_hint: &'static str,
}

pub const PROVIDERS: [Provider; 8] = [
    Provider {
        name: "OpenRouter",
        vendor: "openrouter",
        key_account: Some("OPENROUTER_API_KEY"),
        default_model: "google/gemini-3.1-flash-lite",
        scripted: false,
        key_hint: "One key for many models: openrouter.ai/keys",
    },
    Provider {
        name: "OpenAI",
        vendor: "openai",
        key_account: Some("OPENAI_API_KEY"),
        default_model: "gpt-6-luna",
        scripted: false,
        key_hint: "platform.openai.com/api-keys",
    },
    Provider {
        name: "Anthropic",
        vendor: "anthropic",
        key_account: Some("ANTHROPIC_API_KEY"),
        default_model: "claude-haiku-5-5",
        scripted: false,
        key_hint: "console.anthropic.com/settings/keys",
    },
    Provider {
        name: "Gemini",
        vendor: "gemini",
        key_account: Some("GEMINI_API_KEY"),
        default_model: "gemini-3.1-flash-lite",
        scripted: false,
        key_hint: "aistudio.google.com/apikey",
    },
    Provider {
        name: "DeepSeek",
        vendor: "deepseek",
        key_account: Some("DEEPSEEK_API_KEY"),
        default_model: "deepseek-flash",
        scripted: false,
        key_hint: "platform.deepseek.com/api_keys (vision + STT via /v1/tools/asr)",
    },
    Provider {
        name: "Custom",
        vendor: "openai-compatible",
        key_account: Some("OPENAI_COMPATIBLE_API_KEY"),
        default_model: "gpt-4o-mini",
        scripted: false,
        key_hint: "OpenAI-compatible /v1/chat/completions endpoint; key optional for local",
    },
    Provider {
        name: "Local",
        vendor: "ollama",
        key_account: None,
        default_model: "qwen2.5vl:7b",
        scripted: false,
        key_hint: "Runs on this computer with Ollama, no key needed",
    },
    Provider {
        name: "Demo",
        vendor: "fake",
        key_account: None,
        default_model: "demo",
        scripted: true,
        key_hint: "A scripted model for a first look: no key, no network",
    },
];

pub fn is_custom_provider(name: &str) -> bool {
    provider_named(name).vendor == "openai-compatible"
}

/// Case-insensitive lookup by display name (or vendor); unknown falls back to OpenRouter.
pub fn provider_named(name: &str) -> &'static Provider {
    let lower = name.trim().to_ascii_lowercase();
    PROVIDERS
        .iter()
        .find(|p| p.name.to_ascii_lowercase() == lower || p.vendor == lower)
        .unwrap_or(&PROVIDERS[0])
}

/// `"<vendor>:<trimmed model or default>"`.
pub fn spec(provider_name: &str, model: &str) -> String {
    let p = provider_named(provider_name);
    let m = model.trim();
    let m = if m.is_empty() { p.default_model } else { m };
    format!("{}:{m}", p.vendor)
}

/// Effective input mode after applying Demo restriction and Drive consent.
pub fn effective_mode(requested: InputMode, provider_name: &str, drive_consent: bool) -> InputMode {
    let p = provider_named(provider_name);
    if p.scripted {
        return if requested == InputMode::Guide {
            InputMode::Guide
        } else {
            InputMode::DryRun
        };
    }
    if requested == InputMode::Drive && !drive_consent {
        return InputMode::Background;
    }
    requested
}

/// Sanitize a saved live-provider string (only allowed vendors pass).
pub fn live_provider_for_app(saved: &str) -> String {
    let trimmed = saved.trim();
    if let Some((vendor, rest)) = trimmed.split_once(':') {
        let v = vendor.trim().to_ascii_lowercase();
        let allowed = matches!(
            v.as_str(),
            "gemini-live" | "gemini" | "openai-realtime" | "realtime" | "openai"
        );
        if allowed && !rest.trim().is_empty() {
            return trimmed.to_string();
        }
    }
    DEFAULT_LIVE_PROVIDER.to_string()
}

pub fn live_vendor(live_provider: &str) -> &str {
    live_provider
        .split_once(':')
        .map(|(v, _)| v.trim())
        .unwrap_or(live_provider.trim())
}

/// Resolve the effective speech-to-text spec (`<vendor>:<model>`) for push-to-talk.
/// When `saved_stt` is blank ("Auto"), prefers the active provider's native STT if its
/// key is saved (DeepSeek / Gemini), else OpenAI -> DeepSeek -> Gemini -> Custom.
pub fn effective_stt_spec(
    saved_stt: &str,
    provider_name: &str,
    custom_base_url: &str,
    has_openai_key: bool,
    has_gemini_key: bool,
    has_deepseek_key: bool,
) -> String {
    let trimmed = saved_stt.trim();
    if !trimmed.is_empty() && trimmed.contains(':') {
        return trimmed.to_string();
    }
    let active_vendor = provider_named(provider_name).vendor;
    if active_vendor == "deepseek" && has_deepseek_key {
        return DEEPSEEK_STT_PROVIDER.to_string();
    }
    if active_vendor == "gemini" && has_gemini_key {
        return GEMINI_STT_PROVIDER.to_string();
    }
    if has_openai_key {
        return DEFAULT_STT_PROVIDER.to_string();
    }
    if has_deepseek_key {
        return DEEPSEEK_STT_PROVIDER.to_string();
    }
    if has_gemini_key {
        return GEMINI_STT_PROVIDER.to_string();
    }
    if is_custom_provider(provider_name) && is_valid_custom_base_url(custom_base_url) {
        return CUSTOM_STT_PROVIDER.to_string();
    }
    DEFAULT_STT_PROVIDER.to_string()
}

/// Key accounts to pass to a locally launched brain, deduplicated in order:
/// provider's account, live vendor's key, STT vendor's key, and `OPENAI_API_KEY`.
pub fn key_accounts_for_brain(provider_name: &str, live_provider: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let mut push = |acc: &'static str| {
        if !out.contains(&acc) {
            out.push(acc);
        }
    };
    if let Some(acc) = provider_named(provider_name).key_account {
        push(acc);
    }
    let lv = live_vendor(live_provider).to_ascii_lowercase();
    match lv.as_str() {
        "gemini-live" | "gemini" => push("GEMINI_API_KEY"),
        "openai-realtime" | "realtime" | "openai" => push("OPENAI_API_KEY"),
        _ => {}
    }
    push("OPENAI_API_KEY");
    out
}

pub fn stt_key_account(stt_spec: &str) -> Option<&'static str> {
    let vendor = stt_spec.split_once(':')?.0.trim().to_ascii_lowercase();
    match vendor.as_str() {
        "openai" => Some("OPENAI_API_KEY"),
        "gemini" => Some("GEMINI_API_KEY"),
        "deepseek" => Some("DEEPSEEK_API_KEY"),
        "openai-compatible" => Some("OPENAI_COMPATIBLE_API_KEY"),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedBrainUrl {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path: String,
    pub has_explicit_port: bool,
}

/// Validate a brain WebSocket URL (`ws://` or `wss://`, non-empty host, no fragment,
/// port 1..=65535 if given).
pub fn parse_brain_url(raw: &str) -> Option<ParsedBrainUrl> {
    let s = raw.trim();
    if s.is_empty() || s.contains('#') || s.chars().any(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = if let Some(r) = s.strip_prefix("ws://") {
        ("ws", r)
    } else {
        ("wss", s.strip_prefix("wss://")?)
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port_str) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let host = &after_open[..close];
        let tail = &after_open[close + 1..];
        let port_str = if tail.is_empty() {
            None
        } else {
            Some(tail.strip_prefix(':')?)
        };
        (host, port_str)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            // Unbracketed IPv6 is invalid in URLs.
            return None;
        }
        (h, Some(p))
    } else {
        (authority, None)
    };
    if host.is_empty() {
        return None;
    }
    let (port, has_explicit_port) = match port_str {
        Some(ps) => {
            if ps.is_empty() || !ps.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let n: u32 = ps.parse().ok()?;
            if n == 0 || n > 65535 {
                return None;
            }
            (n as u16, true)
        }
        None => (if scheme == "wss" { 443 } else { 8765 }, false),
    };
    Some(ParsedBrainUrl {
        scheme: scheme.to_string(),
        host: host.to_string(),
        port,
        path: path.to_string(),
        has_explicit_port,
    })
}

pub fn is_valid_brain_url(raw: &str) -> bool {
    parse_brain_url(raw).is_some()
}

/// If the URL points at a local loopback host (`127.0.0.1`, `localhost`, `::1`),
/// returns `(bind_host, port)` with `localhost` mapped to `127.0.0.1`.
pub fn local_endpoint(raw: &str) -> Option<(String, u16)> {
    let parsed = parse_brain_url(raw)?;
    let lower = parsed.host.to_ascii_lowercase();
    let bind_host = match lower.as_str() {
        "127.0.0.1" | "localhost" => "127.0.0.1".to_string(),
        "::1" => "::1".to_string(),
        _ => return None,
    };
    let port = if parsed.has_explicit_port {
        parsed.port
    } else {
        8765
    };
    Some((bind_host, port))
}

/// Parse and validate a custom OpenAI-compatible HTTP(S) base URL.
/// Returns `(scheme, host)` when valid (`http://` or `https://`, non-empty host,
/// no credentials, no whitespace or fragment, valid port if specified).
pub fn parse_http_base_url(raw: &str) -> Option<(String, String)> {
    let s = raw.trim();
    if s.is_empty() || s.contains('#') || s.chars().any(char::is_whitespace) {
        return None;
    }
    let (scheme, rest) = if let Some(r) = s.strip_prefix("https://") {
        ("https", r)
    } else {
        ("http", s.strip_prefix("http://")?)
    };
    let authority = match rest.find(['/', '?']) {
        Some(idx) => &rest[..idx],
        None => rest,
    };
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port_str) = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        let host = &after_open[..close];
        let tail = &after_open[close + 1..];
        let port_str = if tail.is_empty() {
            None
        } else {
            Some(tail.strip_prefix(':')?)
        };
        (host, port_str)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.contains(':') {
            return None;
        }
        (h, Some(p))
    } else {
        (authority, None)
    };
    if host.is_empty() {
        return None;
    }
    if let Some(ps) = port_str {
        if ps.is_empty() || !ps.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let n: u32 = ps.parse().ok()?;
        if n == 0 || n > 65535 {
            return None;
        }
    }
    Some((scheme.to_string(), host.to_string()))
}

pub fn is_valid_custom_base_url(raw: &str) -> bool {
    parse_http_base_url(raw).is_some()
}

pub fn is_loopback_host(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    if lower == "localhost" || lower == "::1" {
        return true;
    }
    lower
        .parse::<std::net::IpAddr>()
        .map(|ip| ip.is_loopback())
        .unwrap_or(false)
}

/// If `raw` is a valid custom base URL pointing off this computer, returns its host.
pub fn custom_url_external_host(raw: &str) -> Option<String> {
    let (_scheme, host) = parse_http_base_url(raw)?;
    if is_loopback_host(&host) {
        None
    } else {
        Some(host)
    }
}

/// True when `raw` uses cleartext `http://` to a non-loopback host (which the brain
/// refuses unless `FREEFALL_ALLOW_CLEARTEXT_BASE_URL=1`).
pub fn is_cleartext_remote_base_url(raw: &str) -> bool {
    let Some((scheme, host)) = parse_http_base_url(raw) else {
        return false;
    };
    scheme == "http" && !is_loopback_host(&host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_lookup_and_spec() {
        assert_eq!(provider_named("openai").name, "OpenAI");
        assert_eq!(provider_named("DEMO").vendor, "fake");
        assert_eq!(provider_named("unknown").name, "OpenRouter");
        assert_eq!(spec("OpenAI", ""), "openai:gpt-6-luna");
        assert_eq!(spec("OpenAI", "  gpt-5  "), "openai:gpt-5");
        assert_eq!(spec("Demo", "demo"), "fake:demo");
    }

    #[test]
    fn effective_mode_rules() {
        assert_eq!(effective_mode(InputMode::Background, "Demo", true), InputMode::DryRun);
        assert_eq!(effective_mode(InputMode::Drive, "Demo", true), InputMode::DryRun);
        assert_eq!(effective_mode(InputMode::Guide, "Demo", false), InputMode::Guide);
        assert_eq!(effective_mode(InputMode::Drive, "OpenAI", false), InputMode::Background);
        assert_eq!(effective_mode(InputMode::Drive, "OpenAI", true), InputMode::Drive);
        assert_eq!(effective_mode(InputMode::Background, "OpenAI", false), InputMode::Background);
    }

    #[test]
    fn key_accounts_deduplicated_in_order() {
        assert_eq!(
            key_accounts_for_brain("Anthropic", "gemini-live:gemini-4-live"),
            vec!["ANTHROPIC_API_KEY", "GEMINI_API_KEY", "OPENAI_API_KEY"]
        );
        assert_eq!(
            key_accounts_for_brain("OpenAI", "openai-realtime:gpt-realtime"),
            vec!["OPENAI_API_KEY"]
        );
        assert_eq!(
            key_accounts_for_brain("Local", "gemini-live:gemini-4-live"),
            vec!["GEMINI_API_KEY", "OPENAI_API_KEY"]
        );
    }

    #[test]
    fn brain_url_validation() {
        assert!(!is_valid_brain_url(""));
        assert!(!is_valid_brain_url("local-brain"));
        assert!(!is_valid_brain_url("http://127.0.0.1:8765/v1/session"));
        assert!(!is_valid_brain_url("ws:/v1/session"));
        assert!(!is_valid_brain_url("ws://127.0.0.1:99999/v1/session"));
        assert!(!is_valid_brain_url("ws://127.0.0.1:0/v1/session"));
        assert!(!is_valid_brain_url("ws://127.0.0.1:8765/v1/session#frag"));
        assert!(is_valid_brain_url("ws://127.0.0.1:8765/v1/session"));
        assert!(is_valid_brain_url("wss://brain.example.com/v1/session"));
        assert!(is_valid_brain_url("ws://[::1]:8765/v1/session"));
    }

    #[test]
    fn local_endpoint_detection() {
        assert_eq!(
            local_endpoint("ws://127.0.0.1:8765/v1/session"),
            Some(("127.0.0.1".into(), 8765))
        );
        assert_eq!(
            local_endpoint("ws://localhost:9000/v1/session"),
            Some(("127.0.0.1".into(), 9000))
        );
        assert_eq!(
            local_endpoint("ws://[::1]/v1/session"),
            Some(("::1".into(), 8765))
        );
        assert_eq!(local_endpoint("wss://remote.example.com/v1/session"), None);
    }

    #[test]
    fn live_provider_sanitization() {
        assert_eq!(live_provider_for_app(""), DEFAULT_LIVE_PROVIDER);
        assert_eq!(live_provider_for_app("fake:demo"), DEFAULT_LIVE_PROVIDER);
        assert_eq!(
            live_provider_for_app("openai-realtime:gpt-realtime"),
            "openai-realtime:gpt-realtime"
        );
    }

    #[test]
    fn custom_provider_and_base_url_validation() {
        assert!(is_custom_provider("Custom"));
        assert!(is_custom_provider("openai-compatible"));
        assert!(!is_custom_provider("OpenAI"));
        assert_eq!(
            spec("Custom", "deepseek-chat"),
            "openai-compatible:deepseek-chat"
        );
        assert_eq!(
            key_accounts_for_brain("Custom", "gemini-live:gemini-4-live"),
            vec!["OPENAI_COMPATIBLE_API_KEY", "GEMINI_API_KEY", "OPENAI_API_KEY"]
        );

        assert!(is_valid_custom_base_url("https://api.example.com/v1"));
        assert!(is_valid_custom_base_url("http://localhost:8000/v1"));
        assert!(is_valid_custom_base_url("http://127.0.0.1:11434/v1"));
        assert!(!is_valid_custom_base_url(""));
        assert!(!is_valid_custom_base_url("ws://localhost:8000/v1"));
        assert!(!is_valid_custom_base_url("https://user:pass@api.example.com/v1"));
        assert!(!is_valid_custom_base_url("https://api.example.com:99999/v1"));

        assert_eq!(
            custom_url_external_host("https://api.deepseek.com/v1").as_deref(),
            Some("api.deepseek.com")
        );
        assert_eq!(custom_url_external_host("http://127.0.0.1:8000/v1"), None);
        assert!(!is_cleartext_remote_base_url("http://localhost:8000/v1"));
        assert!(!is_cleartext_remote_base_url("https://api.example.com/v1"));
        assert!(is_cleartext_remote_base_url("http://192.168.1.50:8000/v1"));

        assert_eq!(
            effective_stt_spec("", "OpenAI", "", true, false, false),
            DEFAULT_STT_PROVIDER
        );
        assert_eq!(
            effective_stt_spec("", "Gemini", "", false, true, false),
            GEMINI_STT_PROVIDER
        );
        assert_eq!(
            effective_stt_spec("", "DeepSeek", "", true, false, true),
            DEEPSEEK_STT_PROVIDER
        );
        assert_eq!(
            effective_stt_spec("", "Custom", "https://api.example.com/v1", false, false, false),
            CUSTOM_STT_PROVIDER
        );
        assert_eq!(
            effective_stt_spec("openai-compatible:SenseVoiceSmall", "OpenAI", "", true, true, true),
            "openai-compatible:SenseVoiceSmall"
        );
        assert_eq!(stt_key_account(DEEPSEEK_STT_PROVIDER), Some("DEEPSEEK_API_KEY"));
    }
}
