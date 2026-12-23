//! PipeWire audio capture (`pw-record`) and playback (`pw-play`),
//! PCM16 24 kHz mono little-endian, 40 ms chunks (960 samples = 1920 bytes).

use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

pub const SAMPLE_RATE: u32 = 24_000;
pub const CHANNELS: u32 = 1;
pub const CHUNK_SAMPLES: usize = 960; // 40 ms @ 24 kHz
pub const CHUNK_BYTES: usize = CHUNK_SAMPLES * 2; // PCM16 LE

/// Compute normalized level `0.0..=1.0` from PCM16 LE samples:
/// RMS -> dBFS mapped `-50..0` -> `0..1`.
pub fn pcm16_level(pcm_le: &[u8]) -> f32 {
    let n = pcm_le.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let mut sum_sq = 0.0f64;
    for pair in pcm_le.chunks_exact(2) {
        let s = i16::from_le_bytes([pair[0], pair[1]]) as f64 / 32768.0;
        sum_sq += s * s;
    }
    let rms = (sum_sq / n as f64).sqrt();
    if rms <= 1e-9 {
        return 0.0;
    }
    let dbfs = 20.0 * rms.log10();
    ((dbfs + 50.0) / 50.0).clamp(0.0, 1.0) as f32
}

/// Pure byte accumulator that yields fixed 40 ms (1920-byte) chunks and flushes the tail.
#[derive(Default)]
pub struct MicChunker {
    buf: Vec<u8>,
}

impl MicChunker {
    pub fn push(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        while self.buf.len() >= CHUNK_BYTES {
            let chunk: Vec<u8> = self.buf.drain(..CHUNK_BYTES).collect();
            out.push(chunk);
        }
        out
    }

    pub fn flush(&mut self) -> Option<Vec<u8>> {
        if self.buf.is_empty() {
            return None;
        }
        // Keep even byte count for PCM16.
        if self.buf.len() % 2 == 1 {
            self.buf.push(0);
        }
        Some(std::mem::take(&mut self.buf))
    }
}

#[derive(Clone, Debug)]
pub struct MicChunk {
    pub pcm16_le: Vec<u8>,
    pub level: f32,
}

/// Streams microphone audio via `pw-record` into an `mpsc::Receiver<MicChunk>`.
pub struct MicStreamer {
    stop_flag: Arc<AtomicBool>,
    child_pid: Arc<std::sync::Mutex<Option<u32>>>,
    thread: Option<JoinHandle<()>>,
    rx: Option<mpsc::Receiver<MicChunk>>,
}

impl Default for MicStreamer {
    fn default() -> Self {
        Self::new()
    }
}

impl MicStreamer {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            child_pid: Arc::new(std::sync::Mutex::new(None)),
            thread: None,
            rx: None,
        }
    }

    pub fn is_active(&self) -> bool {
        self.thread.is_some()
    }

    pub fn start(&mut self) -> Result<(), String> {
        self.stop();
        let mut child = Command::new("pw-record")
            .args([
                "--format",
                "s16",
                "--rate",
                "24000",
                "--channels",
                "1",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Microphone unavailable: {e}"))?;

        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Microphone unavailable: no stdout".to_string())?;
        let pid = child.id();
        *self.child_pid.lock().unwrap() = Some(pid);
        self.stop_flag.store(false, Ordering::SeqCst);

        let (tx, rx) = mpsc::channel();
        let stop_flag = self.stop_flag.clone();
        let child_pid = self.child_pid.clone();

        let handle = std::thread::spawn(move || {
            let mut reader = stdout;
            let mut chunker = MicChunker::default();
            let mut buf = [0u8; 4096];
            while !stop_flag.load(Ordering::Relaxed) {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for chunk in chunker.push(&buf[..n]) {
                            let level = pcm16_level(&chunk);
                            if tx.send(MicChunk { pcm16_le: chunk, level }).is_err() {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            if let Some(tail) = chunker.flush() {
                let level = pcm16_level(&tail);
                let _ = tx.send(MicChunk {
                    pcm16_le: tail,
                    level,
                });
            }
            let _ = child.kill();
            let _ = child.wait();
            *child_pid.lock().unwrap() = None;
        });

        self.thread = Some(handle);
        self.rx = Some(rx);
        Ok(())
    }

    pub fn poll_chunks(&self) -> Vec<MicChunk> {
        let mut out = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(c) = rx.try_recv() {
                out.push(c);
            }
        }
        out
    }

    /// Stop recording and return any remaining tail chunks.
    pub fn stop(&mut self) -> Vec<MicChunk> {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(pid) = *self.child_pid.lock().unwrap() {
            #[cfg(unix)]
            {
                let _ = Command::new("kill")
                    .args(["-TERM", &pid.to_string()])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        let tail = self.poll_chunks();
        self.rx = None;
        tail
    }
}

impl Drop for MicStreamer {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

/// Plays incoming PCM16 24 kHz mono audio chunks via `pw-play`.
pub struct VoicePlayer {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
}

impl Default for VoicePlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl VoicePlayer {
    pub fn new() -> Self {
        Self {
            child: None,
            stdin: None,
        }
    }

    pub fn play(&mut self, pcm16_le: &[u8]) {
        if pcm16_le.is_empty() {
            return;
        }
        if self.stdin.is_none() {
            let Ok(mut child) = Command::new("pw-play")
                .args([
                    "--format",
                    "s16",
                    "--rate",
                    "24000",
                    "--channels",
                    "1",
                    "-",
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                return;
            };
            self.stdin = child.stdin.take();
            self.child = Some(child);
        }
        if let Some(stdin) = self.stdin.as_mut()
            && stdin.write_all(pcm16_le).is_err()
        {
            self.flush();
        }
    }

    /// Barge-in flush: immediately drop and kill any queued playback.
    pub fn flush(&mut self) {
        self.stdin = None;
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }

    pub fn stop(&mut self) {
        self.flush();
    }
}

impl Drop for VoicePlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunker_splits_40ms_chunks_and_flushes_tail() {
        let mut c = MicChunker::default();
        assert!(c.push(&vec![0u8; 1000]).is_empty());
        let chunks = c.push(&vec![0u8; 3000]);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0].len(), CHUNK_BYTES);
        assert_eq!(chunks[1].len(), CHUNK_BYTES);
        let tail = c.flush().unwrap();
        assert_eq!(tail.len(), 4000 - 2 * CHUNK_BYTES);
        assert!(c.flush().is_none());
    }

    #[test]
    fn pcm16_level_maps_silence_and_loud_signal() {
        let silence = vec![0u8; CHUNK_BYTES];
        assert_eq!(pcm16_level(&silence), 0.0);

        let mut loud = Vec::with_capacity(CHUNK_BYTES);
        for _ in 0..CHUNK_SAMPLES {
            loud.extend_from_slice(&16384i16.to_le_bytes());
        }
        let lv = pcm16_level(&loud);
        assert!(lv > 0.8 && lv < 1.0, "lv={lv}");
    }
}
