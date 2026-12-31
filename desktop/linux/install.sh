#!/usr/bin/env bash
#
# Build Tubcal from this checkout and put it in this computer's app menu, for you
# only, with the modules you name.
#
#   desktop/linux/install.sh                          asks which modules
#   desktop/linux/install.sh --modules videos,news    builds and installs those
#   desktop/linux/install.sh --modules all            every one
#   desktop/linux/install.sh --no-build               installs what's built already
#   desktop/linux/install.sh --uninstall              takes Tubcal off again
#
# Modules: videos, anime, films, p2p (streams from other people's computers,
# with films), read, podcasts, news, mail, calendar, chat, calls (voice and video, with chat), games,
# assistant, phone (links Tubcal for Android). Only the ones you name are compiled and installed. Run it again with another list
# to add some or take some off; without --modules it keeps the ones you have.
#
# It installs:
#   ~/.local/lib/tubcal-desktop/                                 Tubcal and its modules
#   ~/.local/bin/tubcal-desktop                                  a link to it
#   ~/.local/share/applications/tubcal-desktop.desktop           the menu entry
#   ~/.local/share/icons/hicolor/256x256/apps/tubcal-desktop.png
#
# Videos, Anime, Films, Podcasts and Chat play through your own libmpv, and YouTube needs
# yt-dlp and Node from PATH. Building needs Rust (cargo), and Calls clang and glib's headers.
#
# The released AppImage needs none of this. It takes a list too:
#   ./Tubcal-Linux.AppImage --modules videos,news
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
NAME=tubcal-desktop
BIN_DIR="$HOME/.local/bin"
LIB_DIR="$HOME/.local/lib/$NAME"
DATA="${XDG_DATA_HOME:-$HOME/.local/share}"
APPS_DIR="$DATA/applications"
ICONS="$DATA/icons/hicolor"
ICON_DIR="$ICONS/256x256/apps"
MODULES=(videos anime films p2p read podcasts news mail calendar chat calls games assistant phone)

die() { echo "install.sh: $*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

BUILD=1 UNINSTALL=0 LIST=
while (($#)); do
  case $1 in
    --modules) (($# > 1)) || die "--modules needs a list, such as videos,news"; LIST=$2; shift ;;
    --modules=*) LIST=${1#*=} ;;
    --no-build) BUILD=0 ;;
    --uninstall) UNINSTALL=1 ;;
    -h|--help) sed -n '3,27p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "install.sh: unknown option $1" >&2; exit 2 ;;
  esac
  shift
done

refresh_menus() {
  has update-desktop-database && update-desktop-database -q "$APPS_DIR" 2>/dev/null || true
  # a theme folder with a cache is looked up through the cache, so a new icon
  # needs the cache rebuilt (or it isn't found until something else rebuilds it)
  [[ -f $ICONS/icon-theme.cache ]] && has gtk-update-icon-cache &&
    gtk-update-icon-cache -q -t "$ICONS" 2>/dev/null || true
}

if ((UNINSTALL)); then
  rm -f "$BIN_DIR/$NAME" "$APPS_DIR/$NAME.desktop" "$ICON_DIR/$NAME.png"
  rm -rf "$LIB_DIR"
  refresh_menus
  echo "Tubcal is off this computer. Your data and settings stay in ${XDG_STATE_HOME:-$HOME/.local/state}/tubcal."
  exit 0
fi

# ── which modules ──
installed() {
  local m have=()
  for m in "${MODULES[@]}"; do [[ -f $LIB_DIR/libtubcal_$m.so ]] && have+=("$m"); done
  (IFS=,; echo "${have[*]}")
}
[[ -n $LIST ]] || LIST=$(installed)
if [[ -z $LIST ]]; then
  # </dev/tty: the answer is the person's, even when the script came through a pipe
  { [[ -t 1 ]] && : </dev/tty; } 2>/dev/null || die "name the modules: --modules videos,news (there are: ${MODULES[*]}; or all)"
  echo "Tubcal's modules: ${MODULES[*]}"
  read -r -p "Which ones? (names with commas between, or all) " LIST </dev/tty
fi
[[ $LIST = all ]] && LIST=$(IFS=,; echo "${MODULES[*]}")
wanted=()
IFS=', ' read -r -a asked <<<"$LIST"
for m in "${asked[@]}"; do
  [[ " ${MODULES[*]} " == *" $m "* ]] || die "there's no module called $m (there are: ${MODULES[*]})"
  [[ $m = p2p && " ${asked[*]} " != *" films "* ]] && wanted+=(films)
  [[ $m = calls && " ${asked[*]} " != *" chat "* ]] && wanted+=(chat)
  [[ " ${wanted[*]-} " == *" $m "* ]] || wanted+=("$m")
done
((${#wanted[@]})) || die "no modules named"

# what they share, as desktop/core/src/catalogue.rs has it
libraries=("${wanted[@]}")
for m in "${wanted[@]}"; do case $m in videos|anime|films) libraries+=(player); break ;; esac; done
for m in "${wanted[@]}"; do case $m in anime|read) libraries+=(anilist); break ;; esac; done

# ── the build ──
# Built apart from `cargo build`: the core comes out a little different for each
# set of modules, and a module fits only the core it was built with.
TARGET=${CARGO_TARGET_DIR:-$ROOT/desktop/target}/install
if ((BUILD)); then
  has cargo || die "cargo isn't installed. Install Rust (https://rustup.rs or your distro's rust package), then run this again."
  if [[ " ${wanted[*]} " == *" calls "* ]]; then
    has clang++ || die "clang isn't installed. Calls is built with it: install your distro's clang package, or leave calls out."
    export LK_CUSTOM_WEBRTC=$TARGET/webrtc
    python3 "$ROOT/desktop/bundle.py" webrtc "$LK_CUSTOM_WEBRTC"
  fi
  packages=(-p tubcal-desktop -p tubcal-core)
  for m in "${libraries[@]}"; do packages+=(-p "tubcal_$m"); done
  echo "Building Tubcal with ${wanted[*]} (the first build takes a few minutes)…"
  rm -f "$TARGET"/release/libtubcal_*.so
  (cd "$ROOT/desktop" && CARGO_TARGET_DIR=$TARGET cargo build --release --locked "${packages[@]}")
fi
BUILT=$TARGET/release
[[ -x $BUILT/$NAME ]] || die "there's no build at $BUILT. Run this without --no-build."
for m in core "${libraries[@]}"; do
  [[ -f $BUILT/libtubcal_$m.so ]] || die "$m isn't built. Run this without --no-build."
done

# what the Assistant hears and speaks with isn't built here: sherpa-onnx's own
# release, checked against its hash
SPEECH=
if [[ " ${wanted[*]} " == *" assistant "* ]]; then
  has python3 || die "python3 isn't installed. The Assistant's speech libraries are fetched with it."
  SPEECH=$TARGET/speech
  python3 "$ROOT/desktop/bundle.py" speech "$SPEECH"
fi

# ── the menu entry's command ──
# Desktop entries have quoting rules of their own, and xdg-open on a bare window
# manager takes quotes literally, so the path is written unquoted when it can be.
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

# ── putting it in place ──
mkdir -p "$BIN_DIR" "$APPS_DIR" "$ICON_DIR" "${LIB_DIR%/*}"
NEW=$(mktemp -d "$LIB_DIR.new.XXXXXX")
trap 'rm -rf "$NEW"' EXIT
chmod 755 "$NEW"
install -m 755 "$BUILT/$NAME" "$NEW/"
install -m 755 "$(cd "$ROOT/desktop" && rustc --print target-libdir)"/libstd-*.so "$NEW/"
for m in core "${libraries[@]}"; do
  install -m 755 "$BUILT/libtubcal_$m.so" "$NEW/"
done
if [[ -n $SPEECH ]]; then
  mkdir "$NEW/speech"
  install -m 755 "$SPEECH"/*.so "$NEW/speech/"
fi
if has strip; then
  # .rustc is what the compiler reads to build against a library
  strip --strip-all --remove-section=.rustc "$NEW/$NAME" "$NEW"/libtubcal_*.so
fi
install -m 644 "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" "$NEW/"
# the old folder is moved away whole, so a Tubcal that's running keeps its files
if [[ -e $LIB_DIR ]]; then
  mv "$LIB_DIR" "$NEW.old"
  mv "$NEW" "$LIB_DIR"
  rm -rf "$NEW.old"
else
  mv "$NEW" "$LIB_DIR"
fi
trap - EXIT
ln -sfn "$LIB_DIR/$NAME" "$BIN.new"
mv -fT "$BIN.new" "$BIN"

install -m 644 "$ROOT/desktop/core/ui/app-icon.png" "$ICON_DIR/$NAME.png"
entry=$(<"$ROOT/desktop/linux/$NAME.desktop")
entry=${entry//@BIN@/"$BIN"}
entry=${entry//@EXEC@/"$EXEC"}
printf '%s\n' "$entry" >"$APPS_DIR/$NAME.desktop.new"
mv -f "$APPS_DIR/$NAME.desktop.new" "$APPS_DIR/$NAME.desktop"
refresh_menus

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/desktop/Cargo.toml" | head -1)
echo "Tubcal $version is in your app menu, with ${wanted[*]}."
