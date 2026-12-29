"""seedmail.py: letters of every kind for me@tubcal.test on GreenMail"""
import smtplib,io,datetime
from email.message import EmailMessage
from email.utils import format_datetime,make_msgid
from PIL import Image,ImageDraw
def pic(c,w=1200,h=800):
    im=Image.new('RGB',(w,h),c); d=ImageDraw.Draw(im)
    for i in range(8): d.ellipse((60+i*120,80+i*60,300+i*120,320+i*60),outline='white',width=8)
    b=io.BytesIO(); im.save(b,'JPEG',quality=85); return b.getvalue()
now=datetime.datetime.now(datetime.timezone.utc)
s=smtplib.SMTP('127.0.0.1',3025)
def mk(frm,subj,text,hrs=0,html=None,**h):
    m=EmailMessage(); m['From']=frm; m['To']='me@tubcal.test'; m['Subject']=subj; m['Date']=format_datetime(now-datetime.timedelta(hours=hrs)); m['Message-ID']=make_msgid(domain='tubcal.test')
    for k,v in h.items(): m[k.replace('_','-')]=v
    m.set_content(text)
    if html: m.add_alternative(html,subtype='html')
    return m
A='Anna <anna@tubcal.test>'
m=mk(A,'Prints and papers','Two of the prints, the list as a file, and the script I use.\n\nAnna',1)
m.add_attachment(pic('#53656f'),maintype='image',subtype='jpeg',filename='river.jpg')
m.add_attachment(pic('#7a5c48',800,1200),maintype='image',subtype='jpeg',filename='bridge at dusk.jpg')
m.add_attachment(b'item,count\npaper,12\nink,3\n',maintype='text',subtype='csv',filename='list.csv')
m.add_attachment(b'#!/bin/sh\necho hi\n',maintype='application',subtype='x-sh',filename='resize.sh')
s.send_message(m)
m=mk('The Paper Mill <letters@papermill.test>','Winter papers are in','See the site.',3,html='<h1>Winter papers</h1><p>Cotton rag in four weights, made this autumn.</p><p><img src="https://httpbin.org/image/jpeg" width="600"></p><p><a href="https://example.org/papers">See them all</a></p>',List_Unsubscribe='<http://127.0.0.1:8130/unsub?u=1>, <mailto:unsub@papermill.test>',List_Id='<letters.papermill.test>')
s.send_message(m)
m=mk('Library <noreply@library.test>','Your book is due on Friday','"The Printed Picture" is due on Friday 1 January. You can renew it twice.',5,Auto_Submitted='auto-generated')
s.send_message(m)
for i,(f,t) in enumerate([(A,'Shall we go on Saturday?'),('Me <me@tubcal.test>','Yes. The early train?'),(A,'The early one, at eight.')]):
    m=mk(f,('Re: ' if i else '')+'Trip to the coast',t,30-i)
    if i==0: root=m['Message-ID']
    else: m['In-Reply-To']=root; m['References']=root
    s.send_message(m)
s.quit()
