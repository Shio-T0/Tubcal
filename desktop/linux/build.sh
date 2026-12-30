#!/usr/bin/env bash
#
# Build Tubcal for Linux the way a release needs it: the program, its modules and
# its libmpv, in a container with glibc 2.28 (manylinux_2_28: AlmaLinux 8, GCC 14),
# so they run on any distro from about 2019 on. Needs Docker (Podman's `docker`
# works too).
#
#   desktop/linux/build.sh
#       → desktop/target/linux/build/             the program, libtubcal_core.so,
#                                                 every module, Rust's libstd
#         desktop/target/linux/mpv/libmpv.so.2    mpv (linux/libmpv.sh)
#
# libmpv is built once (about 15 minutes) and kept until linux/libmpv.sh changes;
# Rust and the crates are kept in desktop/target/linux too. Then:
#   python desktop/bundle.py stage --build desktop/target/linux/build \
#       --std desktop/target/linux/build --mpv desktop/target/linux/mpv --out BUILD/stage
# The release workflow (.github/workflows/desktop.yml) does the same, then packs the
# AppImage with Velopack.
set -euo pipefail

IMAGE=quay.io/pypa/manylinux_2_28_x86_64@sha256:a68affc83eb85ea2d53c3ae9a72166148da53633b0a0e78b09b4ada08d958f5e

if [ "${1:-}" != --inside ]; then
  ROOT=$(cd "$(dirname "$0")/../.." && pwd)
  # made here, so desktop/target stays the user's (the container runs as root)
  mkdir -p "$ROOT/desktop/target/linux" "$ROOT/desktop/target/bundle-cache"
  exec docker run --rm -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" -v "$ROOT:/src" -w /src \
    "$IMAGE" bash desktop/linux/build.sh --inside
fi

# ── in the container, as root ──
OUT=/src/desktop/target/linux
mkdir -p "$OUT"
# what's written here belongs to whoever ran the build
trap 'chown -R "${HOST_UID:-0}:${HOST_GID:-0}" "$OUT" /src/desktop/target/bundle-cache' EXIT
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
# clang and glib for Calls: WebRTC's own build expects clang's C++
dnf install -y -q --setopt=install_weak_deps=False fontconfig-devel alsa-lib-devel clang glib2-devel >/dev/null
export RUSTUP_HOME=$OUT/rustup CARGO_HOME=$OUT/cargo
if [ ! -x "$CARGO_HOME/bin/cargo" ]; then
  curl -sSf --proto '=https' --tlsv1.2 https://sh.rustup.rs |
    sh -s -- -y -q --no-modify-path --profile minimal --default-toolchain stable
fi
export PATH=$CARGO_HOME/bin:$PATH
rustup -q update stable >/dev/null 2>&1 || true

say "Tubcal ($(cargo --version))"
cd desktop
export LK_CUSTOM_WEBRTC=$OUT/webrtc
python3 bundle.py webrtc "$LK_CUSTOM_WEBRTC"
# the whole workspace at once: the modules fit only the core they were built with
CARGO_TARGET_DIR=$OUT/target CARGO_TERM_COLOR=never cargo build --release --locked --quiet
rm -rf "$OUT/build"
mkdir "$OUT/build"
cp "$OUT/target/release/tubcal-desktop" "$OUT"/target/release/libtubcal_*.so \
  "$(rustc --print target-libdir)"/libstd-*.so "$OUT/build/"
say "$(cd "$OUT/build" && ls | tr '\n' ' ')"
