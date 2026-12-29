#!/usr/bin/env python3
"""matrix.py: the other people on the local Synapse. Unencrypted rooms only."""
import json,sys,time,urllib.request,urllib.parse,os,uuid
B='http://127.0.0.1:8008/_matrix/client/v3'
def call(m,p,body=None,tok=None,raw=None,ct='application/json'):
    d=raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    r=urllib.request.Request((B+p) if p.startswith('/') else p,data=d,method=m,headers={'Content-Type':ct,**({'Authorization':'Bearer '+tok} if tok else {})})
    try: return json.load(urllib.request.urlopen(r,timeout=20))
    except urllib.error.HTTPError as e: print(m,p,e.code,e.read()[:200]); raise
def tok(u):
    f=f'tok.{u}'
    if os.path.exists(f): return open(f).read()
    t=call('POST','/login',{'type':'m.login.password','identifier':{'type':'m.id.user','user':u},'password':'test-'+u,'device_id':'PY'+u})['access_token']
    open(f,'w').write(t); return t
def send(u,room,c,typ='m.room.message'):
    return call('PUT',f'/rooms/{urllib.parse.quote(room)}/send/{typ}/{uuid.uuid4().hex}',c,tok(u))['event_id']
def text(u,room,b,**k): return send(u,room,{'msgtype':'m.text','body':b,**k})
def up(u,path,name,mime):
    return call('POST','http://127.0.0.1:8008/_matrix/media/v3/upload?filename='+urllib.parse.quote(name),None,tok(u),open(path,'rb').read(),mime)['content_uri']
