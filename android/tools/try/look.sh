#!/usr/bin/env bash
# look.sh OUT step…: does things in the app and lays the pictures side by side in OUT.png
#   t:TEXT[#n] tap words · xy:X,Y · sw:x1,y1,x2,y2[,ms] · hold:X,Y · key:N · type:TEXT · s:SECONDS · go:ROUTE · shot · w (the words on screen)
E=$(dirname "$(readlink -f "$0")")/e.sh; S=$PWD; out=$1; shift; n=0; rm -f "$S"/_l*.png
for s in "$@"; do case "$s" in
  t:*) v=${s#t:}; k=1; [[ "$v" == *'#'[0-9] ]] && { k=${v##*#}; v=${v%#*}; }; $E tap "$v" "$k"; sleep 1.2;;
  xy:*) $E shell input tap $(echo ${s#xy:} | tr , ' ') 2>/dev/null || true; sleep 1;;
  sw:*) $E shell input swipe $(echo ${s#sw:} | tr , ' '); sleep 0.9;;
  hold:*) p=$(echo ${s#hold:} | tr , ' '); $E shell input swipe $p $p 700; sleep 1;;
  key:*) $E shell input keyevent ${s#key:}; sleep 0.9;;
  type:*) t=$(printf %s "${s#type:}" | sed "s/ /%s/g; s/'/'\\\\''/g"); $E shell input text "'$t'"; sleep 0.6;;
  s:*) sleep ${s#s:};;
  go:*) $E start --es route "'${s#go:}'"; sleep 1.6;;
  shot) n=$((n+1)); $E shot _l$n >/dev/null;;
  w) $E words;;
esac; done
[ $n -gt 0 ] && python3 -I - "$S" "$out" $n <<'PY'
import sys; from PIL import Image
S,o,n=sys.argv[1],sys.argv[2],int(sys.argv[3]); l=[Image.open(f'{S}/_l{i+1}.png') for i in range(n)]
w=Image.new('RGB',(sum(i.width for i in l)+12*(n-1),max(i.height for i in l)),(128,60,60)); x=0
for i in l: w.paste(i,(x,0)); x+=i.width+12
w.save(f'{S}/{o}.png'); print(f'{S}/{o}.png',w.size)
PY
