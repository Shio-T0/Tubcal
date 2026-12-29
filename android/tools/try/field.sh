#!/usr/bin/env bash
# field.sh X,Y TEXT: writes TEXT in the field there, in place of what it has
$(dirname "$(readlink -f "$0")")/e.sh shell "input tap ${1/,/ }; sleep 0.6; input keyevent 123; sleep 0.3; input keyevent 123; input keyevent $(printf "112 %.0s" $(seq 24)); input keyevent $(printf '67 %.0s' $(seq 24)); input text '${2// /%s}'; sleep 0.4; input keyevent 111" >/dev/null; sleep 0.5
