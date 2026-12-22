#!/usr/bin/env bash
#
# Open the Linux AppImage on a screen nobody sees (Xvfb) and check that it starts:
# the app opens its own database, adds itself to the app menu and waits to be told
# which modules it should have, with none on the computer until then.
#
#   desktop/linux/smoke.sh Tubcal-Linux.AppImage [PARTS]
#
# With PARTS (the folder of modules bundle.py staged beside it) it then picks News,
# and checks that News comes, alone, and opens.
#
# Wants xvfb-run (Debian/Ubuntu: xvfb; Fedora: xorg-x11-server-Xvfb) and a software
# OpenGL (Mesa). Without FUSE, set APPIMAGE_EXTRACT_AND_RUN=1. The release workflow
# runs it on GitHub's Ubuntu; desktop/linux/distros.sh runs it on other distros.
set -euo pipefail

IMAGE=$(realpath "${1:?usage: smoke.sh APPIMAGE [PARTS]}")
PARTS=${2:+$(realpath "$2")}
say() { echo "smoke: $*" >&2; }
fail() { say "FAILED: $*"; [ -f "$HOME/app.log" ] && tail -n 40 "$HOME/app.log" >&2; exit 1; }

export HOME
HOME=$(mktemp -d)
export XDG_DATA_HOME=$HOME/.local/share XDG_STATE_HOME=$HOME/.local/state XDG_CACHE_HOME=$HOME/.cache
export TUBCAL_PORT=${TUBCAL_PORT:-$((20000 + RANDOM % 20000))} TUBCAL_UPDATES=0 LIBGL_ALWAYS_SOFTWARE=1
health=http://127.0.0.1:$TUBCAL_PORT/api/health
unset TUBCAL_DATA_DIR TUBCAL_MODULES_DIR
store=$XDG_DATA_HOME/tubcal/modules
curl --noproxy '*' -sf "$health" >/dev/null && fail "something already answers on port $TUBCAL_PORT"

chmod +x "$IMAGE"
if [ ! -e /dev/fuse ] || ! { command -v fusermount3 || command -v fusermount; } >/dev/null; then
  say "no FUSE here: the AppImage unpacks itself to run"
  export APPIMAGE_EXTRACT_AND_RUN=1
fi
runner=
open_app() {
  xvfb-run -a -s "-screen 0 1440x900x24" "$IMAGE" >"$HOME/app.log" 2>&1 &
  runner=$!
}
# the app this test opened, by the home it was given: never one you have open
app_pid() {
  local p
  for p in $(pgrep -x tubcal-desktop); do
    if grep -qzxF "HOME=$HOME" "/proc/$p/environ" 2>/dev/null; then
      echo "$p"
      return
    fi
  done
}
# stopped as a crash would be
stop_app() {
  local app
  kill -0 "$runner" 2>/dev/null || fail "the app ended by itself"
  app=$(app_pid)
  [ -n "$app" ] || fail "the app's process isn't there"
  kill -9 "$app"
  wait "$runner" 2>/dev/null || true
}
open_app
db=$XDG_STATE_HOME/tubcal/data/tubcal.db
for _ in $(seq 120); do
  [ -s "$db" ] && break
  kill -0 "$runner" 2>/dev/null || fail "the app exited before opening its database"
  sleep 1
done
[ -s "$db" ] || fail "no database in the app's state folder"
curl --noproxy '*' -sf "$health" >/dev/null && fail "unexpected API server"

entry=$XDG_DATA_HOME/applications/tubcal-appimage.desktop
for _ in $(seq 20); do [ -f "$entry" ] && break; sleep 0.5; done
[ -f "$entry" ] || fail "no app menu entry"
grep -qx "Exec=$IMAGE" "$entry" || grep -qF "Exec=\"$IMAGE\"" "$entry" || fail "the menu entry doesn't open $IMAGE: $(grep ^Exec= "$entry")"
[ -f "$XDG_DATA_HOME/icons/hicolor/256x256/apps/tubcal-appimage.png" ] || fail "no icon for the menu entry"
say "menu entry: $(grep ^Exec= "$entry")"

# the app's window is up a few seconds more
sleep 5
stop_app
[ ! -d "$store" ] || [ -z "$(ls -A "$store")" ] || fail "modules nobody picked: $(ls "$store")"
say "nothing picked, no modules here"

if [ -n "$PARTS" ]; then
  TUBCAL_MODULES_FROM=$PARTS "$IMAGE" --modules news || fail "News didn't come"
  [ "$(ls "$store")" = news ] || fail "asked for News, got: $(ls "$store")"
  open_app
  sleep 8
  grep -q "/news/.*libtubcal_news.so" /proc/"$(app_pid)"/maps || fail "News isn't open"
  stop_app
  ! grep "couldn't be opened" "$HOME/app.log" || fail "a module didn't open"
  say "News is here, alone, and open"
fi
say "passed"
rm -rf "$HOME"
