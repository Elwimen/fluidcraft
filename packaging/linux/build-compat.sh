#!/bin/sh
# Build the release binaries inside Ubuntu 22.04 (glibc 2.35), so the AppImage runs on
# distributions back to that age, not only on the build host's. Writes target/compat/.
#
# Usage: packaging/linux/build-compat.sh        (then: packaging/linux/appimage.sh --compat)
# Needs: docker or podman. The source is mounted read-only; the build, the cargo cache and the
# Rust toolchain stay in named volumes; the two binaries are handed back owned by you.
set -eu

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
ENGINE="${CONTAINER_ENGINE:-$(command -v docker || command -v podman)}"
OUT="$ROOT/target/compat"
mkdir -p "$OUT"

"$ENGINE" run --rm \
  -v "$ROOT:/src:ro" \
  -v "$OUT:/out" \
  -v fluidcraft-compat-cargo:/root/.cargo \
  -v fluidcraft-compat-rustup:/root/.rustup \
  -v fluidcraft-compat-target:/build \
  -e CARGO_TARGET_DIR=/build \
  -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" \
  -w /src \
  ubuntu:22.04 sh -euc '
    export DEBIAN_FRONTEND=noninteractive PATH="/root/.cargo/bin:$PATH"
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends \
      ca-certificates curl git build-essential pkg-config libssl-dev libdbus-1-dev >/dev/null
    if ! command -v cargo >/dev/null || ! rustup default >/dev/null 2>&1; then
      curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
    fi
    rustup update stable >/dev/null
    cargo build --release --locked -p fluidcraft -p fluidcraft-cli
    install -m 755 /build/release/fluidcraft /build/release/fluidcraft-cli /out/
    chown "$HOST_UID:$HOST_GID" /out/fluidcraft /out/fluidcraft-cli
  '
echo "Built $OUT/fluidcraft and $OUT/fluidcraft-cli"
