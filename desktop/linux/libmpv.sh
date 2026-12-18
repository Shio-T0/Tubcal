#!/usr/bin/env bash
#
# libmpv for Tubcal's Linux AppImage: one libmpv.so.2 that runs on any distro from
# glibc 2.28 on (Ubuntu 20.04, Debian 10, RHEL 8 and newer).
#
#   desktop/linux/libmpv.sh OUT_DIR       (as root, in quay.io/pypa/manylinux_2_28_x86_64)
#
# desktop/linux/build.sh runs it in that container. FFmpeg, dav1d, mbedtls, libass
# and libplacebo are built here and linked into libmpv.so.2, so the only libraries
# it wants from the computer are ones every desktop has: glibc, libstdc++, zlib,
# ALSA, PulseAudio's client library (PipeWire provides it too), FreeType, FriBidi,
# HarfBuzz and fontconfig. OpenGL comes from the app's window (mpv's render API).
# No hardware decoding: YouTube's H.264 up to 1080p and the anime streams decode
# easily on any processor.
#
# Every source is pinned by SHA-256 (libplacebo, which needs its git submodules, by
# commit). To move to a newer one, change its version and hash below.
set -euo pipefail

OUT=$(realpath -m "${1:?usage: libmpv.sh OUT_DIR}")
WORK=${LIBMPV_WORK:-/tmp/libmpv-build}
PREFIX=$WORK/prefix
JOBS=$(nproc)

FFMPEG=(9.1 https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz
  1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433)
MBEDTLS=(3.6.8 https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.8/mbedtls-3.6.8.tar.bz2
  bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b)
DAV1D=(1.5.5 https://downloads.videolan.org/pub/videolan/dav1d/1.5.5/dav1d-1.5.5.tar.xz
  ca96b1d0ba3f01f55de7231d775892b64994ba061aaeeaaa4f662a390b3abf9e)
LIBASS=(0.17.5 https://github.com/libass/libass/releases/download/0.17.5/libass-0.17.5.tar.xz
  2dca25c0e0c837ddf00b52011b3f82cac1e4ddd3ad018227806b0c2288864acc)
MPV=(0.42.0 https://github.com/mpv-player/mpv/archive/refs/tags/v0.42.0.tar.gz
  bcfebbfa2b65a6d88dc97ea18117831072373e38b5785a2afb874ed4df5070dd)
LIBPLACEBO=(v7.387.0 https://github.com/haasn/libplacebo.git 275f7dea27924cdd34ab2e6c20e448b6bc4fab65)

say() { echo "libmpv: $*" >&2; }

# quietly STEP command...: its output goes to a log, shown only when it fails
quietly() {
  local log=$WORK/logs/$1.log
  shift
  mkdir -p "$WORK/logs"
  if ! "$@" >>"$log" 2>&1; then
    say "failed: $*"
    tail -n 60 "$log" >&2
    exit 1
  fi
}

# step NAME VERSION: false when this step was done already with this version
# (LIBMPV_WORK kept between runs), so a failed build starts again where it stopped
step() {
  local stamp=$WORK/done/$1
  [ "$(cat "$stamp" 2>/dev/null)" = "$2" ] && return 1
  say "$1 $2"
  return 0
}
done_step() { mkdir -p "$WORK/done" && echo "$2" >"$WORK/done/$1"; }

deps() {
  say "build tools"
  quietly deps dnf install -y --setopt=install_weak_deps=False \
    nasm alsa-lib-devel pulseaudio-libs-devel freetype-devel fribidi-devel harfbuzz-devel \
    fontconfig-devel zlib-devel git
  PY=/opt/python/cp313-cp313/bin
  quietly deps "$PY/python" -m pip install --root-user-action=ignore meson ninja
  export PATH="$PY:$PATH"
}

# fetch NAME URL SHA256 -> unpacked into $WORK/src/NAME
fetch() {
  local name=$1 url=$2 want=$3 file
  file=$WORK/dl/$(basename "$url")
  mkdir -p "$WORK/dl" "$WORK/src"
  if [ ! -f "$file" ] || [ "$(sha256sum "$file" | cut -c1-64)" != "$want" ]; then
    say "downloading $url"
    curl -sSLf --retry 3 -o "$file.part" "$url"
    local got
    got=$(sha256sum "$file.part" | cut -c1-64)
    if [ "$got" != "$want" ]; then
      rm -f "$file.part"
      say "$url has SHA-256 $got, not the pinned $want"
      exit 1
    fi
    mv "$file.part" "$file"
  fi
  rm -rf "$WORK/src/$name"
  mkdir -p "$WORK/src/$name"
  tar -xf "$file" -C "$WORK/src/$name" --strip-components=1
}

export PKG_CONFIG_PATH=$PREFIX/lib/pkgconfig:$PREFIX/lib64/pkgconfig
export CFLAGS="-O2 -fPIC" CXXFLAGS="-O2 -fPIC"

meson_static() { # NAME SRC BUILD [options...]
  local name=$1 src=$2 build=$3
  shift 3
  rm -rf "$build"
  quietly "$name" meson setup "$build" "$src" --prefix="$PREFIX" --libdir=lib --buildtype=release \
    --default-library=static -Db_staticpic=true "$@"
  quietly "$name" ninja -C "$build" -j"$JOBS" install
}

mbedtls() {
  step mbedtls "${MBEDTLS[0]}" || return 0
  fetch mbedtls "${MBEDTLS[1]}" "${MBEDTLS[2]}"
  rm -rf "$WORK/build/mbedtls"
  quietly mbedtls cmake -S "$WORK/src/mbedtls" -B "$WORK/build/mbedtls" -DCMAKE_INSTALL_PREFIX="$PREFIX" \
    -DCMAKE_INSTALL_LIBDIR=lib -DCMAKE_BUILD_TYPE=Release -DCMAKE_POSITION_INDEPENDENT_CODE=ON \
    -DENABLE_PROGRAMS=OFF -DENABLE_TESTING=OFF -DUSE_SHARED_MBEDTLS_LIBRARY=OFF \
    -DUSE_STATIC_MBEDTLS_LIBRARY=ON
  quietly mbedtls cmake --build "$WORK/build/mbedtls" -j"$JOBS" --target install
  done_step mbedtls "${MBEDTLS[0]}"
}

dav1d() {
  step dav1d "${DAV1D[0]}" || return 0
  fetch dav1d "${DAV1D[1]}" "${DAV1D[2]}"
  meson_static dav1d "$WORK/src/dav1d" "$WORK/build/dav1d" -Denable_tools=false -Denable_tests=false
  done_step dav1d "${DAV1D[0]}"
}

ffmpeg() {
  step ffmpeg "${FFMPEG[0]}" || return 0
  fetch ffmpeg "${FFMPEG[1]}" "${FFMPEG[2]}"
  rm -rf "$WORK/build/ffmpeg"
  mkdir -p "$WORK/build/ffmpeg"
  # decoders, demuxers and protocols only: Tubcal plays, it never records. No
  # autodetected system libraries, so nothing here depends on what this container has.
  (cd "$WORK/build/ffmpeg" && quietly ffmpeg "$WORK/src/ffmpeg/configure" --prefix="$PREFIX" \
    --enable-static --disable-shared --enable-pic --disable-programs --disable-doc \
    --disable-debug --disable-autodetect --disable-encoders --disable-muxers \
    --disable-devices --disable-indevs --disable-outdevs \
    --enable-zlib --enable-mbedtls --enable-version3 --enable-libdav1d \
    --pkg-config-flags=--static --extra-cflags="-I$PREFIX/include" \
    --extra-ldflags="-L$PREFIX/lib")
  quietly ffmpeg make -C "$WORK/build/ffmpeg" -j"$JOBS" install
  done_step ffmpeg "${FFMPEG[0]}"
}

libass() {
  step libass "${LIBASS[0]}" || return 0
  fetch libass "${LIBASS[1]}" "${LIBASS[2]}"
  (cd "$WORK/src/libass" && quietly libass ./configure --prefix="$PREFIX" --enable-static \
    --disable-shared --with-pic --enable-fontconfig)
  quietly libass make -C "$WORK/src/libass" -j"$JOBS" install
  done_step libass "${LIBASS[0]}"
}

libplacebo() {
  step libplacebo "${LIBPLACEBO[0]}" || return 0
  local src=$WORK/src/libplacebo
  rm -rf "$src"
  quietly libplacebo git -c advice.detachedHead=false clone -q --depth 1 --branch "${LIBPLACEBO[0]}" \
    "${LIBPLACEBO[1]}" "$src"
  local got
  got=$(git -C "$src" rev-parse HEAD)
  if [ "$got" != "${LIBPLACEBO[2]}" ]; then
    say "libplacebo ${LIBPLACEBO[0]} is commit $got, not the pinned ${LIBPLACEBO[2]}"
    exit 1
  fi
  quietly libplacebo git -C "$src" submodule -q update --init --depth 1 \
    3rdparty/glad 3rdparty/jinja 3rdparty/markupsafe 3rdparty/fast_float 3rdparty/Vulkan-Headers
  meson_static libplacebo "$src" "$WORK/build/libplacebo" -Dvulkan=disabled -Dopengl=enabled \
    -Dd3d11=disabled -Dglslang=disabled -Dshaderc=disabled -Dlcms=disabled -Ddovi=disabled \
    -Dlibdovi=disabled -Dunwind=disabled -Dxxhash=disabled -Ddemos=false -Dtests=false
  done_step libplacebo "${LIBPLACEBO[0]}"
}

mpv() {
  step mpv "${MPV[0]}" || return 0
  fetch mpv "${MPV[1]}" "${MPV[2]}"
  rm -rf "$WORK/build/mpv"
  # only libmpv, drawing through the render API into the app's OpenGL; sound
  # through PulseAudio (or PipeWire's stand-in for it), else ALSA
  quietly mpv meson setup "$WORK/build/mpv" "$WORK/src/mpv" --prefix="$PREFIX" --libdir=lib \
    --buildtype=release --default-library=shared -Dprefer_static=true -Dauto_features=disabled \
    -Dlibmpv=true -Dcplayer=false -Dtests=false -Dbuild-date=false \
    -Dgl=enabled -Dplain-gl=enabled -Dpulse=enabled -Dalsa=enabled -Diconv=enabled -Dzlib=enabled \
    -Dc_link_args="-Wl,--exclude-libs,ALL -Wl,-z,noexecstack"
  quietly mpv ninja -C "$WORK/build/mpv" -j"$JOBS" install
  done_step mpv "${MPV[0]}"
}

mkdir -p "$WORK"
deps
mbedtls
dav1d
ffmpeg
libass
libplacebo
mpv

mkdir -p "$OUT"
rm -f "$OUT"/libmpv.so*
cp -L "$PREFIX/lib/libmpv.so.2" "$OUT/libmpv.so.2"
strip --strip-unneeded "$OUT/libmpv.so.2"
ln -s libmpv.so.2 "$OUT/libmpv.so" # what the app links against (-lmpv)
printf 'mpv %s, ffmpeg %s, libplacebo %s, libass %s, dav1d %s, mbedtls %s\n' \
  "${MPV[0]}" "${FFMPEG[0]}" "${LIBPLACEBO[0]}" "${LIBASS[0]}" "${DAV1D[0]}" "${MBEDTLS[0]}" >"$OUT/VERSIONS"
say "$OUT/libmpv.so.2: $(du -h "$OUT/libmpv.so.2" | cut -f1); it needs:"
objdump -p "$OUT/libmpv.so.2" | awk '/NEEDED/ {print "  " $2}' >&2
