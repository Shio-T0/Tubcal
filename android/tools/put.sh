#!/usr/bin/env bash
# Puts the debug build on the phone or emulator adb knows (ANDROID_SERIAL picks one):
#   put.sh                 the app and every module that's built
#   put.sh news videos     the app and these (say what they need, too)
set -euo pipefail
cd "$(dirname "$0")/.."
shopt -s nullglob
apks=(app/build/outputs/apk/debug/app-debug.apk)
if [ $# -gt 0 ]; then
  for m in "$@"; do apks+=(parts/"$m"/build/outputs/apk/debug/*.apk rooms/"$m"/build/outputs/apk/debug/*.apk); done
else
  apks+=(parts/*/build/outputs/apk/debug/*.apk rooms/*/build/outputs/apk/debug/*.apk)
fi
adb install-multiple -r -d "${apks[@]}"
