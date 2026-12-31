"""Turns a month's painting (ink and one red on white, 1536 × 1024) into the two
layers the calendar draws, so that each takes the theme's own colour:

    uv run --no-project --with pillow --with numpy python leaves.py FOLDER_OF_m01…m12

mNN-ink.png and mNN-red.png hold only how much there is of each pigment.
"""
import sys
from pathlib import Path

import numpy as np
from PIL import Image

HERE = Path(__file__).parent
# how much red the red pigment leaves in the light, and how much of the rest
RED, REST = 0.90, 0.13

for n in range(1, 13):
    src, = Path(sys.argv[1]).rglob(f"m{n:02}.png")
    p = np.asarray(Image.open(src).convert("RGB"), dtype=float) / 253
    p = np.clip(p, 0.001, 1)
    r, rest = p[..., 0], p[..., 1:].mean(axis=2)
    q = np.clip(rest / r, 0, 1)
    red = np.clip((1 - q) / ((1 - REST) - (1 - RED) * q), 0, 1)
    ink = np.clip(1 - r / (1 - (1 - RED) * red), 0, 1)
    # the grain of the ground goes
    red = np.clip((red - 0.05) / 0.95, 0, 1)
    ink = np.clip((ink - 0.025) / 0.975, 0, 1)
    # the left third is empty; what's there of it runs out softly
    x = np.arange(p.shape[1])
    ease = np.clip((x - 500) / 90, 0, 1)
    for name, layer in (("ink", ink), ("red", red)):
        a = Image.fromarray((layer * ease * 255).astype("uint8")).crop((500, 0, 1536, 1024)).resize((648, 640), Image.LANCZOS)
        out = Image.merge("LA", (Image.new("L", a.size, 255), a))
        out.save(HERE / f"m{n:02}-{name}.png", optimize=True)
