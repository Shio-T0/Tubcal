import re,sys,pathlib
d={}
for f in pathlib.Path(sys.argv[1]).glob('*.txt'):
    v={}
    for l in f.read_text().splitlines():
        m=re.search(r'--- ([\w.\-]+:[\w.\-]+)(?::([^\s]+))?(?: -> ([^\s]+))?',l)
        if m and not l.strip().endswith('(c)'): v[m[1]]=(m[3] or m[2] or '').split(':')[-1]
    d[f.stem]=v
a=d.pop('app'); print(len(a),{k:len(v) for k,v in d.items()})
for r,v in sorted(d.items()):
    for k,x in sorted(v.items()):
        if k in a and a[k]!=x: print('differs',r,k,'app',a[k],'module',x)
