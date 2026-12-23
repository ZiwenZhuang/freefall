# Freefall: one-word entry points. Everything stays inside this folder (.venv, app/build).
PY := .venv/bin/python
CLI := $(PY) -m freefall.cli

.PHONY: app app-debug brain-only open brain doctor demo test test-python test-swift clean help

help:
	@echo "make app         Python brain + Freefall.app in one go (scripts/install.sh)"
	@echo "make app-debug   same, with a faster debug build of the app"
	@echo "make open        open app/build/Freefall.app"
	@echo "make doctor      check permissions, keys and models, with fixes in plain words"
	@echo "make demo        safe dry run in the terminal with the scripted demo model (no key)"
	@echo "make brain       run the brain on ws://127.0.0.1:8765 (the app starts one by itself)"
	@echo "make test        Python tests and Swift tests"
	@echo "make test-all    brain, macOS, Windows and Linux clients, protocol (clients/MONOREPO.md)"
	@echo "make clean       remove .venv and build output"
	@echo ""
	@echo "Linux (X11, docs/linux/README.md):"
	@echo "make linux-app       Python brain + freefall-app + menu entry (scripts/install-linux.sh)"
	@echo "make linux-deb       build a Debian (.deb) package in dist/ (scripts/package-linux-deb.sh)"
	@echo "make linux-run       start freefall-app (it starts its brain by itself)"
	@echo "make linux-doctor    display, accessibility, audio, keyring and brain checks, with fixes"
	@echo "make linux-demo      dry run of the Linux client on your real screen with the demo model"
	@echo "make linux-shots     render every app screen, light and dark, to docs/linux/shots"
	@echo "make test-linux-app  the desktop app's tests"

app:
	scripts/install.sh

app-debug:
	scripts/install.sh --debug

brain-only:
	scripts/install.sh --brain

open:
	open app/build/Freefall.app

UNAME := $(shell uname -s)
INSTALL := $(if $(filter Linux,$(UNAME)),scripts/install-linux.sh,scripts/install.sh)

$(PY):
	$(INSTALL) --brain

brain: $(PY)
	$(CLI) serve

doctor: $(PY)
	$(CLI) doctor

demo: $(PY)
	$(CLI) run --provider fake:demo --decider local --text "show me a dry run"

test: test-python test-swift

test-python: $(PY)
	$(PY) -m pip install --quiet --disable-pip-version-check -e '.[dev]' 2>/dev/null || uv pip install --quiet --python $(PY) -e '.[dev]'
	$(PY) -m pytest -p no:cacheprovider

test-swift:
	app/scripts/test.sh

clean:
	rm -rf .venv app/build app/.build

# ---------------------------------------------------------------- monorepo parts (clients/MONOREPO.md)
# These targets never write the installed app's brain path: `make venv` builds
# .venv for tests only.
CLIENTS := clients/Cargo.toml

.PHONY: venv test-all test-brain test-protocol test-clients test-windows test-linux test-macos build-clients

venv:
	@if [ ! -x $(PY) ]; then if command -v uv >/dev/null 2>&1; then uv venv --quiet --python ">=3.11" .venv; else python3 -m venv .venv; fi; fi
	@if command -v uv >/dev/null 2>&1; then uv pip install --quiet --python $(PY) -e '.[dev]'; else $(PY) -m pip install --quiet --disable-pip-version-check -e '.[dev]'; fi

test-all: test-brain test-macos test-clients

test-brain: venv
	$(PY) -m pytest -p no:cacheprovider

CARGO := $(if $(filter Linux,$(UNAME)),scripts/linux-cargo.sh,cargo)

test-protocol: venv
	$(PY) -m pytest -p no:cacheprovider tests/test_protocol_spec.py
	app/scripts/test.sh --filter ProtocolSpecTests
	$(CARGO) test --locked --manifest-path $(CLIENTS) -p freefall-client-core --test spec

test-clients: venv
	FREEFALL_PYTHON=$(abspath $(PY)) $(CARGO) test --locked --manifest-path $(CLIENTS)

test-windows:
	$(CARGO) test --locked --manifest-path $(CLIENTS) -p freefall-windows

test-linux:
	$(CARGO) test --locked --manifest-path $(CLIENTS) -p freefall-linux

test-macos:
	app/scripts/test.sh

build-clients:
	$(CARGO) build --locked --release --manifest-path $(CLIENTS)


# ---------------------------------------------------------------- Linux desktop (docs/linux/README.md)
# Dry run only for now: the Linux input backend plans and shows actions and posts nothing.
CARGO_LINUX := scripts/linux-cargo.sh
LINUX_BIN := clients/target/release

.PHONY: linux-app linux-app-debug linux-deb linux-run linux-doctor linux-demo linux-shots test-linux-app

linux-app:
	scripts/install-linux.sh

linux-app-debug:
	scripts/install-linux.sh --debug

linux-deb:
	scripts/package-linux-deb.sh

linux-run:
	@test -x $(LINUX_BIN)/freefall-app || scripts/install-linux.sh
	$(LINUX_BIN)/freefall-app

linux-doctor: venv
	$(CARGO_LINUX) run --quiet --locked --manifest-path $(CLIENTS) -p freefall-linux -- doctor

linux-demo: venv
	scripts/linux-demo.sh

linux-shots:
	scripts/linux-shots.sh

test-linux-app:
	$(CARGO_LINUX) test --locked --manifest-path $(CLIENTS) -p freefall-linux-app
