#!/usr/bin/env bash
# mv.sh MOVE…: e2e4 and so on, tapped on the board as White sees it (FLIP=1: as Black)
H=$(dirname "$(readlink -f "$0")")
at() { local f=$(( $(printf %d "'${1:0:1}") - 97 )) r=$(( ${1:1:1} - 1 )); [ -n "$FLIP" ] && { f=$((7-f)); r=$((7-r)); }; echo "$((102 + 125*f)) $((${Y:-1344} - 125*r))"; }
for m in "$@"; do $H/e.sh shell "input tap $(at ${m:0:2}); sleep 0.35; input tap $(at ${m:2:2})"; sleep ${W:-2.5}; done
