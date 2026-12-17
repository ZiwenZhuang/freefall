#!/bin/sh
# Dry run of the Linux client on your real screen with the scripted demo model:
# starts a loopback brain, sends one request, prints the planned steps, stops the
# brain. Captures your screen locally; sends nothing off this computer; clicks nothing.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
PORT="${FREEFALL_DEMO_PORT:-8799}"
.venv/bin/python -m freefall.cli serve --provider fake:demo --decider local --port "$PORT" >/tmp/freefall-linux-demo-brain.log 2>&1 &
BRAIN=$!
trap 'kill $BRAIN 2>/dev/null || true' EXIT INT TERM
i=0
until grep -q "listening" /tmp/freefall-linux-demo-brain.log 2>/dev/null; do
  i=$((i + 1)); [ $i -lt 100 ] || { cat /tmp/freefall-linux-demo-brain.log; exit 1; }
  sleep 0.1
done
scripts/linux-cargo.sh run --quiet --locked --manifest-path clients/Cargo.toml -p freefall-linux -- \
  --brain "ws://127.0.0.1:$PORT/v1/session" --text "${1:-show me a dry run}"
