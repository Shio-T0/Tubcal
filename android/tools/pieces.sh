#!/usr/bin/env bash
# Paints the chess pieces and the signs of a look back (drawings of the desktop's,
# desktop/modules/games/ui) as pictures: they have masks and blurs in them, which
# Android's own vector pictures can't do. Run it again when a drawing changes.
# Needs resvg (what the desktop's window paints them with) and ImageMagick.
set -euo pipefail
cd "$(dirname "$0")/../.."
from=desktop/modules/games/ui
to=android/rooms/games/src/main/assets
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$to/pieces" "$to/signs"
for f in "$from"/pieces/*.svg; do
  n=$(basename "$f" .svg)
  resvg --width 288 "$f" "$tmp/$n.png"
  magick "$tmp/$n.png" -strip -define webp:method=6 -define webp:alpha-quality=95 -quality 88 "$to/pieces/$n.webp"
done
for f in "$from"/signs/*.svg; do
  n=$(basename "$f" .svg)
  resvg --width 144 "$f" "$tmp/$n.png"
  magick "$tmp/$n.png" -strip -define webp:method=6 -define webp:alpha-quality=95 -quality 90 "$to/signs/$n.webp"
done
du -sh "$to/pieces" "$to/signs"
