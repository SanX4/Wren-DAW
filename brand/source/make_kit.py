"""Draws the Wren logo kit: SVG masters, PNGs, icons, installer pictures.

Usage: python make_kit.py <output folder> <msedge.exe>
Needs only Python, Node 22+ and Microsoft Edge (it turns the SVGs into PNGs).
The output folder gets the same folders as the repository, so it can be copied over it.
"""
import json, pathlib, struct, subprocess, sys

HERE = pathlib.Path(__file__).resolve().parent
OUT, EDGE = pathlib.Path(sys.argv[1]).resolve(), sys.argv[2]
SVG = OUT / 'brand/svg'
NIGHT, PAPER, VIOLET, DEEP = '#14132A', '#F4F2FF', '#9B8CFF', '#5B47D6'

# ------------------------------------------------------------- the mark
# Drawn on 256 x 256. The body is a guitar pick, point down; the wing and raised tail are one leaf.
TOP = 'M34 61C33 46 42 38 56 40C84 44 106 60 117 82'
SIDE = 'C70 200 36 130 34 61z'
HEAD = 'C143 68 160 62 181 64C200 66 212 76 216.5 90Q218 95.5 223 98.5L234 104.5Q241 108.5 234 112.5L223 118Q219 120.5 218.5 125C211 170 175 212 141 230'
EYE = 'M173.5 100a9.5 9.5 0 1 0 19 0a9.5 9.5 0 1 0-19 0z'
FULL = dict(
    whole=TOP + 'Q122 92 129 84' + HEAD + 'Q130 236 119 229' + SIDE,
    leaf=TOP + 'Q119.5 87 122.5 87.5C152 137 154 188 124 231.5Q121.5 230.6 119 229' + SIDE,
    body='M122.5 87.5Q125.5 88 129 84' + HEAD + 'Q132.5 234.6 124 231.5L121 228L90 140z', eye=EYE)
# The small cut, for 48 px and under: no eye, fuller tail and beak.
STOP = 'M24 60C23 41 35 30 52 32C84 36 107 53 119 77'
SSIDE = 'C64 202 26 130 24 60z'
SHEAD = 'C146 62 162 56 182 58C203 60 216 71 220.5 86Q222 91 227 94L241 102Q251 108 241 114L228 121Q223 124 222.5 129C214 174 177 218 143 235'
SMALL = dict(
    whole=STOP + 'Q124 87 131 79' + SHEAD + 'Q130 242 117 234' + SSIDE,
    leaf=STOP + 'Q121.5 82 124.5 82.5C156 136 158 192 124 237.2Q120.5 236.2 117 234' + SSIDE,
    body='M124.5 82.5Q127.5 83 131 79' + SHEAD + 'Q133.5 240.1 124 237.2L120 233L88 140z', eye='')

def grad(i, x1, y1, x2, y2, a, b):
    return (f'<linearGradient id="{i}" gradientUnits="userSpaceOnUse" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">'
            f'<stop stop-color="{a}"/><stop offset="1" stop-color="{b}"/></linearGradient>')
DARK = grad('l', 40, 40, 140, 230, '#DCD6FF', '#9B8CFF') + grad('d', 200, 60, 130, 230, '#A698FF', '#6A56E0')
LIGHT = grad('l', 40, 40, 140, 230, '#A193FF', '#7461EA') + grad('d', 200, 60, 130, 230, '#5F4BDB', '#3D2BA8')
TILE = grad('n', 128, 0, 128, 256, '#38325A', '#1F1B30')

def mark(color=None, small=False):
    c = SMALL if small else FULL
    if color:
        return f'<path fill="{color}" fill-rule="evenodd" d="{c["whole"] + c["eye"]}"/>'
    return f'<path fill="url(#d)" fill-rule="evenodd" d="{c["body"] + c["eye"]}"/><path fill="url(#l)" d="{c["leaf"]}"/>'

# ------------------------------------------------------------- the name
# "Wren" in Inter Display Medium (SIL Open Font License), turned into shapes.
def glyphs(text, font):
    b = font.read_bytes()
    u16 = lambda o: struct.unpack_from('>H', b, o)[0]
    i16 = lambda o: struct.unpack_from('>h', b, o)[0]
    u32 = lambda o: struct.unpack_from('>I', b, o)[0]
    t = {b[12 + 16 * i:16 + 16 * i].decode(): u32(20 + 16 * i) for i in range(u16(4))}
    upm, long_loca = u16(t['head'] + 18), i16(t['head'] + 50)
    sub = next(t['cmap'] + u32(t['cmap'] + 8 + 8 * i) for i in range(u16(t['cmap'] + 2)) if u16(t['cmap'] + u32(t['cmap'] + 8 + 8 * i)) == 4)
    def gid(ch):
        n = u16(sub + 6)
        for k in range(0, n, 2):
            if ch <= u16(sub + 14 + k):
                s, d, r = u16(sub + 16 + n + k), i16(sub + 16 + 2 * n + k), u16(sub + 16 + 3 * n + k)
                return (ch + d) & 0xFFFF if not r else (u16(sub + 16 + 3 * n + k + r + 2 * (ch - s)) + d) & 0xFFFF
    out = []
    for ch in text:
        g = gid(ord(ch))
        o = t['glyf'] + (u32(t['loca'] + 4 * g) if long_loca else 2 * u16(t['loca'] + 2 * g))
        nc = i16(o); assert nc > 0, ch
        ends = [u16(o + 10 + 2 * i) for i in range(nc)]
        p = o + 10 + 2 * nc; p += 2 + u16(p); flags = []
        while len(flags) <= ends[-1]:
            f = b[p]; p += 1; flags.append(f)
            if f & 8: flags += [f] * b[p]; p += 1
        def axis(p, short, same):
            v, r = 0, []
            for f in flags:
                if f & short: v += b[p] if f & same else -b[p]; p += 1
                elif not f & same: v += i16(p); p += 2
                r.append(v)
            return r, p
        xs, p = axis(p, 2, 16); ys, p = axis(p, 4, 32)
        cont, s = [], 0
        for e in ends: cont.append([(xs[i], ys[i], flags[i] & 1) for i in range(s, e + 1)]); s = e + 1
        nh = u16(t['hhea'] + 34)
        out.append((cont, u16(t['hmtx'] + 4 * min(g, nh - 1)) / upm, upm))
    return out

GAPS = [-.030, -.022, -.020]    # W-r, r-e, e-n: tightened by eye, in ems
def name(x, base, em, color):
    """The name with its left edge at x. Returns (svg, right edge)."""
    parts, pen, left = [], x, None
    for (cont, adv, upm), gap in zip(glyphs('Wren', HERE / 'InterDisplay-Medium.ttf'), GAPS + [0]):
        k = em / upm; d = ''
        lo = min(q[0] for c in cont for q in c) * k; hi = max(q[0] for c in cont for q in c) * k
        if left is None: pen -= lo; left = lo
        P = lambda q: f'{pen + q[0] * k:.2f} {base - q[1] * k:.2f}'
        for c in cont:
            mid = lambda a, z: ((a[0] + z[0]) / 2, (a[1] + z[1]) / 2, 1)
            pts = []
            for i, q in enumerate(c):
                if not q[2] and not c[i - 1][2]: pts.append(mid(c[i - 1], q))
                pts.append(q)
            i = next(i for i, q in enumerate(pts) if q[2]); pts = pts[i:] + pts[:i + 1]
            d += 'M' + P(pts[0]); j = 1
            while j < len(pts):
                if pts[j][2]: d += 'L' + P(pts[j]); j += 1
                else: d += 'Q' + P(pts[j]) + ' ' + P(pts[j + 1]); j += 2
            d += 'z'
        parts.append(d); right = pen + hi; pen += (adv + gap) * em
    return f'<path fill="{color}" d="{"".join(parts)}"/>', right

# ------------------------------------------------------------- files
jobs = []
def save(path, w, h, body, defs=''):
    path = OUT / path; path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:g} {h:g}">{f"<defs>{defs}</defs>" if defs else ""}{body}</svg>\n', newline='\n')
    return path
def png(src, out, w, h, bg=None):
    o = OUT / out; o.parent.mkdir(parents=True, exist_ok=True)
    jobs.append(dict(src=pathlib.Path(src).as_uri(), out=str(o), w=w, h=h, bg=bg))

STYLES = {  # mark colour, name colour, gradients
    'on-dark': (None, '#FFFFFF', DARK), 'on-light': (None, NIGHT, LIGHT),
    'white': ('#FFFFFF',) * 2 + ('',), 'black': ('#000000',) * 2 + ('',),
    'violet': (VIOLET,) * 2 + ('',), 'deep-violet': (DEEP,) * 2 + ('',)}
CAP = .727
for s, (m, n, g) in STYLES.items():
    f = save(f'brand/svg/wren-symbol-{s}.svg', 256, 256, mark(m), g); png(f, f'brand/png/wren-symbol-{s}-512.png', 512, 512)
    save(f'brand/svg/wren-symbol-small-{s}.svg', 256, 256, mark(m, True), g)
    em = 200; t, r = name(0, em * CAP + 8, em, n)
    save(f'brand/svg/wren-wordmark-{s}.svg', round(r), round(em * CAP + 16), t)
    t, r = name(286, 137 + em * CAP / 2, em, n)
    w = round(r + 34); f = save(f'brand/svg/wren-horizontal-{s}.svg', w, 256, mark(m) + t, g); png(f, f'brand/png/wren-horizontal-{s}-{w * 2}.png', w * 2, 512)
    em = 132; _, r = name(0, 0, em, n); W = round(r + 56); t, _ = name(28, 256 + em * CAP + 24, em, n); H = round(256 + em * CAP + 58)
    f = save(f'brand/svg/wren-stacked-{s}.svg', W, H, f'<g transform="translate({W / 2 - 134:.1f} 0)">{mark(m)}</g>' + t, g); png(f, f'brand/png/wren-stacked-{s}-{W * 2}.png', W * 2, H * 2)

def icon(small):
    z = .84 if small else .77
    return f'<rect width="256" height="256" rx="58" fill="url(#n)"/><g transform="translate({128 - 131 * z:.2f} {128 - 135 * z:.2f}) scale({z})">{mark(None, small)}</g>'
big = save('brand/svg/wren-app-icon.svg', 256, 256, icon(False), TILE + DARK)
little = save('brand/svg/wren-app-icon-small.svg', 256, 256, icon(True), TILE + DARK)
save('brand/web/favicon.svg', 256, 256, icon(True), TILE + DARK)
for s in (16, 24, 32, 48, 64, 128, 256, 512, 1024): png(little if s <= 48 else big, f'brand/png/wren-app-icon-{s}.png', s, s)
for s, n in ((180, 'apple-touch-icon'), (192, 'icon-192'), (512, 'icon-512')): png(big, f'brand/web/{n}.png', s, s)
png(little, 'crates/ld-app/assets/wren-window-icon.png', 64, 64)
for s in (58, 77, 97, 124, 159): png(big, f'installer/images/wizard-small-{s}.png', s, s)
(OUT / 'brand/web/site.webmanifest').write_text(json.dumps(dict(name='Wren', short_name='Wren', icons=[dict(src=f'icon-{s}.png', sizes=f'{s}x{s}', type='image/png') for s in (192, 512)], theme_color=NIGHT, background_color=NIGHT), indent=2) + '\n', newline='\n')
(OUT / 'brand/web/head-snippet.html').write_text('<link rel="icon" href="/favicon.ico" sizes="any">\n<link rel="icon" href="/favicon.svg" type="image/svg+xml">\n<link rel="apple-touch-icon" href="/apple-touch-icon.png">\n<link rel="manifest" href="/site.webmanifest">\n<meta name="theme-color" content="#14132A">\n', newline='\n')
for s in ((202, 386), (269, 515), (336, 643), (430, 824), (534, 1022)): png(HERE / 'installer-side.html', f'installer/images/wizard-{s[0]}.png', *s, NIGHT)
png(HERE / 'social-preview.html', 'brand/github/social-preview.png', 1280, 640, NIGHT)
png(HERE / 'kit-board.html', 'brand/preview/kit-board.png', 1400, 1340, '#FFFFFF')

(HERE / 'jobs.json').write_text(json.dumps(jobs))
subprocess.run(['node', str(HERE / 'render.mjs'), str(HERE / 'jobs.json'), EDGE], check=True, timeout=100)
(HERE / 'jobs.json').unlink()

def ico(out, sizes):
    data = [(OUT / f'brand/png/wren-app-icon-{s}.png').read_bytes() for s in sizes]
    head, off = struct.pack('<HHH', 0, 1, len(sizes)), 6 + 16 * len(sizes)
    for s, d in zip(sizes, data): head += struct.pack('<BBBBHHII', s % 256, s % 256, 0, 0, 1, 32, len(d), off); off += len(d)
    o = OUT / out; o.parent.mkdir(parents=True, exist_ok=True); o.write_bytes(head + b''.join(data))
for o in ('brand/ico/wren.ico', 'crates/ld-app/assets/wren.ico'): ico(o, (16, 24, 32, 48, 64, 128, 256))
ico('brand/web/favicon.ico', (16, 32, 48))
print(len(jobs), 'pictures')
