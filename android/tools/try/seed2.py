from matrix import *
from PIL import Image,ImageDraw
R=json.load(open('rooms.json'))
r,g=R['r'],R['g']
T='tomas';L='lena'
im=Image.effect_noise((900,1200),60).convert('RGB'); d=ImageDraw.Draw(im)
for i in range(12): d.ellipse((80+i*40,200+i*60,300+i*40,420+i*60),fill=(120+i*8,90+i*5,60+i*4))
im.save('pot.jpg',quality=80)
u=up(T,'pot.jpg','pot.jpg','image/jpeg')
text(T,r,'Hi Mira! Are you coming to the kiln on Thursday?')
text(T,r,'I can bring the grey clay, but somebody has to carry the wheel up the stairs.')
e=text(T,r,'The plan so far:\n\n1. Glaze at six\n2. Fire at eight',format='org.matrix.custom.html',formatted_body='<p>The plan so <b>far</b>:</p><ol><li>Glaze at six</li><li>Fire at eight</li></ol><p>See <a href="https://example.org/a">https://kiln.example.net/plan</a> and <code>kiln --cone 6</code></p>')
send(T,r,{'msgtype':'m.image','body':'pot.jpg','url':u,'info':{'w':900,'h':1200,'mimetype':'image/jpeg','size':os.path.getsize('pot.jpg')}})
text(T,r,'👍🎉')
text(T,r,'> hi\n\nAnd this one answers',**{'m.relates_to':{'m.in_reply_to':{'event_id':e}}})
for i in range(3):
    text(T if i%2 else L,g,['The kiln is free from five.','Good, I’ll book it. @mira do you want the small shelf?','There’s a new celadon glaze to try.'][i],**({'m.mentions':{'user_ids':['@mira:localhost']}} if i==1 else {}))
send(L,g,{'org.matrix.msc3381.poll.start':{'kind':'org.matrix.msc3381.poll.disclosed','max_selections':1,'question':{'org.matrix.msc1767.text':'Which evening suits you?'},'answers':[{'id':'a','org.matrix.msc1767.text':'Tuesday'},{'id':'b','org.matrix.msc1767.text':'Thursday'},{'id':'c','org.matrix.msc1767.text':'Saturday morning'}]},'org.matrix.msc1767.text':'Which evening suits you?'},'org.matrix.msc3381.poll.start')
send(L,g,{'msgtype':'m.location','body':'The studio','geo_uri':'geo:52.37,4.89'})
open('notes.txt','w').write('clay\n'); send(L,g,{'msgtype':'m.file','body':'Kiln notes.txt','url':up(L,'notes.txt','Kiln notes.txt','text/plain'),'info':{'mimetype':'text/plain','size':5}})
