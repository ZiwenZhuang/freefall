#!/bin/sh
# Build a self-contained Debian (.deb) package for Freefall on Linux (X11).
#
# Bundles:
#   /usr/bin/freefall-app                 Desktop app (Rust release binary)
#   /usr/bin/freefall-linux               X11 CLI client (Rust release binary)
#   /usr/bin/freefall                     Python brain CLI wrapper
#   /usr/lib/freefall/brain-python        Launcher setting PYTHONPATH for /usr/bin/python3
#   /usr/lib/freefall/python/             freefall + pinned runtime Python dependencies
#   /usr/share/applications/freefall.desktop
#   /usr/share/icons/hicolor/256x256/apps/freefall.png
#   /usr/share/doc/freefall/{copyright,README.md}
#
# Usage:
#   scripts/package-linux-deb.sh [--skip-build] [--out-dir dist]
set -eu

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

SKIP_BUILD=0
OUT_DIR="$ROOT/dist"
PKG_REV="${FREEFALL_DEB_REV:-1}"

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-build) SKIP_BUILD=1 ;;
    --out-dir) shift; OUT_DIR="$1" ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done

step() { printf '\n==> %s\n' "$1"; }
note() { printf '    %s\n' "$1"; }
fail() { printf '\nerror: %s\n' "$1" >&2; exit 1; }

[ "$(uname -s)" = Linux ] || fail "this packaging script is for Linux."
command -v dpkg-deb >/dev/null 2>&1 || fail "dpkg-deb is required."
command -v /usr/bin/python3 >/dev/null 2>&1 || fail "/usr/bin/python3 is required."

ARCH="$(dpkg --print-architecture)"
PY_MM="$(/usr/bin/python3 -c 'import sys; print(f"{sys.version_info.major}.{sys.version_info.minor}")')"
PY_NEXT="$(/usr/bin/python3 -c 'import sys; print(f"{sys.version_info.major}.{sys.version_info.minor + 1}")')"
/usr/bin/python3 -c 'import sys; sys.exit(0 if sys.version_info >= (3, 11) else 1)' \
  || fail "/usr/bin/python3 must be 3.11 or newer (found $PY_MM)."

# ---------------------------------------------------------------- Rust release binaries
if [ "$SKIP_BUILD" = 0 ]; then
  step "Building release binaries (freefall-app, freefall-linux)"
  scripts/linux-cargo.sh build --locked --release --manifest-path "$ROOT/clients/Cargo.toml" \
    -p freefall-linux-app -p freefall-linux
fi

BIN="$ROOT/clients/target/release"
[ -x "$BIN/freefall-app" ] || fail "missing $BIN/freefall-app (run without --skip-build)"
[ -x "$BIN/freefall-linux" ] || fail "missing $BIN/freefall-linux (run without --skip-build)"

APP_VER="$("$BIN/freefall-app" --version | awk '{print $2}')"
[ -n "$APP_VER" ] || APP_VER="0.2.0"
PKG_VER="${APP_VER}-${PKG_REV}"

# ---------------------------------------------------------------- Staging tree
STAGE="$(mktemp -d)"
chmod 0755 "$STAGE"
trap 'rm -rf "$STAGE"' EXIT INT TERM

step "Staging package freefall_${PKG_VER}_${ARCH}"
mkdir -p \
  "$STAGE/DEBIAN" \
  "$STAGE/usr/bin" \
  "$STAGE/usr/lib/freefall/python" \
  "$STAGE/usr/share/applications" \
  "$STAGE/usr/share/icons/hicolor/256x256/apps" \
  "$STAGE/usr/share/doc/freefall"

install -m 0755 "$BIN/freefall-app" "$STAGE/usr/bin/freefall-app"
install -m 0755 "$BIN/freefall-linux" "$STAGE/usr/bin/freefall-linux"

"$BIN/freefall-app" --write-icon "$STAGE/usr/share/icons/hicolor/256x256/apps/freefall.png" --size 256
chmod 0644 "$STAGE/usr/share/icons/hicolor/256x256/apps/freefall.png"

install -m 0644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/freefall/copyright"
install -m 0644 "$ROOT/docs/linux/README.md" "$STAGE/usr/share/doc/freefall/README.md"

cat > "$STAGE/usr/share/applications/freefall.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Freefall
Comment=Talk, it clicks. Voice and screen agent.
Exec=/usr/bin/freefall-app
Icon=freefall
Terminal=false
Categories=Utility;Accessibility;
StartupNotify=false
EOF
chmod 0644 "$STAGE/usr/share/applications/freefall.desktop"

cat > "$STAGE/usr/lib/freefall/brain-python" <<'EOF'
#!/bin/sh
export PYTHONPATH="/usr/lib/freefall/python${PYTHONPATH:+:$PYTHONPATH}"
exec /usr/bin/python3 "$@"
EOF
chmod 0755 "$STAGE/usr/lib/freefall/brain-python"

cat > "$STAGE/usr/bin/freefall" <<'EOF'
#!/bin/sh
exec /usr/lib/freefall/brain-python -m freefall.cli "$@"
EOF
chmod 0755 "$STAGE/usr/bin/freefall"

# ---------------------------------------------------------------- Python brain bundle (for /usr/bin/python3)
step "Bundling Python brain for /usr/bin/python3 ($PY_MM)"
UV="$(command -v uv || true)"
if [ -n "$UV" ]; then
  "$UV" pip install --quiet \
    --python /usr/bin/python3 \
    --target "$STAGE/usr/lib/freefall/python" \
    "$ROOT"
else
  /usr/bin/python3 -m pip install --quiet --disable-pip-version-check \
    --target "$STAGE/usr/lib/freefall/python" \
    "$ROOT"
fi

# Drop __pycache__, uv lockfile, and normalize permissions for a clean package.
rm -f "$STAGE/usr/lib/freefall/python/.lock"
find "$STAGE/usr/lib/freefall/python" -type d -name '__pycache__' -exec rm -rf {} +
find "$STAGE/usr/lib/freefall/python" -type f -name '*.pyc' -delete
find "$STAGE/usr" -type d -exec chmod 0755 {} +
chmod -R go-w "$STAGE/usr"

# Smoke-test the bundled brain against /usr/bin/python3.
PYTHONPATH="$STAGE/usr/lib/freefall/python" /usr/bin/python3 -m freefall.cli --version >/dev/null \
  || fail "bundled brain failed to import under /usr/bin/python3"
note "bundled brain verified under /usr/bin/python3 ($PY_MM)"

# ---------------------------------------------------------------- DEBIAN/control
INSTALLED_KB="$(du -sk "$STAGE/usr" | awk '{print $1}')"
cat > "$STAGE/DEBIAN/control" <<EOF
Package: freefall
Version: ${PKG_VER}
Section: utils
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_KB}
Maintainer: Freefall Contributors <leozhuangzw@outlook.com>
Homepage: https://github.com/ZiwenZhuang/freefall
Depends: libc6, libgcc-s1, libx11-6, libxcb1, libxkbcommon0, libgl1 | libegl1, python3 (>= ${PY_MM}), python3 (<< ${PY_NEXT})
Recommends: pipewire-bin, speech-dispatcher, gnome-keyring | kwalletmanager
Description: Open-source, model-agnostic voice and screen agent (Linux X11 preview)
 Freefall desktop app (freefall-app), X11 client (freefall-linux), and local
 Python brain bundled for Ubuntu/Debian X11 desktops.
 .
 Current milestone is dry-run preview: screen capture, Private mode, AT-SPI
 accessibility reading, push-to-talk, spoken replies, and the on-screen
 companion overlay work end to end; real mouse/keyboard input is not posted yet.
EOF
chmod 0644 "$STAGE/DEBIAN/control"

# ---------------------------------------------------------------- Build .deb
mkdir -p "$OUT_DIR"
DEB_PATH="$OUT_DIR/freefall_${PKG_VER}_${ARCH}.deb"
step "Building $DEB_PATH"
dpkg-deb --root-owner-group --build "$STAGE" "$DEB_PATH"
note "built $(ls -lh "$DEB_PATH" | awk '{print $5, $9}')"
dpkg-deb --info "$DEB_PATH" | sed 's/^/    /'
