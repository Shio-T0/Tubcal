#!/usr/bin/env bash
#
# Build Tubcal's desktop app for Linux the way its AppImage needs it: the app and
# its libmpv, in a container with glibc 2.28 (manylinux_2_28: AlmaLinux 8, GCC 14),
# so both run on any distro from about 2019 on. Needs Docker (Podman's `docker`
# works too).
#
#   desktop/linux/build.sh
#       → desktop/target/linux/tubcal-desktop     the app
#         desktop/target/linux/mpv/libmpv.so.2    its mpv (linux/libmpv.sh)
#
# libmpv is built once (about 15 minutes) and kept until linux/libmpv.sh changes;
# Rust and the crates are kept in desktop/target/linux too. Then:
#   python desktop/bundle.py stage --exe desktop/target/linux/tubcal-desktop \
#       --mpv desktop/target/linux/mpv --web frontend/dist --out BUILD/stage
# The release workflow (.github/workflows/desktop.yml) does the same, then packs the
# AppImage with Velopack.
set -euo pipefail

IMAGE=quay.io/pypa/manylinux_2_28_x86_64@sha256:a68affc83eb85ea2d53c3ae9a72166148da53633b0a0e78b09b4ada08d958f5e

if [ "${1:-}" != --inside ]; then
  ROOT=$(cd "$(dirname "$0")/../.." && pwd)
  # made here, so desktop/target stays the user's (the container runs as root)
  mkdir -p "$ROOT/desktop/target/linux"
  exec docker run --rm -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" -v "$ROOT:/src" -w /src \
    "$IMAGE" bash desktop/linux/build.sh --inside
fi

# ── in the container, as root ──
OUT=/src/desktop/target/linux
mkdir -p "$OUT"
# what's written here belongs to whoever ran the build
trap 'chown -R "${HOST_UID:-0}:${HOST_GID:-0}" "$OUT"' EXIT
say() { echo "build: $*" >&2; }

stamp=$(sha256sum desktop/linux/libmpv.sh | cut -c1-64)
if [ ! -f "$OUT/mpv/libmpv.so.2" ] || [ "$(cat "$OUT/mpv/.built-from" 2>/dev/null)" != "$stamp" ]; then
  LIBMPV_WORK=$OUT/mpv-work bash desktop/linux/libmpv.sh "$OUT/mpv"
  echo "$stamp" >"$OUT/mpv/.built-from"
  rm -rf "$OUT/mpv-work"
else
  say "libmpv: $(cat "$OUT/mpv/VERSIONS")"
fi

say "the app's build tools"
dnf install -y -q --setopt=install_weak_deps=False fontconfig-devel >/dev/null
export RUSTUP_HOME=$OUT/rustup CARGO_HOME=$OUT/cargo
if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
  curl -sSf --proto '=https' --tlsv1.2 https://sh.rustup.rs |
    sh -s -- -y -q --no-modify-path --profile minimal --default-toolchain stable
fi
export PATH=$CARGO_HOME/bin:$PATH
rustup -q update stable >/dev/null 2>&1 || true

say "the app ($(cargo --version))"
cd desktop
CARGO_TARGET_DIR=$OUT/target TUBCAL_MPV_LIB_DIR=$OUT/mpv CARGO_TERM_COLOR=never \
  cargo build --release --locked --quiet
cp "$OUT/target/release/tubcal-desktop" "$OUT/tubcal-desktop"
strip "$OUT/tubcal-desktop"
say "$OUT/tubcal-desktop: $(du -h "$OUT/tubcal-desktop" | cut -f1), glibc $(objdump -T "$OUT/tubcal-desktop" |
  grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
