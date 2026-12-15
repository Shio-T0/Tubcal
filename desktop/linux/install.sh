#!/usr/bin/env bash
#
# Put Tubcal's desktop app in this computer's app menu, for you only.
#
#   desktop/linux/install.sh              build it (release) and install it
#   desktop/linux/install.sh --no-build   install the release build already made
#   desktop/linux/install.sh --uninstall  take it out of the app menu again
#
# It installs three files:
#   ~/.local/bin/tubcal-desktop                                 the app
#   ~/.local/share/applications/tubcal-desktop.desktop          the menu entry
#   ~/.local/share/icons/hicolor/256x256/apps/tubcal-desktop.png
#
# The app shows the Tubcal server on 127.0.0.1 and starts it when it isn't
# running: with the `tubcal` launcher if there is one, else from this checkout
# (its .venv, else uv). The checkout's path is built into the app, so keep it
# where it is or set TUBCAL_REPO. The installed copy doesn't change when you build
# the app again: run this again to install the new build.
#
# Building needs Rust (cargo) and mpv's library (Arch: mpv; Debian/Ubuntu:
# libmpv-dev; Fedora: mpv-libs-devel).
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
NAME=tubcal-desktop
BIN_DIR="$HOME/.local/bin"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA/applications"
ICONS="$DATA/icons/hicolor"
ICON_DIR="$ICONS/256x256/apps"

BUILD=1 UNINSTALL=0
for arg in "$@"; do
  case $arg in
    --no-build) BUILD=0 ;;
    --uninstall) UNINSTALL=1 ;;
    -h|--help) sed -n '3,21p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "install.sh: unknown option $arg" >&2; exit 2 ;;
  esac
done

die() { echo "install.sh: $*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

refresh_menus() {
  has update-desktop-database && update-desktop-database -q "$APPS_DIR" 2>/dev/null || true
  # a theme folder with a cache is looked up through the cache, so a new icon
  # needs the cache rebuilt (or it isn't found until something else rebuilds it)
  [[ -f $ICONS/icon-theme.cache ]] && has gtk-update-icon-cache &&
    gtk-update-icon-cache -q -t "$ICONS" 2>/dev/null || true
}

if ((UNINSTALL)); then
  rm -f "$BIN_DIR/$NAME" "$APPS_DIR/$NAME.desktop" "$ICON_DIR/$NAME.png"
  refresh_menus
  echo "Tubcal's desktop app is out of the app menu. Its settings stay in ${XDG_STATE_HOME:-$HOME/.local/state}/tubcal."
  exit 0
fi

# The menu entry runs the app by its path. Desktop entries have quoting rules of
# their own, and xdg-open on a bare window manager takes quotes literally, so the
# path is written unquoted when it can be.
BIN="$BIN_DIR/$NAME"
case $BIN in
  *\\* | *$'\n'*) die "can't write a menu entry for a path with a backslash or a line break in it: $BIN" ;;
esac
if [[ $BIN =~ ^[A-Za-z0-9/._+-]+$ ]]; then
  EXEC=$BIN
else
  q=${BIN//\"/\\\\\"}
  q=${q//\`/\\\\\`}
  q=${q//\$/\\\\\$}
  EXEC="\"$q\""
fi

if ((BUILD)); then
  has cargo || die "cargo isn't installed. Install Rust (https://rustup.rs or your distro's rust package), then run this again."
  echo "Building the desktop app (release; the first build takes a few minutes)…"
  cargo build --release --locked --manifest-path "$ROOT/desktop/Cargo.toml"
fi

TARGET=${CARGO_TARGET_DIR:-$ROOT/desktop/target}
BUILT="$TARGET/release/$NAME"
[[ -x $BUILT ]] || die "there's no release build at $BUILT. Run this without --no-build."

mkdir -p "$BIN_DIR" "$APPS_DIR" "$ICON_DIR"
# a new file moved over the old one, so a copy that's running keeps going
install -m 755 "$BUILT" "$BIN.new"
mv -f "$BIN.new" "$BIN"
install -m 644 "$ROOT/desktop/ui/app-icon.png" "$ICON_DIR/$NAME.png"
entry=$(<"$ROOT/desktop/linux/$NAME.desktop")
entry=${entry//@BIN@/"$BIN"}
entry=${entry//@EXEC@/"$EXEC"}
printf '%s\n' "$entry" >"$APPS_DIR/$NAME.desktop.new"
mv -f "$APPS_DIR/$NAME.desktop.new" "$APPS_DIR/$NAME.desktop"
refresh_menus

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/desktop/Cargo.toml" | head -1)
echo "Tubcal $version is in your app menu (it runs $BIN)."
