#!/usr/bin/env bash
#
# What CHANGELOG.md says about a version, for its GitHub release:
#   desktop/changes.sh 1.21.0
# Fails when it says nothing. A release keeps every line break, so lines that go on
# below are put together.
set -euo pipefail

version=${1:?which version?}
said=$(awk -v v="$version" '
  /^## / { on = $2 == v; next }
  !on { next }
  /^$/ || /^[-#|]/ { if (line != "") print line; line = $0; if ($0 == "") print ""; next }
  { sub(/^ +/, ""); line = line == "" ? $0 : line " " $0 }
  END { if (line != "") print line }
' "$(dirname "$0")/../CHANGELOG.md" | sed '/./,$!d')
[ -n "$said" ] || { echo "CHANGELOG.md has nothing under \"## $version (date)\"" >&2; exit 1; }
printf '%s\n' "$said"
