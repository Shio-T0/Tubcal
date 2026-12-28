#!/usr/bin/env bash
# Builds every room's Rust half for Android: OUT/<abi>/libphone_<room>.so.
#   build.sh OUT phone|phone-debug ABI...
# The crates belong to the desktop's workspace (desktop/Cargo.toml), so both are
# built from the same versions of everything.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=$1 profile=$2; shift 2
: "${ANDROID_NDK_HOME:?the NDK\'s folder}"
min=29
tools=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin
[ -d "$tools" ] || tools=$(echo "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)
export CARGO_TARGET_DIR=${PHONE_TARGET_DIR:-$here/../build/cargo}

rooms=()
for d in "$here"/*/Cargo.toml; do
  r=$(basename "$(dirname "$d")")
  # core is in the others; a crate without a library for Kotlin is a part of one
  grep -q '^crate-type.*cdylib' "$d" && rooms+=("$r")
done
packages=(); for r in "${rooms[@]}"; do packages+=(-p "phone-$r"); done

for abi in "$@"; do
  case $abi in
    arm64-v8a) triple=aarch64-linux-android ;;
    x86_64) triple=x86_64-linux-android ;;
    *) echo "no Rust for $abi" >&2; exit 1 ;;
  esac
  upper=$(tr a-z- A-Z_ <<<"$triple")
  under=${triple//-/_}
  export "CARGO_TARGET_${upper}_LINKER=$tools/$triple$min-clang"
  export "CC_$under=$tools/$triple$min-clang" "CXX_$under=$tools/$triple$min-clang++" "AR_$under=$tools/llvm-ar" "RANLIB_$under=$tools/llvm-ranlib"
  # pages of 16 KB, as newer phones have them; and nothing but Kotlin's door is open
  # a library's thread-locals share one of Android's few thread keys (core/src/threads.rs)
  keys=; for f in key_create key_delete getspecific setspecific; do keys+=" -C link-arg=-Wl,--wrap=pthread_$f"; done
  export "CARGO_TARGET_${upper}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,--exclude-libs,ALL -C link-arg=-Wl,--gc-sections$keys"
  cargo build --quiet --manifest-path "$here/../../desktop/Cargo.toml" --locked --profile "$profile" --target "$triple" "${packages[@]}"
  mkdir -p "$out/$abi"
  for r in "${rooms[@]}"; do
    from=$CARGO_TARGET_DIR/$triple/$profile/libphone_$r.so
    to=$out/$abi/libphone_$r.so
    [ "$to" -nt "$from" ] || "$tools/llvm-strip" --strip-unneeded -o "$to" "$from"
  done
done
