# Freefall for Linux (X11 preview)

Freefall's Linux desktop app (`freefall-app`) and X11 client (`freefall-linux`) replicate the macOS app's UI, protocol, safety rules, and overlay companion in Rust.

**Current milestone: dry-run preview.** Screen capture, Private mode (one-app capture), AT-SPI accessibility reading, global `Ctrl+Space` push-to-talk, `Esc` twice stop / user takeover detection, spoken replies, the on-screen companion overlay, and every UI screen work end to end. Nothing posts real mouse or keyboard input yet: Background and Drive modes are visible in the UI, and the Linux input backend refuses them with a clear message until the next milestone.

## Requirements

- **X11 session** (Wayland ScreenCast / RemoteDesktop portals are future work; on GNOME, log in with *GNOME on Xorg* / *Ubuntu on Xorg*).
- **Build tools:** stable Rust (`rustup`) and Python 3.11+ (or `uv`). No `-dev` system packages and no `sudo` are required.
- **Runtime:** an SNI system tray host (KDE, XFCE, or GNOME with the AppIndicator extension), PipeWire CLI tools (`pw-record`, `pw-play`) for voice, `spd-say` (speech-dispatcher) for spoken replies, and a Secret Service keyring (`org.freedesktop.secrets`, e.g. GNOME Keyring or KWallet) for API keys.

## Quick start

```bash
make linux-app       # install Python brain (.venv), build freefall-app + freefall-linux, add menu entry
make linux-deb       # build a self-contained Debian package in dist/freefall_*.deb
make linux-doctor    # check X11, AT-SPI, PipeWire, speech, keyring and brain, with plain-words fixes
make linux-run       # launch freefall-app (it starts its own local brain)
```

Or run a quick terminal dry run on your real screen with the offline scripted demo model (no key, nothing leaves your computer, nothing is clicked):

```bash
make linux-demo
```

## Testing and screenshots

```bash
make test-brain      # Python brain tests
make test-clients    # Rust workspace tests (core, windows, linux, linux-app) + real-brain E2E
make test-linux      # freefall-linux unit tests
make test-linux-app  # freefall-linux-app unit tests
make linux-shots     # render every screen (light & dark) to docs/linux/shots/
```

To also run the live X11 + AT-SPI integration tests on a running X11 desktop:

```bash
scripts/linux-cargo.sh test --locked --manifest-path clients/Cargo.toml -p freefall-linux --test live_x11 -- --ignored --nocapture
```

## Troubleshooting

- **Accessibility elements missing:** run `make linux-doctor`. On GNOME, enable toolkit accessibility so GTK/Electron apps export their accessibility trees:
  ```bash
  gsettings set org.gnome.desktop.interface toolkit-accessibility true
  ```
  Then restart the target apps.
- **Wayland session:** `freefall-linux` currently supports X11 only and explains this if `$XDG_SESSION_TYPE` is `wayland`. Switch to an Xorg session to use real capture.
- **No tray icon on GNOME:** install/enable the AppIndicator/KStatusNotifierItem GNOME Shell extension so SNI tray icons appear in the top bar.

## Architecture and contracts

- [PLAN.md](PLAN.md) — port plan, macOS-to-Linux mapping, and milestone scope.
- [macos-app-spec.md](macos-app-spec.md) — UI copy, colours, layout, and behaviour specification.
- [driver-api.md](driver-api.md) — `freefall-client-core::driver` threaded session API.
- [backends-api.md](backends-api.md) — `freefall-linux` X11 / AT-SPI / input-tap / hotkey / doctor API.
