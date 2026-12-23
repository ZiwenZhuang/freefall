# `freefall-client-core::driver` API

Contract between `freefall-client-core` (core agent) and `freefall-linux-app` (app agent).
Kept in sync with `clients/core/src/driver.rs`.

## Overview

`Driver` owns the WebSocket `Transport`, the OS `Backends` (capture, accessibility, input,
process probe), the frame gate, the command queue, the input arbiter, and the confirmation
timeout tracker on a dedicated `std::thread` (pure `std::sync::mpsc`, no async runtime).

The app interacts with a session exclusively through a cloneable `DriverHandle` and a
`std::sync::mpsc::Receiver<DriverEvent>`.

## Supporting types re-exported or defined in `freefall_client_core`

- `protocol::Mode`: `DryRun | Background | Drive | Guide`
- `protocol::CaptureMode`: `Screen | App` (`"screen"` | `"app"`)
- `protocol::{SessionCreated, LabelUpdated, TaskUpdated, WireCommand, CommandResult, ClockReport, InkDraw, SafetyEvent, LiveState, LiveTranscript, LiveActivity, ErrorEvent, Point}`
  - `TaskUpdated.notes: Vec<String>` (accepts missing, string, or array of strings on wire)
  - `TaskUpdated::task_id_string(&self) -> String` (handles int or string `task_id`)
- `safety::{PointerTolerance, UserEvent, UserEventKind, ConfirmPolicy}`
  - `PointerTolerance`: `Sensitive | Standard | Assistive`
  - `UserEventKind`: `KeyDown { escape: bool } | KeyUp | FlagsChanged | MouseDown | MouseUp | MouseMove | MouseDrag | Scroll`
  - `UserEvent { kind, tag, t, x: Option<f64>, y: Option<f64> }` (plus `UserEvent::new(kind, tag, t)` and `.with_pos(x, y)`)
- `privacy::{CaptureScope, TargetBinding}`
- `lines::words(line: &str) -> String` (mirrors Swift `Step.words`, spec §3.3)
- `transport::validate_brain_url(url: &str) -> Result<std::net::SocketAddr, String>`
  (loopback `ws://` only; rejects empty, non-ws, `wss://`, bad port, fragments, credentials,
  and non-loopback hosts with clear user-facing messages)

## `driver` module signatures

```rust
pub mod driver {
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    use crate::backend::Backends;
    use crate::privacy::{CaptureScope, TargetBinding};
    use crate::protocol::{
        ClockReport, CommandResult, ErrorEvent, InkDraw, LabelUpdated, LiveActivity, LiveState,
        LiveTranscript, Mode, Point, SafetyEvent, SessionCreated, TaskUpdated, WireCommand,
    };
    use crate::safety::{ConfirmPolicy, PointerTolerance, UserEvent};
    use crate::transport::Transport;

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
        /// When `true`, `confirm.request` is emitted as `DriverEvent::ConfirmRequest`
        /// and answered via `DriverHandle::confirm(id, approved)` (or timed out to `false`).
        /// When `false`, answered immediately from `confirm_policy`.
        /// Default: `true` for app sessions; `false` for headless `runner`.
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
        /// Emit `DriverEvent::VoiceOut` for incoming voice PCM frames. Default: `true`.
        pub speak_live: bool,
        /// WebSocket connect and `session.created` handshake timeout. Default: `5s`.
        pub connect_timeout: Duration,
    }

    impl DriverConfig {
        pub fn new(client_name: impl Into<String>) -> Self;
    }

    /// Runtime settings patch sent via `DriverHandle::set_settings`.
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

    /// Entry point for spawning a session driver thread.
    pub struct Driver;

    impl Driver {
        /// Validate `url` (loopback `ws://` only), connect on the driver thread,
        /// perform `session.create`, and start continuous capture + command pumping.
        pub fn spawn(
            cfg: DriverConfig,
            url: impl Into<String>,
            backends: Backends,
        ) -> Result<(DriverHandle, Receiver<DriverEvent>), String>;

        /// Spawn using a caller-supplied transport (e.g. `MemTransport` in tests).
        pub fn spawn_with_transport<T: Transport + Send + 'static>(
            cfg: DriverConfig,
            transport: T,
            backends: Backends,
        ) -> (DriverHandle, Receiver<DriverEvent>);
    }

    /// Thread-safe handle to control a running `Driver`. Cheap to clone.
    #[derive(Clone)]
    pub struct DriverHandle { /* ... */ }

    impl DriverHandle {
        /// Send `input.text.append` (also resumes input if previously stopped).
        pub fn send_text(&self, text: impl Into<String>) -> Result<(), String>;
        /// User stop (Esc-twice / Stop button): sets stopped, halts queue, NACKs with `escape`.
        pub fn stop(&self) -> Result<(), String>;
        /// Clear the stopped state and reset the kill switch.
        pub fn resume_input(&self) -> Result<(), String>;
        /// Toggle `speak_live` (voice-out emission) at runtime.
        pub fn set_speech(&self, speak_live: bool) -> Result<(), String>;
        /// Update runtime settings on the running driver.
        pub fn set_settings(&self, patch: DriverSettings) -> Result<(), String>;
        /// Stream a PCM16 24 kHz mono little-endian microphone chunk (media kind 2).
        pub fn audio_chunk(&self, pcm16_le: Vec<u8>, seq: u32) -> Result<(), String>;
        /// Signal end of push-to-talk audio (`input.audio.end` with optional rounded pointer).
        pub fn audio_end(&self, pointer: Option<Point>) -> Result<(), String>;
        /// Start Live mode (`live.start`; also resumes input).
        pub fn live_start(&self, provider: Option<String>) -> Result<(), String>;
        /// Stop Live mode (`live.stop`).
        pub fn live_stop(&self) -> Result<(), String>;
        /// Answer a pending `DriverEvent::ConfirmRequest`.
        pub fn confirm(&self, confirm_id: impl Into<String>, approved: bool) -> Result<(), String>;
        /// Feed an OS user input event into the arbiter (takeover + Esc twice + single Esc).
        pub fn user_input(&self, event: UserEvent) -> Result<(), String>;
        /// Update the known frontmost app (used for `client.state` and non-private `ax.query`).
        pub fn set_frontmost(
            &self,
            binding: Option<TargetBinding>,
            name: Option<String>,
        ) -> Result<(), String>;
        /// Update the known pointer location in global points.
        pub fn set_pointer(&self, pointer: Point) -> Result<(), String>;
        /// Send `task.activate`, `task.dismiss`, or `task.finish`.
        pub fn task_action(
            &self,
            action: TaskActionKind,
            task_id: impl Into<String>,
        ) -> Result<(), String>;
        /// Gracefully close the session and stop the driver thread.
        pub fn close(&self);
    }
}
```
