#!/bin/sh
# cargo, also when rustup has no default toolchain (then the newest installed one).
set -eu
if ! cargo --version >/dev/null 2>&1 && command -v rustup >/dev/null 2>&1; then
  RUSTUP_TOOLCHAIN="$(rustup toolchain list | sed 's/ .*//' | sort -V | tail -1)"
  export RUSTUP_TOOLCHAIN
fi
exec cargo "$@"
