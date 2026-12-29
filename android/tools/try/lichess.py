#!/usr/bin/env python3
"""A stand-in for lichess.org: one account (Mira), one friend (tomas_plays) who answers from a script."""
import json, queue, threading, time, urllib.parse as U
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
EV=[]; G={}; N=[0]
REPLY={1:'e7e5',3:'b8c6',5:'g8f6',7:'f8c5',9:'d7d6'}
def push(v): [q.put(v) for q in EV]
def state(g): return {'type':'gameState','moves':' '.join(g['moves']),'wtime':600000,'btime':600000,'status':g['status'],**({'winner':g['winner']} if g.get('winner') else {}),**g['asks']}
def full(i,g):
    me={'id':'mira','name':'Mira'}; he={'id':'tomas_plays','name':'tomas_plays'}; w=g['white']
    return {'type':'gameFull','id':i,'variant':{'key':'standard'},'initialFen':'startpos','white':me if w else he,'black':he if w else me,**({'clock':{'initial':600000,'increment':0}} if g['clock'] else {'daysPerTurn':3} if g['days'] else {}),'state':state(g)}
def tell(g): [q.put(state(g)) for q in g['q']]
def reply(g):
    time.sleep(1.2); n=len(g['moves'])
    if g['status']=='started' and (n%2==0)!=g['white']:
        g['moves'].append(REPLY.get(n,'a7a6') if g['white'] else ['e2e4','g1f3','f1c4','d2d3'][min(n//2,3)]); tell(g)
def new(white,clock,days):
    N[0]+=1; i='tubcal%02d'%N[0]; G[i]=dict(moves=[],status='started',white=white,clock=clock,days=days,asks={},q=[]); return i
def start(i): push({'type':'gameStart','game':{'gameId':i,'color':'white' if G[i]['white'] else 'black','variant':{'key':'standard'},'source':'friend','compat':{'board':True},'opponent':{'username':'tomas_plays'}}}); threading.Thread(target=reply,args=(G[i],)).start()
class H(BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(s,f,*a): print(s.command,s.path[:90],a[1] if len(a)>1 else '',flush=True)
    def j(s,v,c=200):
        b=json.dumps(v).encode(); s.send_response(c); s.send_header('content-type','application/json'); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def nd(s,q,first):
        s.send_response(200); s.send_header('content-type','application/x-ndjson'); s.send_header('connection','close'); s.end_headers(); s.close_connection=True
        try:
            for v in first: s.wfile.write(json.dumps(v).encode()+b'\n')
            s.wfile.flush()
            while True:
                try: v=q.get(timeout=6)
                except queue.Empty: v=None
                s.wfile.write((json.dumps(v) if v else '').encode()+b'\n'); s.wfile.flush()
                if v and v.get('done'): return
        except OSError: pass
    def body(s): return dict(U.parse_qsl(s.rfile.read(int(s.headers.get('content-length') or 0)).decode()))
    def do_GET(s):
        u=U.urlparse(s.path); p=u.path.split('/')[1:]; q=dict(U.parse_qsl(u.query))
        if u.path=='/oauth':
            s.send_response(302); s.send_header('location',q['redirect_uri']+'?'+U.urlencode({'code':'c1','state':q['state']})); s.send_header('content-length','0'); s.end_headers(); return
        if u.path=='/_challenge':
            i=new(False,False,True); push({'type':'challenge','challenge':{'id':i,'variant':{'key':'standard'},'challenger':{'id':'tomas_plays','name':'tomas_plays'},'finalColor':'white','timeControl':{'type':'correspondence','daysPerTurn':3}},'compat':{'board':True}}); return s.j({'ok':i})
        if s.headers.get('authorization')!='Bearer tok1': return s.j({'error':'No such token'},401)
        if u.path=='/api/account': return s.j({'id':'mira','username':'Mira'})
        if u.path=='/api/rel/following' or 'following' in u.path:
            b=b'{"id":"tomas_plays","username":"tomas_plays"}\n{"id":"lena_l","username":"lena_l"}\n'; s.send_response(200); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b); return
        if u.path=='/api/stream/event': x=queue.Queue(); EV.append(x); return s.nd(x,[])
        if p[:4]==['api','board','game','stream']: g=G[p[4]]; x=queue.Queue(); g['q'].append(x); return s.nd(x,[full(p[4],g)])
        s.j({'error':'Not found'},404)
    def do_POST(s):
        u=U.urlparse(s.path); p=u.path.split('/')[1:]; f=s.body()
        if u.path=='/api/token': return s.j({'access_token':'tok1','token_type':'Bearer'})
        if s.headers.get('authorization')!='Bearer tok1': return s.j({'error':'No such token'},401)
        if p[:3]==['api','board','game']:
            g=G[p[3]]
            if p[4]=='move':
                if p[5]=='h2h4': return s.j({'error':'Not your turn, or game already over'},400)
                g['moves'].append(p[5]); tell(g); threading.Thread(target=reply,args=(g,)).start()
            elif p[4]=='resign': g['status']='resign'; g['winner']='black' if g['white'] else 'white'; tell(g)
            elif p[4]=='draw': g['status']='draw'; tell(g)
            return s.j({'ok':True})
        if p[:2]==['api','challenge'] and len(p)==3:
            if p[2]!='tomas_plays': return s.j({'error':'No such user: '+p[2]},404)
            i=new(f.get('color')!='black','clock.limit' in f,'days' in f); c={'id':i,'destUser':{'id':'tomas_plays','name':'tomas_plays'},'finalColor':'white' if G[i]['white'] else 'black','timeControl':{'type':'clock','limit':int(f['clock.limit']),'increment':0} if 'clock.limit' in f else {'type':'correspondence','daysPerTurn':3} if 'days' in f else {'type':'unlimited'}}
            threading.Timer(3,start,(i,)).start()
            if 'keepAliveStream' in f:
                x=queue.Queue(); threading.Timer(3,lambda:x.put({'done':'accepted'})).start(); return s.nd(x,[c])
            return s.j(c)
        if p[-1]=='accept': s.j({'ok':True}); return start(p[2])
        s.j({'ok':True})
    def do_DELETE(s): s.j({'ok':True})
ThreadingHTTPServer(('127.0.0.1',8124),H).serve_forever()
