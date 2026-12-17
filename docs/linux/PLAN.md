# Freefall for Linux: port plan

Goal: replicate the macOS app (UI, design, usage logic, test harness) on Linux,
following the Rust client path in `clients/MONOREPO.md`. First milestone stops at
**dry run**: capture, accessibility, planning, overlay and every UI flow work;
nothing posts real input. Background and Drive modes are visible in the UI but the
Linux input backend refuses them with a clear message until the next milestone.

Source of truth for UI copy, colours and behaviour: [macos-app-spec.md](macos-app-spec.md).

## Target platform

- X11 first (the Wayland ScreenCast/RemoteDesktop portals are future work).
- Build with stable Rust, no `-dev` system packages, no sudo: pure-Rust X11 (x11rb),
  D-Bus (zbus), JPEG (jpeg-encoder), UI (eframe/egui + glow), tray (ksni, SNI).
- Run time: libX11/libxcb, libGL/EGL, libxkbcommon, an SNI host (GNOME with the
  AppIndicator extension, KDE, XFCE...), PipeWire tools (`pw-record`, `pw-play`)
  for audio, `spd-say` for spoken replies, the Secret Service for keys.

## macOS → Linux mapping

| macOS | Linux |
|---|---|
| NSStatusItem + popover | SNI tray icon (ksni) + undecorated always-on-top popover window |
| SwiftUI windows | eframe viewports (onboarding, settings, history, disclosure) |
| Overlay NSPanel (click-through) | transparent, undecorated, always-on-top, mouse-passthrough egui viewport |
| ScreenCaptureKit | X11 root/composite capture (`freefall-linux`) |
| AXUIElement | AT-SPI over D-Bus |
| CGEvent tap (Esc twice, takeover) | XInput2 raw events on the root window |
| Carbon hotkey ⌃Space | X11 `XGrabKey` on the root window (press/release) |
| Keychain | Secret Service (org.freedesktop.secrets) over D-Bus |
| AVAudioEngine mic / player | `pw-record` / `pw-play` subprocesses, PCM16 24 kHz mono |
| AVSpeechSynthesizer | `spd-say` (speech-dispatcher) |
| UserDefaults, Application Support | `$XDG_CONFIG_HOME/freefall/settings.json`, `$XDG_DATA_HOME/freefall/` |
| System Settings privacy panes | doctor-style checks with plain-words fixes (gsettings a11y, etc.) |
| `Freefall.app` bundle | `freefall-app` binary + `.desktop` file + icon in `~/.local` |

## Ownership (one owner per directory)

| Part | Path | Owner |
|---|---|---|
| X11 capture, windows, displays, AT-SPI, input tap (Esc twice, takeover, hotkey grab), dry-run input, doctor/probe | `clients/linux/` | backends agent |
| Protocol parity with the Swift client, async session driver with an event channel | `clients/core/` | core agent |
| Desktop app: tray, popover, onboarding, settings, history, disclosure, overlay companion, brain launch, keys, audio, speech, `--shot` | `clients/linux-app/` | app agent |
| Makefile targets, install script, CI, README, docs | repo root, `scripts/`, `.github/`, `docs/linux/` | coordinator |

Shared files: `clients/Cargo.toml` / `Cargo.lock` — add a dependency only pinned
exactly (`=x.y.z`) with a one-line reason, and tell the coordinator.
Nobody commits or pushes except the coordinator.

## Contracts

- `freefall-client-core::driver` (core agent): an OS-neutral session driver that
  owns the transport and backends on its own thread, accepts `DriverCommand`s
  (send text, stop, resume, set mode/scope/speech, audio chunk, audio end,
  live start/stop, confirm answer, user input events, close) and emits
  `DriverEvent`s (connected, disconnected, label, task updated with notes,
  command done with outcome, clock report, say, ink draw, confirm request,
  live state/transcript, voice-out PCM, safety block, error, log). The app only
  talks to this API. Additive changes to `backend.rs` traits are fine; breaking
  changes must be agreed with the backends agent.
- `freefall-linux` (backends agent): `real_backends()`, plus helpers the app
  needs: register own windows/pid (excluded from capture unless "Let the model
  see Freefall"), shareable apps list, frontmost app, input tap events, hotkey
  grab.

## Verification

- `make test-linux`, `make test-clients`, `make test-linux-app` green.
- `make linux-doctor` explains what is missing.
- End to end on the live X11 desktop: brain with `fake:demo`, app connects, the
  onboarding dry run completes, the overlay shows planned points, History records
  the task, nothing is clicked.
- `freefall-app --shot <screen>` renders each screen for visual comparison with the
  macOS screenshots in `assets/`.
