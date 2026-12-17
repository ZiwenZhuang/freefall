//! The WebSocket to the brain, and an in-memory pair for tests.
//!
//! Speaks plain `ws://` to a loopback brain on this machine only
//! (127.0.0.1, ::1 or localhost). Remote `wss://` brains are not supported yet
//! and are rejected with a clear message.

use std::io::ErrorKind;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use tungstenite::{Message, WebSocket};

use crate::protocol::SESSION_PATH;

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Text(String),
    Binary(Vec<u8>),
    Closed,
}

pub trait Transport {
    fn send_text(&mut self, text: String) -> Result<(), String>;
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String>;
    /// None when nothing arrived within `timeout`.
    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String>;
}

/// Validate a brain WebSocket URL (mirroring `BrainLaunch.sessionURL`, restricted to
/// loopback `ws://` only) and resolve it to a loopback `SocketAddr`.
pub fn validate_brain_url(url: &str) -> Result<SocketAddr, String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("Enter a valid ws:// address in Settings > Brain.".into());
    }
    if trimmed.contains('#') {
        return Err("Brain URL must not contain a fragment (#).".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("wss://") {
        return Err("Remote wss:// brains are not supported yet; use a local ws://127.0.0.1 address.".into());
    }
    let Some(rest) = trimmed.strip_prefix("ws://").or_else(|| trimmed.strip_prefix("WS://")) else {
        return Err("Enter a valid ws:// address in Settings > Brain (only loopback ws:// is supported).".into());
    };
    let (authority, path) = rest
        .split_once('/')
        .map(|(a, p)| (a, format!("/{p}")))
        .unwrap_or((rest, String::new()));
    if authority.is_empty() {
        return Err("Enter a valid ws:// address with a host in Settings > Brain.".into());
    }
    if authority.contains('@') {
        return Err("no credentials in the brain URL".into());
    }
    // Strip query string from path if present; require /v1/session
    let path_only = path.split_once('?').map(|(p, _)| p).unwrap_or(&path);
    if path_only != SESSION_PATH {
        return Err(format!("brain URL must end in {SESSION_PATH}"));
    }
    // Parse host and optional port (default 8765 if omitted)
    let (host, port_str) = if let Some(after_open) = authority.strip_prefix('[') {
        let Some((h, tail)) = after_open.split_once(']') else {
            return Err("bad brain address: unclosed IPv6 bracket".into());
        };
        if tail.is_empty() {
            (format!("[{h}]"), None)
        } else if let Some(p) = tail.strip_prefix(':') {
            (format!("[{h}]"), Some(p))
        } else {
            return Err("bad brain address: unexpected characters after IPv6 host".into());
        }
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h.to_string(), Some(p))
    } else {
        (authority.to_string(), None)
    };
    if host.is_empty() || host == "[]" {
        return Err("Enter a valid ws:// address with a host in Settings > Brain.".into());
    }
    let port: u16 = match port_str {
        Some(p) => {
            let n: u32 = p.parse().map_err(|_| "bad brain address: invalid port".to_string())?;
            if !(1..=65535).contains(&n) {
                return Err("bad brain address: port must be 1-65535".into());
            }
            n as u16
        }
        None => 8765,
    };
    let host_port = format!("{host}:{port}");
    let addrs: Vec<SocketAddr> = host_port
        .to_socket_addrs()
        .map_err(|e| format!("bad brain address: {e}"))?
        .collect();
    let addr = addrs.first().copied().ok_or("bad brain address")?;
    if !addrs.iter().all(|a| a.ip().is_loopback()) {
        return Err("Only a local loopback brain (127.0.0.1, localhost, or ::1) is supported.".into());
    }
    Ok(addr)
}

/// Alias kept for existing callers: parse `ws://HOST:PORT/v1/session` and refuse non-loopback.
pub fn loopback_addr(url: &str) -> Result<SocketAddr, String> {
    validate_brain_url(url)
}

pub struct WsTransport {
    ws: WebSocket<TcpStream>,
}

impl WsTransport {
    pub fn connect(url: &str, timeout: Duration) -> Result<Self, String> {
        let addr = validate_brain_url(url)?;
        let stream = TcpStream::connect_timeout(&addr, timeout).map_err(|e| format!("cannot reach the brain: {e}"))?;
        stream.set_nodelay(true).ok();
        stream.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
        let (ws, _resp) = tungstenite::client::client(url.trim(), stream).map_err(|e| format!("handshake failed: {e}"))?;
        Ok(WsTransport { ws })
    }
}

impl Transport for WsTransport {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        self.ws.send(Message::text(text)).map_err(|e| e.to_string())
    }
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.ws.send(Message::binary(bytes)).map_err(|e| e.to_string())
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        self.ws.get_mut().set_read_timeout(Some(timeout.max(Duration::from_millis(1)))).map_err(|e| e.to_string())?;
        loop {
            return match self.ws.read() {
                Ok(Message::Text(t)) => Ok(Some(Incoming::Text(t.as_str().to_string()))),
                Ok(Message::Binary(b)) => Ok(Some(Incoming::Binary(b.to_vec()))),
                Ok(Message::Close(_)) => Ok(Some(Incoming::Closed)),
                Ok(_) => continue, // ping/pong: tungstenite answers on the next write
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    Ok(None)
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => Ok(Some(Incoming::Closed)),
                Err(e) => Err(e.to_string()),
            };
        }
    }
}

/// One end of an in-memory connection.
pub struct MemTransport {
    tx: Sender<Incoming>,
    rx: Receiver<Incoming>,
}

/// (client end, brain end).
pub fn mem_pair() -> (MemTransport, MemTransport) {
    let (a_tx, a_rx) = channel();
    let (b_tx, b_rx) = channel();
    (MemTransport { tx: a_tx, rx: b_rx }, MemTransport { tx: b_tx, rx: a_rx })
}

impl Transport for MemTransport {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        self.tx.send(Incoming::Text(text)).map_err(|_| "peer gone".into())
    }
    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.tx.send(Incoming::Binary(bytes)).map_err(|_| "peer gone".into())
    }
    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        match self.rx.recv_timeout(timeout) {
            Ok(m) => Ok(Some(m)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Ok(Some(Incoming::Closed)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_brains() {
        assert!(validate_brain_url("ws://127.0.0.1:8765/v1/session").is_ok());
        assert!(validate_brain_url("ws://localhost:8765/v1/session").is_ok());
        assert!(validate_brain_url("ws://[::1]:8765/v1/session").is_ok());
        assert!(validate_brain_url("ws://127.0.0.1/v1/session").is_ok());
        // Rejections mirroring BrainURLTests + loopback restriction
        for bad in [
            "",
            "local-brain",
            "http://127.0.0.1:8765/v1/session",
            "ws:/v1/session",
            "ws://127.0.0.1:99999/v1/session",
            "ws://127.0.0.1:0/v1/session",
            "ws://127.0.0.1:8765/v1/session#frag",
            "ws://10.0.0.2:8765/v1/session",
            "ws://8.8.8.8:80/v1/session",
            "wss://127.0.0.1:8765/v1/session",
            "wss://brain.example.com/v1/session",
            "ws://127.0.0.1:8765/other",
        ] {
            assert!(validate_brain_url(bad).is_err(), "{bad}");
        }
        let with_credentials = format!("ws://user{}127.0.0.1:8765/v1/session", '@');
        assert!(validate_brain_url(&with_credentials).is_err());
    }
}
