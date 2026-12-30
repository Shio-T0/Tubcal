#!/usr/bin/env bash
# Puts the debug build on the phone or emulator adb knows (ANDROID_SERIAL picks one):
#   put.sh                 the app and every module that's built
#   put.sh news videos     the app and these (say what they need, too)
# BUILD=daily puts the quick build in its place, with everything the debug one kept.
set -euo pipefail
cd "$(dirname "$0")/.."
shopt -s nullglob
b=${BUILD:-debug}
apks=(app/build/outputs/apk/"$b"/app-"$b".apk)
if [ $# -gt 0 ]; then
  for m in "$@"; do apks+=(parts/"$m"/build/outputs/apk/"$b"/*.apk rooms/"$m"/build/outputs/apk/"$b"/*.apk); done
else
  apks+=(parts/*/build/outputs/apk/"$b"/*.apk rooms/*/build/outputs/apk/"$b"/*.apk)
fi
adb install-multiple -r -d "${apks[@]}"
# compiled now, not some night while the phone charges
if [ "$b" != debug ]; then adb shell cmd package compile -m speed -f io.github.shio_t0.tubcal.debug; fi
