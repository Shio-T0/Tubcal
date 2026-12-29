# a stand-in for AniList: three titles, one list, and what was asked of it written to al.log
import json, re, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
def media(i, en, na, fmt='MANGA', ch=None, ent=None):
    return {"id":i,"idMal":i,"type":"MANGA","format":fmt,"status":"RELEASING","chapters":ch,"volumes":None,"title":{"romaji":en,"english":en,"native":na,"userPreferred":en},"synonyms":[],
        "coverImage":{"large":"","extraLarge":"","color":None},"genres":["Action","Fantasy"],"averageScore":81,"popularity":1000,"isAdult":False,"countryOfOrigin":"JP","startDate":{"year":2020,"month":4,"day":1},"endDate":{},
        "description":"About "+en+".","siteUrl":f"https://anilist.co/manga/{i}","externalLinks":[{"site":"MANGA Plus","url":"https://mangaplus.shueisha.co.jp/titles/100171","type":"STREAMING","language":"English"}] if i==132029 else [],
        "tags":[{"name":"Aliens","rank":90,"isMediaSpoiler":False}],"staff":{"edges":[{"role":"Story & Art","node":{"id":1,"name":{"full":"Yukinobu Tatsu","native":""}}}]},"relations":{"edges":[]},"mediaListEntry":ent,"favourites":3}
E={132029:{"id":1,"status":"PAUSED","score":0,"progress":0,"progressVolumes":0,"repeat":0,"updatedAt":1766000000}, 85143:{"id":2,"status":"CURRENT","score":8,"progress":0,"progressVolumes":0,"repeat":0,"updatedAt":1766100000}, 30013:{"id":3,"status":"CURRENT","score":9,"progress":1100,"progressVolumes":100,"repeat":0,"updatedAt":1766200000}}
M={132029:("Dandadan","ダンダダン","MANGA",None),85143:("Tower of God","신의 탑","MANGA",None),30013:("One Piece","ONE PIECE","MANGA",None)}
def m(i): return media(i,M[i][0],M[i][1],M[i][2],M[i][3],E.get(i))
class H(BaseHTTPRequestHandler):
    def log_message(self,*a): pass
    def do_POST(self):
        b=json.loads(self.rfile.read(int(self.headers['content-length']))); q=b['query']; v=b.get('variables') or {}
        d={}
        if 'SaveMediaListEntry' in q:
            i=v.get('mediaId') or v.get('id'); e=E.setdefault(i,{"id":i,"status":"CURRENT","score":0,"progress":0,"progressVolumes":0,"repeat":0,"updatedAt":1766200000})
            for k in ('status','progress','score'):
                if k in v: e[k]=v[k]
            d={"SaveMediaListEntry":{**e,"media":m(i)}}
        elif 'MediaListCollection' in q:
            L={}
            for i,e in E.items(): L.setdefault(e['status'],[]).append({**e,"media":m(i)})
            d={"MediaListCollection":{"lists":[{"name":s,"isCustomList":False,"status":s,"entries":x} for s,x in L.items()]}}
        elif 'Viewer' in q: d={"Viewer":{"id":7,"name":"tester","avatar":{"large":""},"siteUrl":"https://anilist.co/user/tester","donatorTier":0,"unreadNotificationCount":0,"options":{"profileColor":"blue"},"mediaListOptions":{"scoreFormat":"POINT_10","animeList":{"customLists":[],"advancedScoring":[],"advancedScoringEnabled":False}}}}
        elif 'Page(' in q or 'Page (' in q:
            w=(v.get('search') or '').lower(); d={"Page":{"pageInfo":{"hasNextPage":False,"total":3},"media":[m(i) for i in M if w and (w in M[i][0].lower() or w in M[i][1].lower())]}}
        elif 'Media(' in q or 'Media (' in q: d={"Media":m(v.get('id'))} if v.get('id') in M else {"Media":None}
        open(sys.argv[1],'a').write(re.sub(r'\s+',' ',q)[:90]+' | '+json.dumps(v,ensure_ascii=False)+'\n')
        r=json.dumps({"data":d}).encode(); self.send_response(200); self.send_header('content-type','application/json'); self.send_header('content-length',str(len(r))); self.end_headers(); self.wfile.write(r)
ThreadingHTTPServer(('127.0.0.1',8098),H).serve_forever()
