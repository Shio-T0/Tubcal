from matrix import *
import subprocess
for u,n in (('mira','Mira'),('tomas','Tomás Rivera'),('lena','Lena Okafor')): call('PUT',f'/profile/@{u}:localhost/displayname',{'displayname':n},tok(u))
M='@mira:localhost'
# a talk between two, not encrypted
r=call('POST','/createRoom',{'is_direct':True,'invite':[M],'preset':'trusted_private_chat'},tok('tomas'))['room_id']
# a group with a few people
g=call('POST','/createRoom',{'name':'Pottery on Thursdays','topic':'Kiln times, glazes and who brings the clay. Notes at https://example.org/pottery','invite':[M,'@lena:localhost'],'preset':'private_chat'},tok('tomas'))['room_id']
p=call('POST','/createRoom',{'name':'Garden club','topic':'Seeds, soil and slugs','visibility':'public','preset':'public_chat','room_alias_name':'garden'},tok('lena'))['room_id']
call('POST',f'/rooms/{g}/join',{},tok('lena'))
s=call('POST','/createRoom',{'name':'Neighbourhood','creation_content':{'type':'m.space'},'invite':[M],'preset':'private_chat'},tok('lena'))['room_id']
for x in (g,p): call('PUT',f'/rooms/{s}/state/m.space.child/{urllib.parse.quote(x)}',{'via':['localhost']},tok('lena'))
json.dump({'r':r,'g':g,'p':p,'s':s},open('rooms.json','w'))
print(r,g,p,s)
