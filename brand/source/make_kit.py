"""Builds the Wren logo kit: SVG masters, PNGs and ICO files.

All geometry lives here once. SVG gets exact arcs; PNGs are drawn from the same
numbers with sampled arcs at 8x and scaled down.
"""
import math
import pathlib
import sys

from PIL import Image, ImageDraw

OUT = pathlib.Path(sys.argv[1])

# Colours
INK = "#14132A"      # Night: dark backgrounds and the icon tile
VIOLET = "#9B8CFF"   # Nightsong violet: use on dark
DEEP = "#5B47D6"     # deep violet: use on light
PAPER = "#F4F2FF"    # light backgrounds
WHITE = "#FFFFFF"
BLACK = "#000000"

# ---------------------------------------------------------------- primitives
# Each shape: ("fill"|"hole", svg_path, polygon_points)

def arc_pts(cx, cy, r, a0, a1, n=None):
    """Points from angle a0 to a1 (degrees, y down), inclusive."""
    n = n or max(8, int(abs(a1 - a0) / 2))
    return [(cx + r * math.cos(math.radians(a0 + (a1 - a0) * i / n)),
             cy + r * math.sin(math.radians(a0 + (a1 - a0) * i / n))) for i in range(n + 1)]


def f(v):
    s = f"{v:.2f}".rstrip("0").rstrip(".")
    return "0" if s == "-0" else s


def circle(cx, cy, r, kind="fill"):
    d = f"M{f(cx - r)} {f(cy)}a{f(r)} {f(r)} 0 1 0 {f(2 * r)} 0a{f(r)} {f(r)} 0 1 0 {f(-2 * r)} 0z"
    return (kind, d, arc_pts(cx, cy, r, 0, 360, 180))


def poly(points):
    d = "M" + "L".join(f"{f(x)} {f(y)}" for x, y in points) + "z"
    return ("fill", d, list(points))


def capsule(p1, p2, r):
    dx, dy = p2[0] - p1[0], p2[1] - p1[1]
    ln = math.hypot(dx, dy)
    nx, ny = -dy / ln, dx / ln  # normal on the right of p1->p2
    a = (p1[0] + nx * r, p1[1] + ny * r)
    b = (p2[0] + nx * r, p2[1] + ny * r)
    c = (p2[0] - nx * r, p2[1] - ny * r)
    e = (p1[0] - nx * r, p1[1] - ny * r)
    ang = math.degrees(math.atan2(ny, nx))
    d = (f"M{f(a[0])} {f(a[1])}L{f(b[0])} {f(b[1])}A{f(r)} {f(r)} 0 0 0 {f(c[0])} {f(c[1])}"
         f"L{f(e[0])} {f(e[1])}A{f(r)} {f(r)} 0 0 0 {f(a[0])} {f(a[1])}z")
    pts = [a] + arc_pts(*p2, r, ang, ang - 180) + arc_pts(*p1, r, ang + 180, ang)
    return ("fill", d, pts)


def ring_arc(cx, cy, ro, ri, a0, a1):
    """A thick arc from a0 to a1 (degrees, y down; a1 > a0 means clockwise on screen)."""
    sweep = 1 if a1 > a0 else 0
    large = 1 if abs(a1 - a0) > 180 else 0
    p = lambda r, a: (cx + r * math.cos(math.radians(a)), cy + r * math.sin(math.radians(a)))
    o0, o1, i1, i0 = p(ro, a0), p(ro, a1), p(ri, a1), p(ri, a0)
    d = (f"M{f(o0[0])} {f(o0[1])}A{f(ro)} {f(ro)} 0 {large} {sweep} {f(o1[0])} {f(o1[1])}"
         f"L{f(i1[0])} {f(i1[1])}A{f(ri)} {f(ri)} 0 {large} {1 - sweep} {f(i0[0])} {f(i0[1])}z")
    pts = arc_pts(cx, cy, ro, a0, a1) + arc_pts(cx, cy, ri, a1, a0)
    return ("fill", d, pts)


def ring_cut(cx, cy, ro, ri, ao0, ao1, ai0, ai1):
    """Thick arc whose two ends may sit at different outer and inner angles.
    Outer edge runs ao0 -> ao1, inner edge runs back ai1 -> ai0."""
    p = lambda r, a: (cx + r * math.cos(math.radians(a)), cy + r * math.sin(math.radians(a)))
    o0, o1, i1, i0 = p(ro, ao0), p(ro, ao1), p(ri, ai1), p(ri, ai0)
    so, lo = int(ao1 > ao0), int(abs(ao1 - ao0) > 180)
    si, li = int(ai0 > ai1), int(abs(ai0 - ai1) > 180)
    d = (f"M{f(o0[0])} {f(o0[1])}A{f(ro)} {f(ro)} 0 {lo} {so} {f(o1[0])} {f(o1[1])}"
         f"L{f(i1[0])} {f(i1[1])}A{f(ri)} {f(ri)} 0 {li} {si} {f(i0[0])} {f(i0[1])}z")
    return ("fill", d, arc_pts(cx, cy, ro, ao0, ao1) + arc_pts(cx, cy, ri, ai1, ai0))


def rect(x0, y0, x1, y1):
    return poly([(x0, y0), (x1, y0), (x1, y1), (x0, y1)])


# ---------------------------------------------------------------- the mark
# 256 box. Body: circle. Tail: capsule leaning back 15 degrees from upright.
# Beak: triangle whose base sits inside the body. Eye: a hole.

def symbol(small=False):
    cx, cy, r = 128, 158, 62
    tr = 18 if small else 16                     # half the tail width
    p1 = (170, 150)                              # tail base, inside the body
    ln = 108 if small else 112
    p2 = (p1[0] + ln * math.sin(math.radians(15)), p1[1] - ln * math.cos(math.radians(15)))
    beak = [(80, 121), (38, 138), (73, 157)] if small else [(78, 122), (42, 138), (73, 155)]
    shapes = [circle(cx, cy, r), poly(beak), capsule(p1, p2, tr)]
    if not small:
        shapes.append(circle(104, 134, 10, "hole"))
    return shapes

# ---------------------------------------------------------------- the name
# Lowercase "wren", baseline y=0, x-height 100, verticals 22, e bar 18.

def wordmark():
    t = 22
    s = []
    # w: four slanted strokes
    s += [poly([(0, -100), (24, -100), (50, 0), (26, 0)]),
          poly([(26, 0), (50, 0), (72, -72), (48, -72)]),
          poly([(48, -72), (72, -72), (94, 0), (70, 0)]),
          poly([(70, 0), (94, 0), (120, -100), (96, -100)])]
    # r: stem + quarter arch
    x = 134
    s += [rect(x, -100, x + t, 0), ring_arc(x + 50, -50, 50, 28, 180, 270), rect(x + 48, -100, x + 56, -78)]  # overlaps the arch: no seam
    # e: ring open at lower right, plus bar
    x = 194
    # The ring's upper end is cut flat along the bar's bottom edge (y = -41),
    # so the bar ends hidden inside the ring on both sides.
    ao = math.degrees(math.asin(9 / 50))
    ai = math.degrees(math.asin(9 / 28))
    s += [ring_cut(x + 50, -50, 50, 28, ao, -325, ai, -325), rect(x + 20, -59, x + 90, -41)]
    # n: stem + half arch + right stem
    x = 308
    s += [rect(x, -100, x + t, 0), ring_arc(x + 50, -50, 50, 28, 180, 360), rect(x + 78, -52, x + 100, 0)]  # overlaps the arch: no seam
    return s  # width 408


WORD_W = 408

# ---------------------------------------------------------------- output

def svg(shapes, w, h, color, bg=None, extra=""):
    body = []
    if bg:
        body.append(bg)
    fills = [d for k, d, _ in shapes if k == "fill"]
    holes = [d for k, d, _ in shapes if k == "hole"]
    if holes:
        # Holes only cut the body circle (the first shape).
        body.append(f'<path fill="{color}" fill-rule="evenodd" d="{fills[0]}{"".join(holes)}"/>')
        fills = fills[1:]
    for d in fills:
        body.append(f'<path fill="{color}" d="{d}"/>')
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {f(w)} {f(h)}">'
            + extra + "".join(body) + "</svg>\n")


def group_svg(parts, w, h, color, bg=""):
    """parts: list of (shapes, dx, dy, scale)."""
    inner = []
    for shapes, dx, dy, s in parts:
        g = svg(shapes, 1, 1, color)
        g = g[g.index(">") + 1:g.rindex("</svg>")]
        inner.append(f'<g transform="translate({f(dx)} {f(dy)}) scale({f(s)})">{g}</g>')
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {f(w)} {f(h)}">{bg}{"".join(inner)}</svg>\n'


def png(parts, w, h, size_w, color, bg=None, radius=0, path=None):
    ss = 8
    scale = size_w / w
    W, H = round(w * scale * ss), round(h * scale * ss)
    mask = Image.new("L", (W, H), 0)
    dr = ImageDraw.Draw(mask)
    for shapes, dx, dy, s in parts:
        for kind in ("fill", "hole"):
            for k, _, pts in shapes:
                if k == kind:
                    dr.polygon([((x * s + dx) * scale * ss, (y * s + dy) * scale * ss) for x, y in pts],
                               fill=255 if kind == "fill" else 0)
    size = (round(w * scale), round(h * scale))
    mask = mask.resize(size, Image.LANCZOS)
    rgb = tuple(int(color[i:i + 2], 16) for i in (1, 3, 5))
    img = Image.new("RGBA", size, rgb + (0,))
    if bg:
        tile = Image.new("L", (W, H), 0)
        ImageDraw.Draw(tile).rounded_rectangle((0, 0, W - 1, H - 1), radius=radius * scale * ss, fill=255)
        tile = tile.resize(size, Image.LANCZOS)
        bgc = tuple(int(bg[i:i + 2], 16) for i in (1, 3, 5))
        base = Image.new("RGBA", size, bgc + (0,))
        base.putalpha(tile)
        fg = Image.new("RGBA", size, rgb + (255,))
        base.paste(fg, (0, 0), mask)
        img = base
    else:
        img.putalpha(mask)
    if path:
        img.save(path)
    return img


def main():
    svgdir, pngdir, webdir = OUT / "svg", OUT / "png", OUT / "web"
    for d in (svgdir, pngdir, webdir):
        d.mkdir(parents=True, exist_ok=True)

    big, small, word = symbol(), symbol(small=True), wordmark()

    # Symbol
    for name, color in (("black", BLACK), ("white", WHITE), ("violet", VIOLET), ("deep-violet", DEEP)):
        (svgdir / f"wren-symbol-{name}.svg").write_text(group_svg([(big, 0, 0, 1)], 256, 256, color))
    (svgdir / "wren-symbol-small-black.svg").write_text(group_svg([(small, 0, 0, 1)], 256, 256, BLACK))

    # Wordmark alone: padded box 0..408 x 0..140 (x-height 100, baseline at 120)
    for name, color in (("black", BLACK), ("white", WHITE), ("deep-violet", DEEP)):
        (svgdir / f"wren-wordmark-{name}.svg").write_text(group_svg([(word, 0, 120, 1)], 408, 140, color))

    # Horizontal lockup: symbol 256 tall; word baseline on the bottom of the body (y 220),
    # gap between beak... and word = one tail width (32).
    hz = [(big, 0, 0, 1), (word, 256, 220, 1)]
    HZ_W = 256 + WORD_W + 16
    # Stacked: symbol on top, word centred under it.
    # Stacked: word at 0.8 size (x-height 80), one gap of 36 under the body.
    ST_W = WORD_W * 0.8
    st = [(big, (ST_W - 256) / 2, 0, 1), (word, 0, 336, 0.8)]
    ST_H = 352
    for name, color in (("black", BLACK), ("white", WHITE), ("deep-violet", DEEP), ("violet", VIOLET)):
        (svgdir / f"wren-horizontal-{name}.svg").write_text(group_svg(hz, HZ_W, 256, color))
        (svgdir / f"wren-stacked-{name}.svg").write_text(group_svg(st, ST_W, ST_H, color))

    # App icon: night tile with a violet mark. Corner radius 56 of 256.
    tile = f'<rect width="256" height="256" rx="56" fill="{INK}"/>'
    icon_parts = [(big, 24, 22, 0.8125)]       # mark scaled into the tile, optically centred
    icon_small = [(small, 16, 14, 0.875)]
    (svgdir / "wren-app-icon.svg").write_text(group_svg(icon_parts, 256, 256, VIOLET, tile))
    (svgdir / "wren-app-icon-small.svg").write_text(group_svg(icon_small, 256, 256, VIOLET, tile))

    # PNGs
    for sz in (16, 24, 32, 48, 64, 128, 256, 512, 1024):
        parts = icon_small if sz <= 32 else icon_parts
        png(parts, 256, 256, sz, VIOLET, INK, 56, pngdir / f"wren-app-icon-{sz}.png")
    for name, color in (("black", BLACK), ("white", WHITE), ("violet", VIOLET), ("deep-violet", DEEP)):
        png([(big, 0, 0, 1)], 256, 256, 512, color, path=pngdir / f"wren-symbol-{name}-512.png")
        png(hz, HZ_W, 256, 1360, color, path=pngdir / f"wren-horizontal-{name}-1360.png")
        png(st, ST_W, ST_H, 653, color, path=pngdir / f"wren-stacked-{name}-653.png")

    # Windows .ico (app) and favicon
    ico_imgs = [png(icon_small if s <= 32 else icon_parts, 256, 256, s, VIOLET, INK, 56) for s in (16, 24, 32, 48, 64, 128, 256)]
    ico_imgs[-1].save(OUT / "ico" / "wren.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)], append_images=ico_imgs[:-1])
    fav = [png(icon_small, 256, 256, s, VIOLET, INK, 56) for s in (16, 32, 48)]
    fav[-1].save(webdir / "favicon.ico", sizes=[(16, 16), (32, 32), (48, 48)], append_images=fav[:-1])
    (webdir / "favicon.svg").write_text(group_svg(icon_small, 256, 256, VIOLET, tile))
    png(icon_parts, 256, 256, 180, VIOLET, INK, 0, webdir / "apple-touch-icon.png")
    png(icon_parts, 256, 256, 192, VIOLET, INK, 56, webdir / "icon-192.png")
    png(icon_parts, 256, 256, 512, VIOLET, INK, 56, webdir / "icon-512.png")
    (webdir / "site.webmanifest").write_text(
        '{\n  "name": "Wren",\n  "short_name": "Wren",\n  "icons": [\n'
        '    {"src": "icon-192.png", "sizes": "192x192", "type": "image/png"},\n'
        '    {"src": "icon-512.png", "sizes": "512x512", "type": "image/png"}\n  ],\n'
        f'  "theme_color": "{INK}",\n  "background_color": "{INK}"\n}}\n')
    (webdir / "head-snippet.html").write_text(
        '<link rel="icon" href="/favicon.ico" sizes="any">\n'
        '<link rel="icon" href="/favicon.svg" type="image/svg+xml">\n'
        '<link rel="apple-touch-icon" href="/apple-touch-icon.png">\n'
        '<link rel="manifest" href="/site.webmanifest">\n'
        f'<meta name="theme-color" content="{INK}">\n')
    print("done")


if __name__ == "__main__":
    main()
