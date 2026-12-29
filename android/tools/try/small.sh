#!/usr/bin/env bash
# small.sh OUT ROUTE…: a picture of each page, four side by side (the screen's size is set beforehand)
H=$(dirname "$(readlink -f "$0")"); PKG=${PKG:-io.github.shio_t0.tubcal.debug}; o=$1; shift; i=0; L=()
for r in "$@"; do i=$((i+1)); $H/e.sh shell "am start -n $PKG/tubcal.MainActivity -a tubcal.open --es route '$r'" >/dev/null 2>&1; sleep ${W:-2.5}; $H/e.sh exec-out screencap -p > _s$i.png; L+=(_s$i.png); done
python3 -I - "$o" "${L[@]}" <<'P'
import sys
from PIL import Image
l=[Image.open(f).convert("RGB") for f in sys.argv[2:]]
w=sum(i.width for i in l)+12*(len(l)-1); h=max(i.height for i in l)
o=Image.new("RGB",(w,h),(130,50,50)); x=0
for i in l: o.paste(i,(x,0)); x+=i.width+12
k=min(1,2100/w); o.resize((int(w*k),int(h*k)),Image.LANCZOS).save(sys.argv[1])
P
