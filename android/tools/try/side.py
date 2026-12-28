"""side.py OUT.png A.png…: pictures side by side"""
import sys
from PIL import Image
a=[Image.open(f) for f in sys.argv[2:]]
c=Image.new('RGB',(sum(x.width for x in a)+10*len(a),max(x.height for x in a))); x=0
for i in a: c.paste(i,(x,0)); x+=i.width+10
c.save(sys.argv[1])
