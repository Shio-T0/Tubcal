#!/usr/bin/env bash
# e.sh: Tubcal's debug build on one emulator or phone (DEV). Pictures land in the folder you're in.
#   shot NAME [full] · words · tap TEXT [n] · start [am's extras] · log · anything else goes to adb
ADB=${ADB:-~/Android/Sdk/platform-tools/adb}
DEV=${DEV:-emulator-5580}
PKG=${PKG:-io.github.shio_t0.tubcal.debug}
a() { timeout 25 "$ADB" -s "$DEV" "$@"; }
mine() { # on a real phone, only ever Tubcal is looked at or touched
  case "$DEV" in emulator-*) return 0;; esac
  a shell dumpsys activity activities 2>/dev/null | grep -m1 -E "topResumedActivity|mResumedActivity" | grep -q "$PKG" || { echo "Tubcal isn't in front: not looking"; exit 3; }
}
seen() { a shell uiautomator dump /sdcard/u.xml >/dev/null 2>&1; a shell cat /sdcard/u.xml; }
case "$1" in
  shot) mine; a exec-out screencap -p > "$2.png"; [ "$3" = full ] || python3 -I -c "
from PIL import Image; import sys
i=Image.open(sys.argv[1]).convert('RGB'); i.resize((i.width//2,i.height//2),Image.LANCZOS).save(sys.argv[1])" "$PWD/$2.png"; echo "$PWD/$2.png";;
  words) mine; seen | python3 -I -c "
import sys,re
import xml.etree.ElementTree as X
for n in X.fromstring(re.sub(r'[\x00-\x08\x0b-\x1f]|&#[0-9]+;','',sys.stdin.read())).iter('node'):
    g=lambda k:n.get(k) or ''
    t=g('text') or g('content-desc')
    if t: print(g('bounds'),('T ' if g('text') else 'D ')+t[:110])";;
  tap) mine; xy=$(seen | python3 -I -c "
import sys,re
import xml.etree.ElementTree as X
want=sys.argv[1]; nth=int(sys.argv[2]) if len(sys.argv)>2 else 1; hit=[]; part=[]
for n in X.fromstring(re.sub(r'[\x00-\x08\x0b-\x1f]|&#[0-9]+;','',sys.stdin.read())).iter('node'):
    g=lambda k:n.get(k) or ''
    b=list(map(int,re.findall(r'\d+',g('bounds')))); c=f'{(b[0]+b[2])//2} {(b[1]+b[3])//2}' if len(b)==4 else ''
    for t in (g('text'),g('content-desc')):
        if t==want: hit.append(c); break
        if t and want.lower() in t.lower(): part.append(c); break
l=hit or part
print(l[nth-1] if len(l)>=nth else '')" "$2" "${3:-1}"); [ -z "$xy" ] && { echo "no '$2'"; exit 1; }; a shell input tap $xy;;
  start) shift; a shell am start -n "$PKG/tubcal.MainActivity" -a tubcal.open "$@" >/dev/null 2>&1;;
  log) a logcat -d -t "${2:-400}" | grep -E "tubcal|AndroidRuntime|FATAL" | tail -40;;
  *) a "$@";;
esac
