#!/usr/bin/env python3
"""Draws the application icon (needs Pillow): a numbered glue tab on a cutting mat."""
import pathlib

from PIL import Image, ImageDraw

ROOT = pathlib.Path(__file__).resolve().parent.parent
S = 1024
im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(im)
d.rounded_rectangle((60, 60, 964, 964), 150, fill="#1f4a9c")
for k in range(1, 6):
    p = 60 + k * 151
    d.line((p, 60, p, 964), fill="#4f78c4", width=6)
    d.line((60, p, 964, p), fill="#4f78c4", width=6)
d.polygon([(150, 700), (874, 700), (730, 270), (294, 270)], fill="#cda36a")
d.polygon([(150, 700), (874, 700), (874, 860), (150, 860)], fill="#bd8f53")
for x in range(150, 874, 62):
    d.line((x, 700, min(x + 36, 874), 700), fill="#241a10", width=14)
d.line([(150, 700), (294, 270), (730, 270), (874, 700)], fill="#e8372a", width=20, joint="curve")
# The numeral, drawn like a stencil.
d.polygon([(520, 330), (585, 330), (585, 640), (500, 640), (500, 430), (440, 455), (440, 385)], fill="#241a10")
d.rectangle((490, 500, 600, 518), fill="#cda36a")
out = ROOT / "crates/cardboard-maker/assets"
im.save(out / "icon.ico", sizes=[(n, n) for n in (16, 24, 32, 48, 64, 128, 256)])
im.save(out / "icon.icns")
im.resize((256, 256), Image.LANCZOS).save(out / "icon.png")
