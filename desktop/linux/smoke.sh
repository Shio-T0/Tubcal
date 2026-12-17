#!/usr/bin/env bash
#
# Open the Linux AppImage on a screen nobody sees (Xvfb) and check that it starts:
# the app comes up, starts the server it carries, puts itself in the app menu, and
# takes the server down with it when it goes.
#
#   desktop/linux/smoke.sh Tubcal-Linux.AppImage
#
# Wants xvfb-run (Debian/Ubuntu: xvfb; Fedora: xorg-x11-server-Xvfb) and a software
# OpenGL (Mesa). Without FUSE, set APPIMAGE_EXTRACT_AND_RUN=1. The release workflow
# runs it on GitHub's Ubuntu; desktop/linux/distros.sh runs it on other distros.
set -euo pipefail

IMAGE=$(realpath "${1:?usage: smoke.sh APPIMAGE}")
say() { echo "smoke: $*" >&2; }
fail() { say "FAILED: $*"; [ -f "$HOME/app.log" ] && tail -n 40 "$HOME/app.log" >&2; exit 1; }

export HOME
HOME=$(mktemp -d)
export XDG_DATA_HOME=$HOME/.local/share XDG_STATE_HOME=$HOME/.local/state XDG_CACHE_HOME=$HOME/.cache
export TUBCAL_PORT=${TUBCAL_PORT:-$((20000 + RANDOM % 20000))} TUBCAL_UPDATES=0 LIBGL_ALWAYS_SOFTWARE=1
health=http://127.0.0.1:$TUBCAL_PORT/api/health
curl -sf "$health" >/dev/null && fail "something already answers on port $TUBCAL_PORT"

chmod +x "$IMAGE"
if [ ! -e /dev/fuse ] || ! { command -v fusermount3 || command -v fusermount; } >/dev/null; then
  say "no FUSE here: the AppImage unpacks itself to run"
  export APPIMAGE_EXTRACT_AND_RUN=1
fi
xvfb-run -a -s "-screen 0 1440x900x24" "$IMAGE" >"$HOME/app.log" 2>&1 &
runner=$!
up=
for _ in $(seq 120); do
  if out=$(curl -sf "$health"); then
    up=$out
    break
  fi
  kill -0 "$runner" 2>/dev/null || fail "the app ended before its server answered"
  sleep 1
done
[ -n "$up" ] || fail "the server didn't answer in two minutes"
say "server: $up"
case $up in *'"youtube"'*'"anime"'* | *'"anime"'*'"youtube"'*) ;; *) fail "the server hasn't the Screening Room and the Anime" ;; esac
[ -f "$XDG_STATE_HOME/tubcal/data/tubcal.db" ] || fail "the database isn't in the app's own folder"

entry=$XDG_DATA_HOME/applications/tubcal-appimage.desktop
for _ in $(seq 20); do [ -f "$entry" ] && break; sleep 0.5; done
[ -f "$entry" ] || fail "no app menu entry"
grep -qx "Exec=$IMAGE" "$entry" || grep -qF "Exec=\"$IMAGE\"" "$entry" || fail "the menu entry doesn't open $IMAGE: $(grep ^Exec= "$entry")"
[ -f "$XDG_DATA_HOME/icons/hicolor/256x256/apps/tubcal-appimage.png" ] || fail "no icon for the menu entry"
say "menu entry: $(grep ^Exec= "$entry")"

# the app's window is up a few seconds more, then it's stopped as a crash would be
sleep 5
kill -0 "$runner" 2>/dev/null || fail "the app ended by itself"
app=$(pgrep -x tubcal-desktop | head -1 || true)
[ -n "$app" ] || fail "the app's process isn't there"
kill -9 "$app"
for _ in $(seq 20); do curl -sf "$health" >/dev/null || break; sleep 0.5; done
curl -sf "$health" >/dev/null && fail "the server outlived the app"
wait "$runner" 2>/dev/null || true
say "passed"
rm -rf "$HOME"
