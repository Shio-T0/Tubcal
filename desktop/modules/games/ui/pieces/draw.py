# Draws the chess pieces: `python3 draw.py` writes the 24 files beside it, each
# piece in bone and in ink, by day and in the evening. A piece is its silhouette
# (the left half mirrored, except the knight's) and a few lines on it; the edge
# is a little heavier on the shadow side, like a brush line.
import os, re

OUT = os.path.dirname(os.path.abspath(__file__))
LOOKS = {
    'day-white': dict(LINE='#4b4a48', FILL='#fbf8f1', SHADE='#c9c1b2', LIGHT='#ffffff', INNER='#6d6a64', UNDER='.20'),
    'day-black': dict(LINE='#1b1c1f', FILL='#3d3f44', SHADE='#26272a', LIGHT='#75777d', INNER='#8f8d88', UNDER='.26'),
    'night-white': dict(LINE='#1a1b1d', FILL='#e4dfd4', SHADE='#a8a296', LIGHT='#f8f5ee', INNER='#6b675f', UNDER='.42'),
    'night-black': dict(LINE='#85827b', FILL='#1f2023', SHADE='#131416', LIGHT='#4a4c51', INNER='#77746e', UNDER='.42'),
}

def mirror(d):
    """Mirror an absolute M/L/C/Q/Z left-half path about x=50 and join it: from the
    top middle down the left side to the base middle, then back up the right."""
    toks = re.findall(r'[MLCQ]|-?\d+\.?\d*', d)
    segs, i, cmd, cur = [], 0, None, None
    while i < len(toks):
        if toks[i] in 'MLCQ': cmd = toks[i]; i += 1
        n = {'M': 1, 'L': 1, 'C': 3, 'Q': 2}[cmd]
        pts = [(float(toks[i + 2 * k]), float(toks[i + 2 * k + 1])) for k in range(n)]
        i += 2 * n
        if cmd == 'M': cur = pts[0]; start = cur
        else: segs.append((cmd, cur, pts)); cur = pts[-1]
    f = lambda p: f'{p[0]:g} {p[1]:g}'
    out = 'M' + f(start) + ''.join(c + ' '.join(f(p) for p in pts) for c, _, pts in segs)
    for c, a, pts in reversed(segs):
        chain = [a] + pts
        chain = [(100 - x, y) for x, y in chain][::-1][1:]
        out += c + ' '.join(f(p) for p in chain)
    return out + 'Z'

P = {}
# each: list of closed shapes (union), and lines drawn over them
P['pawn'] = dict(
  shapes=[
    mirror('M50 17 C42.2 17 36.4 22.8 36.4 30 C36.4 34.4 38.6 38.2 42 40.6 L50 42'),
    mirror('M50 39 L38.6 40.2 C35.4 40.6 34.6 44.6 37.4 45.8 L43 47.4 C42.6 57.5 38.4 64.4 32.4 70.2 C29.4 73.2 27.8 76 27.6 79.4 L26.8 80 C23.4 80.6 22.6 82.4 22.6 85.4 L22.6 88 C22.6 89.4 23.6 90.4 25 90.4 L50 90.4'),
  ],
  lines=['M41.6 46.9 C46.6 48.1 53.4 48.1 58.4 46.9', 'M28.4 79.6 C38 82.2 62 82.2 71.6 79.6'],
)
P['rook'] = dict(
  shapes=[
    mirror('M50 22.6 L44.6 22.6 L44.6 18.4 C44.6 17.4 44 16.8 43 16.8 L36.6 16.8 C35.6 16.8 35 17.4 35 18.4 L35 22.6 L31.6 22.6 L31.6 18.4 C31.6 17.4 31 16.8 30 16.8 L27.4 16.8 C26.2 16.8 25.6 17.4 25.6 18.6 L26.4 31.6 C26.5 33 27.4 34 28.6 34.4 L33.6 36.2 C34 50 32.6 60 28.8 69 C27.4 72.4 26.4 75.6 26.2 79 L25 79.7 C21.6 80.4 20.8 82.2 20.8 85.2 L20.8 88 C20.8 89.4 21.8 90.4 23.2 90.4 L50 90.4'),
  ],
  lines=['M27.6 33.6 C38 36.6 62 36.6 72.4 33.6', 'M27 79.4 C38 82 62 82 73 79.4', 'M33.6 40.4 C42 42.2 58 42.2 66.4 40.4'],
)
P['bishop'] = dict(
  shapes=[
    mirror('M50 9.4 C47 9.4 44.8 11.6 44.8 14.4 C44.8 16.2 45.7 17.7 47.1 18.6 L50 19.6'),
    mirror('M50 16.6 C44.4 20.4 35 29.8 35 39.4 C35 44.2 37.4 47.8 41 50 L50 51.6'),
    mirror('M50 47.8 L38.4 49.2 C35.2 49.7 34.6 53.6 37.4 54.7 L43.2 56.4 C42.8 63 39 68 33 72 C29.8 74.2 28 76.6 27.6 79.6 L26.4 80 C23 80.6 22.2 82.4 22.2 85.4 L22.2 88 C22.2 89.4 23.2 90.4 24.6 90.4 L50 90.4'),
  ],
  lines=['M41.8 55.9 C46.8 57.2 53.2 57.2 58.2 55.9', 'M28.4 79.6 C38 82.2 62 82.2 71.6 79.6', 'M59.4 26.6 C56.8 30.4 54.2 34.2 52 38'],
)
P['queen'] = dict(
  shapes=[
    mirror('M50 7.6 C47.4 7.6 45.4 9.5 45.4 12 C45.4 13.9 46.6 15.4 48.2 16.1 L50 16.6'),
    mirror('M50 15.6 C47.4 15.6 46 17.4 45.2 20.2 C44.4 23 42.6 23.4 41.2 21.4 L38.4 17.4 C37.4 16 35.4 16.4 35 18.2 L34 22.4 C33.6 24.4 31.8 24.8 30.4 23.6 L27.6 21.4 C26 20.2 24 21.6 24.6 23.6 L33.4 44.8 L50 46.6'),
    mirror('M50 42.6 L34.6 43.8 C31.2 44.2 30.8 48.2 33.6 49.2 L40.6 51.2 C40.8 60 38.2 66.4 32.2 71.4 C29 74 27 76.4 26.6 79.4 L25.4 79.9 C22 80.6 21.2 82.4 21.2 85.4 L21.2 88 C21.2 89.4 22.2 90.4 23.6 90.4 L50 90.4'),
  ],
  lines=['M32 44.2 C40 46.2 60 46.2 68 44.2', 'M39.4 50.8 C45.6 52.2 54.4 52.2 60.6 50.8', 'M27.4 79.6 C38 82.2 62 82.2 72.6 79.6'],
)
P['king'] = dict(
  shapes=[
    'M47.4 4.8 L52.6 4.8 L52.1 9.4 L56.8 8.9 L56.8 14.1 L52.1 13.6 L52.9 20.4 L47.1 20.4 L47.9 13.6 L43.2 14.1 L43.2 8.9 L47.9 9.4 Z',
    mirror('M50 18.4 C45.4 18.4 42.6 20 41.6 22.2 L31.2 24.4 C29 24.9 28 26.8 28.6 28.8 L34.6 44.8 L50 46.6'),
    mirror('M50 42.6 L34.6 43.8 C31.2 44.2 30.8 48.2 33.6 49.2 L40.6 51.2 C40.8 60 38.2 66.4 32.2 71.4 C29 74 27 76.4 26.6 79.4 L25.4 79.9 C22 80.6 21.2 82.4 21.2 85.4 L21.2 88 C21.2 89.4 22.2 90.4 23.6 90.4 L50 90.4'),
  ],
  lines=['M32 44.2 C40 46.2 60 46.2 68 44.2', 'M39.4 50.8 C45.6 52.2 54.4 52.2 60.6 50.8', 'M27.4 79.6 C38 82.2 62 82.2 72.6 79.6', 'M36.4 27 C43 28.6 57 28.6 63.6 27'],
)
P['knight'] = dict(
  shapes=[
    # facing left: ears, forehead, nose, jaw, chest; the mane down the back
    'M45.2 11.4 C46.6 9.6 48.6 10.4 49 12.4 L50 16.2 C63 18.6 72.6 30 74.2 45.6 C75.2 56 73.6 64 72.4 70 C71.6 74 72 76.8 73 79.4 L27.4 79.4 C27.6 71 32.2 65 38.4 59.6 C43 55.6 46.4 52 47 46.8 C42.6 49.6 38 50.2 34.6 52.4 C32.4 53.8 31.4 56.2 29 56.6 C26.8 57 25.4 55.6 23.8 55.4 C21.4 55 19.6 53 19.2 50.6 C18.8 48.2 19.6 46 21 43.8 L30.4 29.6 C31.4 26.4 32.4 23.8 35 21.4 L38.2 18.8 L38 13 C38 10.8 40.4 10 41.8 11.6 L43.6 13.8 Z',
    mirror('M50 77 L27.4 78.6 L25.8 79.8 C22.4 80.6 21.6 82.4 21.6 85.4 L21.6 88 C21.6 89.4 22.6 90.4 24 90.4 L50 90.4'),
  ],
  lines=['M27.6 79.6 C38 82.2 62 82.2 72.4 79.6', 'M50.4 21.4 C60 24.6 66 33.4 67.4 45 C68.2 53 67.4 60 66.2 66',
         'M23.4 49.2 C24.4 47.8 25.6 47.4 26.8 47.6'],
  dots=[('M36.2 30.6 C37.8 28.4 41 28.4 42.6 30.2 C41 32.4 38 32.8 36.2 30.6 Z')],
)

T = '''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
<defs>
<filter id="b" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="2.6"/></filter>
<filter id="c" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="1.2"/></filter>
<mask id="i" maskUnits="userSpaceOnUse" x="0" y="0" width="100" height="100"><g fill="#fff">{shapes}</g></mask>
<mask id="r" maskUnits="userSpaceOnUse" x="0" y="0" width="100" height="100"><rect width="100" height="100" fill="#fff"/><g fill="#000" transform="translate(-9 -2.4)" filter="url(#b)">{shapes}</g></mask>
<mask id="l" maskUnits="userSpaceOnUse" x="0" y="0" width="100" height="100"><rect width="100" height="100" fill="#fff"/><g fill="#000" transform="translate(4 1.8)" filter="url(#c)">{shapes}</g></mask>
</defs>
<ellipse cx="54" cy="90.6" rx="33" ry="4.4" fill="#000" fill-opacity="UNDER" filter="url(#b)"/>
<g fill="LINE" stroke="LINE" stroke-width="2.5" stroke-linejoin="round">{shapes}</g>
<g transform="translate(0.75 0.85)" fill="LINE" stroke="LINE" stroke-width="2.5" stroke-linejoin="round">{shapes}</g>
<g fill="FILL">{shapes}</g>
<g mask="url(#i)">
<rect width="100" height="100" fill="SHADE" mask="url(#r)"/>
<rect width="100" height="100" fill="LIGHT" mask="url(#l)"/>
<g fill="none" stroke="INNER" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">{lines}</g>
<g fill="INNER">{dots}</g>
</g>
</svg>
'''
for look, tones in LOOKS.items():
    for name, p in P.items():
        path = lambda ds: ''.join(f'<path d="{d}"/>' for d in ds)
        svg = T.format(shapes=path(p['shapes']), lines=path(p['lines']), dots=path(p.get('dots', [])))
        for k, v in tones.items():
            svg = svg.replace(f'"{k}"', f'"{v}"')
        with open(f'{OUT}/{look}-{name}.svg', 'w') as f:
            f.write(svg)
