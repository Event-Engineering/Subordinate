"""Subordinate logo: the Event Engineering four-square mark, with the bottom row turned into two
subtitle lines and one square dimmed (the subordinate). Writes the SVG, PNGs, the macOS .icns
and the Windows .ico. Needs Pillow; run from anywhere:  python3 assets/logo/make_logo.py
"""
import os
import subprocess
import tempfile

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
RED = "#C2272D"
DIM = "#3A3C40"
TEXT = "#F2F3F5"
TILE = "#141414"
EDGE = "#303133"

# EE mark proportions: square 47.95, gap 7.81 of 103.71
SQ = 47.95 / 103.71


def geometry(size=1024, inset=100):
    """Shapes in a size×size canvas: (kind, x0, y0, x1, y1, colour[, radius])."""
    tile = size - 2 * inset
    c = tile * 0.63  # content block
    sq = c * SQ
    gap = c - 2 * sq
    ox = inset + (tile - c) / 2
    oy = ox
    bar_h = (sq - gap) / 2
    shapes = [
        ("rrect", inset, inset, size - inset, size - inset, TILE, tile * 0.225),
        ("rect", ox, oy, ox + sq, oy + sq, RED),
        ("rect", ox + sq + gap, oy, ox + c, oy + sq, DIM),
        ("rect", ox, oy + sq + gap, ox + c, oy + sq + gap + bar_h, TEXT),
        ("rect", ox, oy + sq + 2 * gap + bar_h, ox + c * 0.66, oy + c, TEXT),
    ]
    return shapes


def svg(size=1024, inset=100):
    out = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}">']
    for s in geometry(size, inset):
        kind, x0, y0, x1, y1, col = s[:6]
        r = f' rx="{s[6]:.1f}"' if kind == "rrect" else ""
        stroke = f' stroke="{EDGE}" stroke-width="{size / 170:.1f}"' if kind == "rrect" else ""
        out.append(f'  <rect x="{x0:.1f}" y="{y0:.1f}" width="{x1 - x0:.1f}" height="{y1 - y0:.1f}"{r} fill="{col}"{stroke}/>')
    out.append("</svg>")
    return "\n".join(out) + "\n"


def render(px, inset_frac):
    ss = 4  # supersample for clean edges
    big = px * ss
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    for s in geometry(big, big * inset_frac):
        kind, x0, y0, x1, y1, col = s[:6]
        if kind == "rrect":
            d.rounded_rectangle([x0, y0, x1, y1], radius=s[6], fill=col, outline=EDGE, width=max(1, round(big / 170)))
        else:
            d.rectangle([round(x0), round(y0), round(x1) - 1, round(y1) - 1], fill=col)
    return img.resize((px, px), Image.LANCZOS)


def main():
    mac_inset = 100 / 1024  # macOS icon grid: artwork inset, room for the shadow
    full_inset = 24 / 1024  # Windows and in-window icons: nearly full bleed
    with open(os.path.join(HERE, "subordinate.svg"), "w") as f:
        f.write(svg(1024, 100))
    render(1024, mac_inset).save(os.path.join(HERE, "subordinate-1024.png"))
    window = render(256, full_inset)
    window.save(os.path.join(HERE, "subordinate-256.png"))
    # raw RGBA for the window icon, so the app needs no PNG decoder
    with open(os.path.join(HERE, "subordinate-256.rgba"), "wb") as f:
        f.write(window.tobytes())
    render(256, full_inset).save(os.path.join(HERE, "subordinate.ico"), sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    with tempfile.TemporaryDirectory() as t:
        iconset = os.path.join(t, "Subordinate.iconset")
        os.mkdir(iconset)
        for base in [16, 32, 128, 256, 512]:
            render(base, mac_inset).save(os.path.join(iconset, f"icon_{base}x{base}.png"))
            render(base * 2, mac_inset).save(os.path.join(iconset, f"icon_{base}x{base}@2x.png"))
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", os.path.join(HERE, "Subordinate.icns")], check=True)
    print("wrote", sorted(os.listdir(HERE)))


if __name__ == "__main__":
    main()
