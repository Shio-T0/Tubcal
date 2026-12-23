# Draws the signs a move gets when a game is looked back at (`python3 draw.py`
# writes them beside this file): round, in the colours and with the marks chess.com
# made familiar, a little muted. And the cross over a mated king.
import math, os

OUT = os.path.dirname(os.path.abspath(__file__))
W = '#fdfbf6'

def dot(x, y, r=6.4): return f'<circle cx="{x}" cy="{y}" r="{r}" fill="{W}"/>'

def bang(x, k=1.0):
    a, b, top, end = 7.2 * k, 4.4 * k, 22, 59
    return (f'<path d="M{x-a} {top+a} A{a} {a} 0 0 1 {x+a} {top+a} L{x+b} {end-b} A{b} {b} 0 0 1 {x-b} {end-b} Z" fill="{W}"/>'
            + dot(x, 73, 6.6 * k))

def ask(x, k=1.0):
    p = lambda u, v: f'{x + (u - 50) * k:.2f} {v}'
    return (f'<path d="M{p(36.5, 36)} C{p(36.5, 27)} {p(42.5, 22.8)} {p(50, 22.8)} C{p(58, 22.8)} {p(63.5, 28)} {p(63.5, 35)} '
            f'C{p(63.5, 45)} {p(50.5, 46)} {p(50.5, 57)}" fill="none" stroke="{W}" stroke-width="{10.5 * (0.5 + k / 2):.2f}" stroke-linecap="round" stroke-linejoin="round"/>'
            + dot(round(x + 0.5 * k, 2), 73, 6.6 * (0.4 + 0.6 * k)))

def line(d, w=11): return f'<path d="{d}" fill="none" stroke="{W}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round"/>'

def star():
    pts = []
    for i in range(10):
        r = 30 if i % 2 == 0 else 13.6
        a = math.radians(-90 + 36 * i)
        pts.append(f'{50 + r * math.cos(a):.2f} {51.5 + r * math.sin(a):.2f}')
    return f'<path d="M{" L".join(pts)} Z" fill="{W}" stroke="{W}" stroke-width="4" stroke-linejoin="round"/>'

def thumb():
    return (f'<rect x="24" y="46" width="11.5" height="29" rx="3" fill="{W}"/>'
            f'<path d="M40 49 C46.5 43.5 49.5 36 50 27.5 C50.2 23.4 52.6 21.4 55.6 21.6 C60.6 22 62 27 61.4 32.4 C61 36.4 60 39.6 58.8 42.6 '
            f'L71.6 42.6 C76.4 42.6 79 46 78 50.2 L73.4 69 C72.4 73 69.6 75 65.6 75 L47.6 75 C44.6 75 42 74 40 72 Z" fill="{W}"/>')

def book():
    return (f'<path d="M47.4 33 C41 27.6 32 26 22.6 27.4 C21.4 27.6 20.6 28.4 20.6 29.8 L20.6 66 C20.6 67.6 21.6 68.4 23 68.2 C32 67 41 68.6 47.4 73.6 Z" fill="{W}"/>'
            f'<path d="M52.6 33 C59 27.6 68 26 77.4 27.4 C78.6 27.6 79.4 28.4 79.4 29.8 L79.4 66 C79.4 67.6 78.4 68.4 77 68.2 C68 67 59 68.6 52.6 73.6 Z" fill="{W}"/>')

SIGNS = {
    'brilliant': ('#2fa698', bang(36.5, .95) + bang(63.5, .95)),
    'great': ('#6a8fb4', bang(50, 1.12)),
    'best': ('#7ba552', star()),
    'excellent': ('#7ba552', thumb()),
    'good': ('#8ba676', line('M29.5 52.5 L44 67 L71.5 36')),
    'book': ('#b0906d', book()),
    'inaccuracy': ('#d9ac3c', ask(35, .84) + bang(68.5, .92)),
    'mistake': ('#d98a4a', ask(50, 1.12)),
    'miss': ('#d97568', line('M34.5 34.5 L65.5 65.5 M65.5 34.5 L34.5 65.5')),
    'blunder': ('#c94a3b', ask(32, .78) + ask(68, .78)),
    'forced': ('#8a9a86', line('M28 50 L70 50 M54 33.5 L71 50 L54 66.5', 10)),
}
for name, (colour, mark) in SIGNS.items():
    with open(os.path.join(OUT, name + '.svg'), 'w') as f:
        f.write('<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">'
                '<circle cx="50" cy="52.5" r="46.5" fill="#000000" fill-opacity=".22"/>'
                f'<circle cx="50" cy="49" r="46.5" fill="{colour}"/><g transform="translate(0 -1)">{mark}</g></svg>\n')

# two strokes of a brush, each heavier where it was set down
def stroke(x0, y0, x1, y1, w0, w1, bend):
    dx, dy = x1 - x0, y1 - y0
    l = math.hypot(dx, dy); nx, ny = -dy / l, dx / l
    mx, my = (x0 + x1) / 2 + nx * bend, (y0 + y1) / 2 + ny * bend
    m = (w0 + w1) / 2 * .92
    f = lambda x, y, s: f'{x + nx * s:.2f} {y + ny * s:.2f}'
    return (f'M{f(x0, y0, w0)} Q{f(mx, my, m)} {f(x1, y1, w1)} A{w1:.2f} {w1:.2f} 0 0 0 {f(x1, y1, -w1)} '
            f'Q{f(mx, my, -m)} {f(x0, y0, -w0)} A{w0:.2f} {w0:.2f} 0 0 0 {f(x0, y0, w0)} Z')

with open(os.path.join(OUT, 'cross.svg'), 'w') as f:
    a, b = stroke(21, 20, 80, 81, 6.6, 4.4, -2.5), stroke(80, 19, 20, 80, 6.2, 4.6, 2.5)
    f.write('<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100" viewBox="0 0 100 100">'
            f'<g fill="none" stroke="#2a0d08" stroke-opacity=".28" stroke-width="3"><path d="{a}"/><path d="{b}"/></g>'
            f'<g fill="#c23f30"><path d="{a}"/><path d="{b}"/></g></svg>\n')
