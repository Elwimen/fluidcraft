# FluidCraft convenience targets. Cargo does the real work; see AGENTS.md.

CARGO ?= cargo
# Rust Trunk; another program called `trunk` may come first on PATH.
TRUNK ?= $(HOME)/.cargo/bin/trunk
WEB_DIR := apps/fluidcraft-web

.PHONY: help build release run cli test fmt fmt-check clippy clippy-web check \
        web web-serve appimage appimage-compat clean clean-web

help:
	@echo "Targets:"
	@echo "  build            debug build of the workspace"
	@echo "  release          release build of the workspace"
	@echo "  run              run the desktop app"
	@echo "  cli ARGS=...     run the command line tool"
	@echo "  test             cargo test --workspace"
	@echo "  fmt / fmt-check  format / check formatting"
	@echo "  clippy           clippy, native targets"
	@echo "  clippy-web       clippy for wasm32-unknown-unknown"
	@echo "  check            all checks required before a commit"
	@echo "  web              release web build into dist/web"
	@echo "  web-serve        trunk serve for local development"
	@echo "  appimage         build the AppImage into dist/"
	@echo "  appimage-compat  AppImage from the Ubuntu 22.04 compat build"
	@echo "  clean            cargo clean and remove dist/web"
	@echo "  clean-web        remove dist/web only"

build:
	$(CARGO) build --workspace

release:
	$(CARGO) build --workspace --release

run:
	$(CARGO) run -p fluidcraft

cli:
	$(CARGO) run -p fluidcraft-cli -- $(ARGS)

test:
	$(CARGO) test --workspace

fmt:
	$(CARGO) fmt --all

fmt-check:
	$(CARGO) fmt --all -- --check

clippy:
	$(CARGO) clippy --workspace --all-targets -- -D warnings

clippy-web:
	$(CARGO) clippy -p fluidcraft-web --target wasm32-unknown-unknown -- -D warnings

check: fmt-check clippy test clippy-web

web:
	cd $(WEB_DIR) && $(TRUNK) build --release

web-serve:
	cd $(WEB_DIR) && $(TRUNK) serve

appimage:
	packaging/linux/appimage.sh

appimage-compat:
	packaging/linux/build-compat.sh
	packaging/linux/appimage.sh --compat

# Released AppImages in dist/ are kept on purpose.
clean: clean-web
	$(CARGO) clean

clean-web:
	rm -rf dist/web
