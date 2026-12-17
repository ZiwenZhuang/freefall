#!/bin/sh
# Render every Freefall screen with sample data, light and dark, to docs/linux/shots/
# (no brain, no microphone, nothing captured). Compare with assets/freefall-app-*.png.
set -eu
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
OUT="${1:-docs/linux/shots}"
mkdir -p "$OUT"
scripts/linux-cargo.sh build --quiet --locked --release --manifest-path clients/Cargo.toml -p freefall-linux-app
APP=clients/target/release/freefall-app
for shot in popover onboarding onboarding-model onboarding-try onboarding-instant onboarding-share onboarding-sayhi settings history disclosure; do
  for theme in light dark; do
    "$APP" --shot "$shot" --theme "$theme" --out "$OUT/$shot-$theme.png"
    echo "$OUT/$shot-$theme.png"
  done
done
