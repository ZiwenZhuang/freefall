#!/bin/sh
# From a fresh clone to a working Freefall on Linux (X11) in one command.
#
#   scripts/install-linux.sh            Python brain in .venv + freefall-app (release build) + menu entry
#   scripts/install-linux.sh --debug    faster debug build of the app
#   scripts/install-linux.sh --brain    only the Python brain (no Rust build)
#   scripts/install-linux.sh --open     start Freefall when done
#
# Needs Linux with an X11 session, Rust (rustup) and Python 3.11+ (or uv,
# which fetches Python for you). No sudo, no -dev packages. Installs pinned
# dependencies only, into .venv and clients/target inside this folder. Writes
# two small files: ~/.local/share/freefall/brain.json (where the brain lives)
# and ~/.local/share/applications/freefall.desktop (the menu entry), plus the
# icon. Nothing is installed system-wide and no key is asked for here.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

PROFILE=release
APP_BUILD=1
OPEN=0
for arg in "$@"; do
  case "$arg" in
    --debug) PROFILE=debug ;;
    --brain) APP_BUILD=0 ;;
    --open) OPEN=1 ;;
    -h|--help) sed -n '2,14p' "$0"; exit 0 ;;
    *) echo "unknown option: $arg (see --help)"; exit 2 ;;
  esac
done

step() { printf '\n==> %s\n' "$1"; }
note() { printf '    %s\n' "$1"; }
fail() { printf '\nerror: %s\n' "$1" >&2; exit 1; }
START=$(date +%s)

[ "$(uname -s)" = Linux ] || fail "this installer is for Linux. On macOS run scripts/install.sh."
case "${XDG_SESSION_TYPE:-}" in
  wayland) note "warning: this is a Wayland session. The Linux client captures X11 only for now; log in with \"Ubuntu on Xorg\" (or your desktop's X11 session) to use it." ;;
esac

# ---------------------------------------------------------------- Python brain
step "Python brain (.venv)"
VENV="$ROOT/.venv"
UV="$(command -v uv || true)"
pick_python() {
  for name in python3.13 python3.12 python3.11 python3; do
    p="$(command -v "$name" || true)"
    [ -n "$p" ] || continue
    if "$p" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)' 2>/dev/null; then
      echo "$p"; return 0
    fi
  done
  return 1
}
if [ ! -x "$VENV/bin/python" ] || ! "$VENV/bin/python" -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)' 2>/dev/null; then
  rm -rf "$VENV"
  if [ -n "$UV" ]; then
    "$UV" venv --quiet --python ">=3.11" "$VENV"
  else
    PY="$(pick_python)" || fail "Python 3.11 or newer is missing. Install uv (https://docs.astral.sh/uv/) or python3 from your distribution."
    "$PY" -m venv "$VENV" || fail "could not create a virtual environment. On Debian or Ubuntu: install python3-venv, or install uv."
  fi
fi
note "$("$VENV/bin/python" --version) at $VENV"
if [ -n "$UV" ]; then
  "$UV" pip install --quiet --python "$VENV/bin/python" -e "$ROOT"
else
  "$VENV/bin/python" -m pip install --quiet --disable-pip-version-check -e "$ROOT"
fi
"$VENV/bin/python" -m freefall.cli --version >/dev/null || fail "the brain did not import; see the pip output above"
note "brain installed (pinned dependencies)"

# Tell the app where its brain is. Paths only, never keys.
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
SUPPORT="$DATA/freefall"
mkdir -p "$SUPPORT"
"$VENV/bin/python" -c 'import json, sys; json.dump({"python": sys.argv[1], "root": sys.argv[2]}, open(sys.argv[3], "w"), indent=2)' \
  "$VENV/bin/python" "$ROOT" "$SUPPORT/brain.json"
note "recorded in $SUPPORT/brain.json"

# ---------------------------------------------------------------- Rust app
if [ "$APP_BUILD" = 1 ]; then
  step "freefall-app and freefall-linux (Rust, $PROFILE)"
  command -v cargo >/dev/null 2>&1 || fail "Rust is missing. Install it with rustup: https://rustup.rs"
  # rustup without a default toolchain: use the newest installed one.
  if ! cargo --version >/dev/null 2>&1 && command -v rustup >/dev/null 2>&1; then
    TC="$(rustup toolchain list | sed 's/ .*//' | sort -V | tail -1)"
    [ -n "$TC" ] || fail "rustup has no toolchain. Run: rustup default stable"
    RUSTUP_TOOLCHAIN="$TC"; export RUSTUP_TOOLCHAIN
    note "using toolchain $TC (no rustup default set)"
  fi
  FLAGS="--locked --manifest-path $ROOT/clients/Cargo.toml -p freefall-linux-app -p freefall-linux"
  [ "$PROFILE" = release ] && FLAGS="$FLAGS --release"
  # shellcheck disable=SC2086
  cargo build $FLAGS
  BIN="$ROOT/clients/target/$PROFILE"
  [ -x "$BIN/freefall-app" ] || fail "the build did not produce $BIN/freefall-app"
  note "built $BIN/freefall-app"

  step "Menu entry"
  ICONS="$DATA/icons/hicolor/256x256/apps"
  mkdir -p "$ICONS" "$DATA/applications"
  "$BIN/freefall-app" --write-icon "$ICONS/freefall.png" --size 256 || note "could not draw the icon; the menu entry uses a generic one"
  cat > "$DATA/applications/freefall.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Freefall
Comment=Talk, it clicks. Voice and screen agent.
Exec=$BIN/freefall-app
Icon=freefall
Terminal=false
Categories=Utility;Accessibility;
StartupNotify=false
EOF
  note "wrote $DATA/applications/freefall.desktop"
fi

# ---------------------------------------------------------------- done
END=$(date +%s)
step "Ready in $((END - START)) s"
if [ "$APP_BUILD" = 1 ]; then
  note "freefall-app                    or Freefall in your app menu; it starts its brain by itself"
  note "make linux-doctor               what is missing, and how to fix it, in plain words"
fi
note "make brain                      run the brain by hand (for the CLI or another client)"
if [ "$OPEN" = 1 ] && [ "$APP_BUILD" = 1 ]; then
  nohup "$ROOT/clients/target/$PROFILE/freefall-app" >/dev/null 2>&1 &
fi
