//! Local brain discovery, launch, environment injection, log redaction and lifecycle
//! (port of `K/BrainLaunch.swift` and `C/BrainProcess.swift`).

use crate::model::providers::local_endpoint;
use crate::model::settings::{brain_log_path, brain_record_path};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BrainRecord {
    pub python: Option<String>,
    pub root: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrainLaunchPlan {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnsureOutcome {
    Started,
    AlreadyRunning,
    Failed(String),
}

/// Build the serve command arguments (`-m freefall.cli serve ...`).
pub fn serve_args(host: &str, port: u16, provider_spec: &str) -> Vec<String> {
    vec![
        "-m".into(),
        "freefall.cli".into(),
        "serve".into(),
        "--host".into(),
        host.into(),
        "--port".into(),
        port.to_string(),
        "--provider".into(),
        provider_spec.into(),
    ]
}

/// Build the extra environment variables for the spawned brain process.
/// Non-empty secret `keys` are passed in and listed in `FREEFALL_APP_KEYS`;
/// non-empty `extra_env` entries (e.g. `FREEFALL_OPENAI_COMPATIBLE_BASE_URL`)
/// are passed directly without being added to `FREEFALL_APP_KEYS`.
/// Always includes `FREEFALL_EXIT_WITH_APP=1` and `PYTHONUNBUFFERED=1`.
pub fn build_child_env(
    keys: &BTreeMap<String, String>,
    extra_env: &BTreeMap<String, String>,
) -> Vec<(String, String)> {
    let mut non_empty: Vec<(&String, &String)> = keys
        .iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .collect();
    non_empty.sort_by(|a, b| a.0.cmp(b.0));

    let mut env: Vec<(String, String)> = non_empty
        .iter()
        .map(|(k, v)| ((*k).clone(), (*v).clone()))
        .collect();
    let names: Vec<&str> = non_empty.iter().map(|(k, _)| k.as_str()).collect();
    env.push(("FREEFALL_APP_KEYS".into(), names.join(",")));
    for (k, v) in extra_env {
        if !v.trim().is_empty() {
            env.push((k.clone(), v.trim().to_string()));
        }
    }
    env.push(("FREEFALL_EXIT_WITH_APP".into(), "1".into()));
    env.push(("PYTHONUNBUFFERED".into(), "1".into()));
    env
}

/// Stable fingerprint of `(spec, keys, extra_env)` so changing model, keys, or
/// custom base URL restarts our brain.
pub fn key_fingerprint(
    spec: &str,
    keys: &BTreeMap<String, String>,
    extra_env: &BTreeMap<String, String>,
) -> String {
    // Simple deterministic FNV-1a 64-bit hash over spec + sorted key/value pairs.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h ^= 0xFF;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    mix(spec.as_bytes());
    for (k, v) in keys {
        if !v.trim().is_empty() {
            mix(k.as_bytes());
            mix(v.as_bytes());
        }
    }
    mix(b"--extra--");
    for (k, v) in extra_env {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            mix(k.as_bytes());
            mix(trimmed.as_bytes());
        }
    }
    format!("{h:016x}")
}

/// Resolve the brain launch command from `brain.json` and executable fallback
/// (`clients/target/{release,debug}/freefall-app` -> `../../..`).
pub fn resolve_launch(
    record: Option<&BrainRecord>,
    exe_path: Option<&Path>,
    host: &str,
    port: u16,
    provider_spec: &str,
) -> Result<BrainLaunchPlan, String> {
    let serve = serve_args(host, port, provider_spec);

    let mut candidate_roots: Vec<PathBuf> = Vec::new();
    if let Some(r) = record.and_then(|rec| rec.root.as_deref()) {
        candidate_roots.push(PathBuf::from(r));
    }
    if let Some(exe) = exe_path
        && let Some(root) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()).and_then(|p| p.parent())
    {
        candidate_roots.push(root.to_path_buf());
    }
    // Keep only roots containing `pyproject.toml`.
    candidate_roots.retain(|r| r.join("pyproject.toml").is_file());

    let root = candidate_roots.first().cloned();

    // 1. Explicit python from brain.json.
    if let Some(py) = record.and_then(|rec| rec.python.as_deref()) {
        let p = PathBuf::from(py);
        if p.is_file() {
            let cwd = root
                .clone()
                .or_else(|| p.parent().and_then(|x| x.parent()).and_then(|x| x.parent()).map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("."));
            return Ok(BrainLaunchPlan {
                program: p,
                args: serve,
                cwd,
            });
        }
    }

    // 2. `<root>/.venv/bin/python`.
    for r in &candidate_roots {
        let venv_py = r.join(".venv").join("bin").join("python");
        if venv_py.is_file() {
            return Ok(BrainLaunchPlan {
                program: venv_py,
                args: serve,
                cwd: r.clone(),
            });
        }
    }

    // 2b. Packaged install (e.g. `.deb`): `<exe>/../lib/freefall/brain-python`
    // or `/usr/lib/freefall/brain-python`.
    let mut packaged_candidates = Vec::new();
    if let Some(exe_dir) = exe_path.and_then(|e| e.parent()) {
        packaged_candidates.push(exe_dir.join("../lib/freefall/brain-python"));
    }
    packaged_candidates.push(PathBuf::from("/usr/lib/freefall/brain-python"));
    for cand in packaged_candidates {
        if cand.is_file() {
            let cwd = cand
                .parent()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"));
            return Ok(BrainLaunchPlan {
                program: cand,
                args: serve,
                cwd,
            });
        }
    }

    // 3. `uv run --quiet --project ROOT python ...`
    if let Some(r) = root {
        let home = std::env::var("HOME").unwrap_or_default();
        let uv_candidates = [
            PathBuf::from(&home).join(".local/bin/uv"),
            PathBuf::from("/opt/homebrew/bin/uv"),
            PathBuf::from("/usr/local/bin/uv"),
            PathBuf::from(&home).join(".cargo/bin/uv"),
            PathBuf::from("/usr/bin/uv"),
        ];
        if let Some(uv) = uv_candidates.into_iter().find(|p| p.is_file()) {
            let mut args = vec![
                "run".into(),
                "--quiet".into(),
                "--project".into(),
                r.to_string_lossy().into_owned(),
                "python".into(),
            ];
            args.extend(serve);
            return Ok(BrainLaunchPlan {
                program: uv,
                args,
                cwd: r,
            });
        }
    }

    Err("Freefall could not find its brain. In the Freefall folder, run: scripts/install-linux.sh"
        .to_string())
}

/// Redact known secret values (>= 8 chars) and common API key/token patterns.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for s in secrets {
        if s.len() >= 8 {
            out = out.replace(s, "[REDACTED]");
        }
    }
    // Redact `Bearer <tok>`, `Basic <tok>`, `sk-<tok>`, `AIza<tok>`, and query params.
    out = redact_prefix_token(&out, "Bearer ", 6);
    out = redact_prefix_token(&out, "Basic ", 6);
    out = redact_prefix_token(&out, "sk-", 8);
    out = redact_prefix_token(&out, "AIza", 30);
    for key in ["key=", "api_key=", "apikey=", "access_token=", "token="] {
        out = redact_query_param(&out, key);
    }
    out
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '~' | '+' | '/' | '=' | '-')
}

fn redact_prefix_token(input: &str, prefix: &str, min_len: usize) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + prefix.len()..];
        let tok_len = after.chars().take_while(|&c| is_token_char(c)).count();
        if tok_len >= min_len {
            out.push_str("[REDACTED]");
            let byte_len = after
                .char_indices()
                .nth(tok_len)
                .map(|(i, _)| i)
                .unwrap_or(after.len());
            rest = &after[byte_len..];
        } else {
            out.push_str(prefix);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn redact_query_param(input: &str, needle: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(needle) {
        out.push_str(&rest[..idx + needle.len()]);
        let after = &rest[idx + needle.len()..];
        let val_end = after
            .find(['&', '"', '\'', ' ', '\t', '\n', '\r'])
            .unwrap_or(after.len());
        if val_end > 0 {
            out.push_str("[REDACTED]");
        }
        rest = &after[val_end..];
    }
    out.push_str(rest);
    out
}

/// Turn a redacted brain log tail into a plain-English error message.
pub fn explain_failure(tail: &str, port: u16, log_path: &Path) -> String {
    if tail.contains("No module named") || tail.contains("ModuleNotFoundError") {
        return "The brain's Python setup is incomplete. In the Freefall folder, run: scripts/install-linux.sh"
            .to_string();
    }
    if tail.contains("already in use") || tail.contains("Errno 98") || tail.contains("Errno 48") {
        return format!(
            "Port {port} is taken by another program. Quit it, or change the brain URL in Settings."
        );
    }
    if tail.contains("must be private") {
        return "The folder ~/.freefall is shared with other users. Run: chmod 700 ~/.freefall"
            .to_string();
    }
    if tail.contains("requires a different Python") || tail.contains("SyntaxError") {
        return "The brain needs Python 3.11 or newer. Run: scripts/install-linux.sh".to_string();
    }
    if let Some(last) = tail.lines().rev().map(str::trim).find(|l| !l.is_empty()) {
        let clipped: String = last.chars().take(160).collect();
        return format!("The brain stopped: {clipped}");
    }
    format!(
        "The brain did not start. See {}",
        log_path.to_string_lossy()
    )
}

pub fn port_is_listening(host: &str, port: u16) -> bool {
    let probe_host = if host == "::1" || host == "localhost" {
        "127.0.0.1"
    } else {
        host
    };
    let Ok(addr) = format!("{probe_host}:{port}").parse::<SocketAddr>() else {
        return false;
    };
    TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_ok()
}

pub struct BrainProcess {
    child: Option<Child>,
    fingerprint: Option<String>,
    log_path: PathBuf,
}

impl Default for BrainProcess {
    fn default() -> Self {
        Self::new()
    }
}

impl BrainProcess {
    pub fn new() -> Self {
        Self {
            child: None,
            fingerprint: None,
            log_path: brain_log_path(),
        }
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(ch) = self.child.as_mut() {
            match ch.try_wait() {
                Ok(None) => return true,
                _ => {
                    self.child = None;
                    self.fingerprint = None;
                }
            }
        }
        false
    }

    /// Ensure a brain is listening at `url`. Starts our own child if needed.
    pub fn ensure(
        &mut self,
        url: &str,
        provider_spec: &str,
        keys: &BTreeMap<String, String>,
        extra_env: &BTreeMap<String, String>,
    ) -> EnsureOutcome {
        let Some((host, port)) = local_endpoint(url) else {
            return EnsureOutcome::AlreadyRunning;
        };
        let fp = key_fingerprint(provider_spec, keys, extra_env);
        if self.is_running() && self.fingerprint.as_deref() != Some(&fp) {
            self.stop();
        }
        if port_is_listening(&host, port) {
            return if self.is_running() {
                EnsureOutcome::Started
            } else {
                EnsureOutcome::AlreadyRunning
            };
        }

        let record: Option<BrainRecord> = std::fs::read_to_string(brain_record_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        let exe = std::env::current_exe().ok();
        let plan = match resolve_launch(record.as_ref(), exe.as_deref(), &host, port, provider_spec)
        {
            Ok(p) => p,
            Err(e) => return EnsureOutcome::Failed(e),
        };

        if let Some(parent) = self.log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let log_file = match create_private_log(&self.log_path) {
            Ok(f) => f,
            Err(e) => return EnsureOutcome::Failed(format!("Could not open brain log: {e}")),
        };
        let log_err = match log_file.try_clone() {
            Ok(f) => f,
            Err(e) => return EnsureOutcome::Failed(format!("Could not clone brain log: {e}")),
        };

        let mut cmd = Command::new(&plan.program);
        cmd.args(&plan.args)
            .current_dir(&plan.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::from(log_file))
            .stderr(Stdio::from(log_err));
        for (k, v) in build_child_env(keys, extra_env) {
            cmd.env(k, v);
        }

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return EnsureOutcome::Failed(format!("Could not start the brain: {e}")),
        };
        self.child = Some(child);
        self.fingerprint = Some(fp);

        let deadline = Instant::now() + Duration::from_secs(25);
        while Instant::now() < deadline {
            if port_is_listening(&host, port) {
                return EnsureOutcome::Started;
            }
            if !self.is_running() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }

        let tail = read_log_tail(&self.log_path, 4000);
        let secret_vals: Vec<String> = keys.values().cloned().collect();
        let clean = redact(&tail, &secret_vals);
        self.stop();
        EnsureOutcome::Failed(explain_failure(&clean, port, &self.log_path))
    }

    /// Stop only the brain child we started: SIGTERM (via kill/stdin close), wait up to 3 s, SIGKILL.
    pub fn stop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        self.fingerprint = None;
        // Closing stdin notifies `FREEFALL_EXIT_WITH_APP=1`.
        drop(child.stdin.take());
        #[cfg(unix)]
        {
            let _ = Command::new("kill")
                .args(["-TERM", &child.id().to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for BrainProcess {
    fn drop(&mut self) {
        self.stop();
    }
}

fn create_private_log(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

fn read_log_tail(path: &Path, max_bytes: usize) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(max_bytes);
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serve_args_and_child_env() {
        let args = serve_args("127.0.0.1", 8765, "fake:demo");
        assert_eq!(
            args,
            vec!["-m", "freefall.cli", "serve", "--host", "127.0.0.1", "--port", "8765", "--provider", "fake:demo"]
        );
        let mut keys = BTreeMap::new();
        keys.insert("OPENAI_API_KEY".into(), "sk-1234567890".into());
        keys.insert("EMPTY_KEY".into(), "   ".into());
        keys.insert("ANTHROPIC_API_KEY".into(), "sk-ant-abcdef123".into());
        let mut extra = BTreeMap::new();
        extra.insert(
            "FREEFALL_OPENAI_COMPATIBLE_BASE_URL".into(),
            "https://api.example.com/v1".into(),
        );
        let env = build_child_env(&keys, &extra);
        assert!(env.iter().any(|(k, v)| k == "FREEFALL_APP_KEYS" && v == "ANTHROPIC_API_KEY,OPENAI_API_KEY"));
        assert!(env.iter().any(|(k, v)| k == "FREEFALL_OPENAI_COMPATIBLE_BASE_URL" && v == "https://api.example.com/v1"));
        assert!(env.iter().any(|(k, v)| k == "FREEFALL_EXIT_WITH_APP" && v == "1"));
        assert!(env.iter().any(|(k, v)| k == "PYTHONUNBUFFERED" && v == "1"));
        assert!(!env.iter().any(|(k, _)| k == "EMPTY_KEY"));
    }

    #[test]
    fn redacts_secrets_and_tokens() {
        let raw = "Authorization: Bearer abcdef123456 and sk-secret12345 and ?api_key=xyz999&x=1";
        let out = redact(raw, &["my-super-secret".into()]);
        assert!(!out.contains("abcdef123456"));
        assert!(!out.contains("sk-secret12345"));
        assert!(!out.contains("xyz999"));
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn explains_common_failures() {
        let lp = Path::new("/tmp/brain.log");
        assert!(explain_failure("ModuleNotFoundError: No module named 'freefall'", 8765, lp).contains("incomplete"));
        assert!(explain_failure("OSError: [Errno 98] Address already in use", 8765, lp).contains("Port 8765"));
        assert!(explain_failure("directory must be private", 8765, lp).contains("chmod 700"));
        assert!(explain_failure("", 8765, lp).contains("/tmp/brain.log"));
    }

    #[test]
    fn fingerprint_changes_with_spec_or_keys() {
        let mut k1 = BTreeMap::new();
        k1.insert("OPENAI_API_KEY".into(), "sk-aaa".into());
        let mut k2 = BTreeMap::new();
        k2.insert("OPENAI_API_KEY".into(), "sk-bbb".into());
        let e1 = BTreeMap::new();
        let mut e2 = BTreeMap::new();
        e2.insert(
            "FREEFALL_OPENAI_COMPATIBLE_BASE_URL".into(),
            "https://api.example.com/v1".into(),
        );
        assert_ne!(
            key_fingerprint("openai:gpt-6-luna", &k1, &e1),
            key_fingerprint("openai:gpt-6-luna", &k2, &e1)
        );
        assert_ne!(
            key_fingerprint("openai:gpt-6-luna", &k1, &e1),
            key_fingerprint("fake:demo", &k1, &e1)
        );
        assert_ne!(
            key_fingerprint("openai-compatible:m", &k1, &e1),
            key_fingerprint("openai-compatible:m", &k1, &e2)
        );
    }

    #[test]
    fn resolve_launch_finds_packaged_brain_relative_to_exe() {
        let tmp = std::env::temp_dir().join(format!(
            "freefall-pkg-test-{}",
            std::process::id()
        ));
        let bin_dir = tmp.join("usr/bin");
        let lib_dir = tmp.join("usr/lib/freefall");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&bin_dir).unwrap();
        std::fs::create_dir_all(&lib_dir).unwrap();
        let launcher = lib_dir.join("brain-python");
        std::fs::write(&launcher, "#!/bin/sh\n").unwrap();

        let exe = bin_dir.join("freefall-app");
        let plan = resolve_launch(None, Some(&exe), "127.0.0.1", 8765, "fake:demo").unwrap();
        assert_eq!(plan.program, bin_dir.join("../lib/freefall/brain-python"));
        assert_eq!(plan.args[0], "-m");
        assert_eq!(plan.args[1], "freefall.cli");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
