//! Disclosure and privacy indicator wording (port of `K/Disclosure.swift`).
//!
//! Uses "this computer" on Linux where macOS says "this Mac".

use crate::model::providers::{custom_url_external_host, live_vendor, provider_named};
use crate::model::settings::CaptureMode;

pub const PRIVATE_MODE_HINT: &str = "Private mode sends only the windows of one app you pick.";

pub fn company(vendor: &str) -> Option<&'static str> {
    match vendor.trim().to_ascii_lowercase().as_str() {
        "openrouter" => Some("OpenRouter"),
        "openai" | "openai-realtime" | "realtime" => Some("OpenAI"),
        "anthropic" => Some("Anthropic"),
        "gemini" | "gemini-live" | "gemini-computer-use" => Some("Google"),
        "deepseek" => Some("DeepSeek"),
        "dashscope" | "qwen" | "qwen-omni" => Some("Alibaba Cloud"),
        _ => None,
    }
}

pub fn model_company(model: &str) -> Option<&'static str> {
    let (prefix, _) = model.trim().split_once('/')?;
    match prefix.trim().to_ascii_lowercase().as_str() {
        "google" => Some("Google"),
        "openai" => Some("OpenAI"),
        "anthropic" => Some("Anthropic"),
        "meta-llama" | "meta" => Some("Meta"),
        "mistralai" | "mistral" => Some("Mistral"),
        "qwen" => Some("Alibaba Cloud"),
        "x-ai" | "xai" => Some("xAI"),
        "deepseek" => Some("DeepSeek"),
        "moonshotai" => Some("Moonshot AI"),
        "z-ai" => Some("Zhipu AI"),
        "amazon" => Some("Amazon"),
        "microsoft" => Some("Microsoft"),
        "cohere" => Some("Cohere"),
        _ => None,
    }
}

pub fn planner_name(vendor: &str, model: &str) -> Option<String> {
    let base = company(vendor)?;
    if let Some(routed) = model_company(model)
        && routed != base
    {
        return Some(format!("{base} ({routed} model)"));
    }
    Some(base.to_string())
}

/// Ordered, deduplicated list of external companies that receive data.
pub fn recipients(
    provider_name: &str,
    model: &str,
    custom_base_url: Option<&str>,
    live_provider: Option<&str>,
    openai_key: bool,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |name: String| {
        if !out.contains(&name) {
            out.push(name);
        }
    };
    let p = provider_named(provider_name);
    let m = if model.trim().is_empty() {
        p.default_model
    } else {
        model.trim()
    };
    if let Some(name) = planner_name(p.vendor, m) {
        push(name);
    } else if p.vendor == "openai-compatible"
        && let Some(host) = custom_base_url.and_then(custom_url_external_host)
    {
        push(host);
    }
    if let Some(lp) = live_provider
        && let Some(c) = company(live_vendor(lp))
    {
        push(c.to_string());
    }
    if openai_key {
        push("OpenAI".to_string());
    }
    out
}

pub fn list(items: &[String]) -> String {
    match items.len() {
        0 => String::new(),
        1 => items[0].clone(),
        2 => format!("{} and {}", items[0], items[1]),
        _ => {
            let head = items[..items.len() - 1].join(", ");
            format!("{head} and {}", items[items.len() - 1])
        }
    }
}

pub fn first_run(recipients: &[String]) -> String {
    if recipients.is_empty() {
        "Freefall reads your screen, your voice and the text of the app you are using on this computer only, while it is running.".to_string()
    } else {
        format!(
            "Freefall sends your screen, your voice and the text of the app you are using to {}, while it is running.",
            list(recipients)
        )
    }
}

pub fn menu_bar_title(
    capture_mode: CaptureMode,
    shared_app: Option<&str>,
    recipients: &[String],
    active: bool,
) -> String {
    let app = shared_app.map(str::trim).filter(|s| !s.is_empty());
    if capture_mode == CaptureMode::App && app.is_none() {
        return "Private: no app picked".to_string();
    }
    if recipients.is_empty() {
        return "Stays on this computer".to_string();
    }
    if !active {
        return format!("Shared with {} when you ask", list(recipients));
    }
    let scope = match capture_mode {
        CaptureMode::Screen => "Screen",
        CaptureMode::App => app.unwrap_or("App"),
    };
    format!("{scope} → {}", recipients.join(", "))
}

pub fn indicator(
    capture_mode: CaptureMode,
    shared_app: Option<&str>,
    recipients: &[String],
    active: bool,
) -> String {
    let app = shared_app.map(str::trim).filter(|s| !s.is_empty());
    match capture_mode {
        CaptureMode::Screen => {
            if recipients.is_empty() {
                "Your screen, voice and app text stay on this computer".to_string()
            } else if active {
                format!(
                    "Sending your screen, voice and app text to {}",
                    list(recipients)
                )
            } else {
                format!(
                    "Shared with {} when you ask: your screen, voice and app text",
                    list(recipients)
                )
            }
        }
        CaptureMode::App => {
            let Some(app_name) = app else {
                return "Private mode: pick an app to share in Settings".to_string();
            };
            if recipients.is_empty() {
                format!("Private: only {app_name}, and it stays on this computer")
            } else if active {
                format!("Private: sending only {app_name} to {}", list(recipients))
            } else {
                format!(
                    "Private: {app_name} only, shared with {} when you ask",
                    list(recipients)
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routed_model_and_recipients() {
        assert_eq!(
            planner_name("openrouter", "google/gemini-3.1-flash-lite").as_deref(),
            Some("OpenRouter (Google model)")
        );
        assert_eq!(
            planner_name("openai", "openai/gpt-5").as_deref(),
            Some("OpenAI")
        );
        assert_eq!(planner_name("ollama", "qwen2.5vl:7b"), None);
        assert_eq!(
            recipients("OpenAI", "gpt-6-luna", None, Some("gemini-live:gemini-4-live"), true),
            vec!["OpenAI", "Google"]
        );
        assert_eq!(recipients("Demo", "demo", None, None, false), Vec::<String>::new());
        assert_eq!(
            recipients("Custom", "my-model", Some("https://api.example.com/v1"), None, false),
            vec!["api.example.com"]
        );
        assert_eq!(
            recipients("Custom", "my-model", Some("http://localhost:8000/v1"), None, false),
            Vec::<String>::new()
        );
    }

    #[test]
    fn list_formatting() {
        assert_eq!(list(&[]), "");
        assert_eq!(list(&["OpenAI".into()]), "OpenAI");
        assert_eq!(list(&["OpenAI".into(), "Google".into()]), "OpenAI and Google");
        assert_eq!(
            list(&["OpenRouter".into(), "Google".into(), "OpenAI".into()]),
            "OpenRouter, Google and OpenAI"
        );
    }

    #[test]
    fn menu_bar_and_indicator_wording() {
        let r = vec!["OpenAI".to_string(), "Google".to_string()];
        assert_eq!(
            menu_bar_title(CaptureMode::Screen, None, &r, true),
            "Screen → OpenAI, Google"
        );
        assert_eq!(
            menu_bar_title(CaptureMode::Screen, None, &r, false),
            "Shared with OpenAI and Google when you ask"
        );
        assert_eq!(
            menu_bar_title(CaptureMode::App, None, &r, true),
            "Private: no app picked"
        );
        assert_eq!(
            menu_bar_title(CaptureMode::App, Some("Firefox"), &r, true),
            "Firefox → OpenAI, Google"
        );
        assert_eq!(
            menu_bar_title(CaptureMode::Screen, None, &[], true),
            "Stays on this computer"
        );
        assert!(indicator(CaptureMode::App, None, &r, false).contains("pick an app"));
        assert!(first_run(&[]).contains("on this computer only"));
        assert!(first_run(&r).contains("OpenAI and Google"));
    }
}
