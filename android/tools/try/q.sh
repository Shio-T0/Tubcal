#!/usr/bin/env bash
# q.sh OUT SECONDS QUESTION: asks the Assistant on the emulator from its page
H=$(dirname "$(readlink -f "$0")"); n=$(wc -l < lena.log)
$H/look.sh "$1" go:assistant s:1 "t:Ask a question" s:1 "type:$3" key:66 s:"$2" shot >/dev/null
tail -n +$((n+1)) lena.log | cut -c1-420
