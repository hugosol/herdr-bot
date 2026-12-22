"""Rebuild the small-size-first MCV favicon (Python 3 + Pillow).
Run: python scripts/generate-mcv-icon.py
Only favicon.svg and favicon.ico are generated. No network access.
"""
from collections import defaultdict
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "frontend/public"
OUT.mkdir(parents=True, exist_ok=True)

# Draw at the actual browser-tab size, not as a detailed illustration reduced
# afterwards. Every pixel is shared by SVG and all three ICO resolutions.
INK = "#202b36"
STEEL = "#667d87"
LIGHT = "#e9e5cd"
RED = "#df404b"
HOT = "#ff7868"
SHADE = "#9e2d43"
GLASS = "#7de2e5"
GOLD = "#f5c65c"

im = Image.new("RGBA", (16, 16))
d = ImageDraw.Draw(im)

# Oversized folded construction module. A squat side/three-quarter view uses
# more of the square than the old long diagonal silhouette.
d.polygon([(6, 2), (13, 2), (15, 4), (15, 11),
           (13, 13), (5, 13), (4, 11), (4, 4)], fill=INK)
d.rectangle((5, 5, 13, 10), fill=LIGHT)
d.rectangle((14, 5, 14, 10), fill=STEEL)
d.polygon([(5, 4), (6, 3), (12, 3), (14, 5), (5, 5)], fill=RED)
d.line([(6, 3), (12, 3)], fill=HOT)
d.rectangle((5, 6, 13, 6), fill=SHADE)

# One broad deployment brace instead of many straps, vents and rivets.
d.rectangle((10, 4, 11, 10), fill=STEEL)
d.rectangle((10, 4, 10, 9), fill=LIGHT)

# Exaggerated folded yellow lifting arm: a construction silhouette, not a gun.
d.rectangle((6, 0, 13, 2), fill=INK)
d.line([(7, 1), (12, 1)], fill=GOLD)
d.rectangle((6, 2, 7, 3), fill=INK)
d.point((7, 2), fill=GOLD)

# One big red cab and one wide windshield. No tiny lights or hoses.
d.polygon([(2, 6), (6, 6), (8, 8), (8, 12),
           (6, 14), (0, 12), (0, 8)], fill=INK)
d.rectangle((2, 7, 5, 7), fill=HOT)
d.rectangle((1, 8, 6, 11), fill=RED)
d.rectangle((2, 8, 5, 9), fill=GLASS)
d.rectangle((6, 8, 6, 11), fill=SHADE)
d.rectangle((1, 12, 6, 12), fill=LIGHT)

# Thick continuous crawler silhouette with only two broad tread highlights.
d.polygon([(8, 11), (14, 11), (15, 12), (15, 14),
           (14, 15), (6, 15), (5, 14), (5, 13)], fill=INK)
d.rectangle((7, 13, 9, 13), fill=STEEL)
d.rectangle((11, 13, 13, 13), fill=STEEL)
d.rectangle((1, 13, 3, 14), fill=INK)

frames = {size: im.resize((size, size), Image.Resampling.NEAREST)
          for size in (16, 32, 48)}
frames[48].save(OUT / "favicon.ico",
                sizes=[(16, 16), (32, 32), (48, 48)],
                append_images=[frames[16], frames[32]])

# Run-length SVG keeps the exact same 16px design sharp at any display scale.
runs = defaultdict(list)
for y in range(im.height):
    x = 0
    while x < im.width:
        rgba = im.getpixel((x, y))
        end = x + 1
        while end < im.width and im.getpixel((end, y)) == rgba:
            end += 1
        if rgba[3]:
            color = "#{:02x}{:02x}{:02x}".format(*rgba[:3])
            runs[color].append(f"M{x} {y}h{end-x}v1H{x}z")
        x = end

svg = ['<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" width="16" height="16" shape-rendering="crispEdges">',
       '<title>Pi-Argonauts — pixel mobile construction vehicle</title>']
svg.extend(f'<path fill="{color}" d="{"".join(paths)}"/>' for color, paths in runs.items())
svg.append("</svg>")
(OUT / "favicon.svg").write_text("\n".join(svg) + "\n", encoding="utf-8")
print(f"Generated MCV icons in {OUT}")
