#!/usr/bin/env bash
# pair.sh [NAME]: links the emulator to the desktop copy NAME (desk.sh) by the typed code; press "Done" afterwards
H=$(dirname "$(readlink -f "$0")"); N=${1:-lena}
echo "phone link" >> $N.drive; sleep 1.5
C=$(grep -o 'phone: code .*' $N.log | tail -1 | sed 's/.* //; s/-//g' | tr A-Z a-z)
$H/look.sh _p go:computer s:1 >/dev/null; $H/look.sh _p xy:540,1800 s:1 "type:$C" s:1 xy:934,1540 s:6 shot
echo "phone say" >> $N.drive; sleep 1; tail -2 $N.log | cut -c1-120
