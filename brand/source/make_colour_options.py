"""Builds brand/preview/colour-options.html: four palettes applied to the Wren logo.

Run after make_kit.py: python make_colour_options.py <brand folder>
"""
import base64
import pathlib
import sys

OUT = pathlib.Path(sys.argv[1])
SVG = OUT / "svg"

# Each palette: main = the logo on the dark tile, deep = the logo on paper,
# dark = icon tile and dark backgrounds, paper = light backgrounds.
PALETTES = [
    ("Russet", "The colour of a real wren's feathers, and of rust (the app is written in Rust). Warm, earthy, unlike the cold blues of most audio software.",
     {"main": "#D9733F", "deep": "#A44A22", "dark": "#211915", "paper": "#F6EEE4"}),
    ("Signal", "A hot coral-red like a record light or a peak lamp. Loud and modern: a small bird with a big voice.",
     {"main": "#FF6A4D", "deep": "#C4381B", "dark": "#141416", "paper": "#FFF4F1"}),
    ("Brass & Moss", "Old studio gear: brass knobs on a dark green panel. Calm, crafted, a bit vintage, and a wren's hedge home.",
     {"main": "#D8B35A", "deep": "#3E5A3A", "dark": "#1B2219", "paper": "#F3F1E7"}),
    ("Nightsong", "Wrens sing at dusk. A clear violet on deep night blue: fresh, and rare among audio tools.",
     {"main": "#9B8CFF", "deep": "#5B47D6", "dark": "#14132A", "paper": "#F4F2FF"}),
]


def lum(h):
    def ch(v):
        v /= 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = (int(h[i:i + 2], 16) for i in (1, 3, 5))
    return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)


def cr(a, b):
    x, y = sorted((lum(a), lum(b)), reverse=True)
    return (x + 0.05) / (y + 0.05)


def recolour(name, mapping):
    text = (SVG / name).read_text()
    for old, new in mapping.items():
        text = text.replace(old, new)
    return "data:image/svg+xml;base64," + base64.b64encode(text.encode()).decode()


def rgb(h):
    return " ".join(str(int(h[i:i + 2], 16)) for i in (1, 3, 5))


sections = []
for title, why, p in PALETTES:
    ratios = {"main on dark": cr(p["main"], p["dark"]), "deep on paper": cr(p["deep"], p["paper"])}
    print(title, {k: round(v, 2) for k, v in ratios.items()})
    sym_dark = recolour("wren-symbol-black.svg", {"#000000": p["main"]})
    hz_paper = recolour("wren-horizontal-black.svg", {"#000000": p["deep"]})
    hz_dark = recolour("wren-horizontal-black.svg", {"#000000": p["main"]})
    icon = recolour("wren-app-icon.svg", {"#9B8CFF": p["main"], "#14132A": p["dark"]})
    icon_s = recolour("wren-app-icon-small.svg", {"#9B8CFF": p["main"], "#14132A": p["dark"]})
    rev = recolour("wren-symbol-white.svg", {})
    chips = "".join(
        f'<div class="chip"><span style="background:{c}"></span><b>{label}</b>{c}<br><small>RGB {rgb(c)}</small></div>'
        for label, c in (("Main", p["main"]), ("Deep", p["deep"]), ("Dark", p["dark"]), ("Paper", p["paper"])))
    sections.append(f"""
<section>
 <div class="head"><h2>{len(sections) + 1}. {title}</h2><p>{why}</p></div>
 <div class="chips">{chips}</div>
 <div class="row">
  <div class="tile" style="background:{p['paper']}"><img class="hz" src="{hz_paper}" alt=""></div>
  <div class="tile" style="background:{p['dark']}"><img class="hz" src="{hz_dark}" alt=""></div>
 </div>
 <div class="row three">
  <div class="tile" style="background:{p['paper']}"><img class="icon" src="{icon}" alt=""></div>
  <div class="tile" style="background:{p['deep']}"><img class="sym" src="{rev}" alt=""></div>
  <div class="tile sizes" style="background:#E9EAED">
   <img src="{icon}" width="64"><img src="{icon}" width="48"><img src="{icon_s}" width="32"><img src="{icon_s}" width="24"><img src="{icon_s}" width="16">
  </div>
 </div>
 <p class="note">Contrast: main on dark {ratios['main on dark']:.1f}:1, deep on paper {ratios['deep on paper']:.1f}:1.</p>
</section>""")

html = f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Wren colour options</title>
<style>
:root{{--line:#DDE0E5;--text:#22252B;--dim:#646B78}}
*{{box-sizing:border-box}}
body{{margin:0;background:#F7F7F8;color:var(--text);font:15px/1.5 "Segoe UI",system-ui,sans-serif}}
main{{max-width:1080px;margin:0 auto;padding:32px 16px 64px}}
h1{{margin:0 0 4px;font-size:26px}} .lead{{color:var(--dim);margin:0 0 8px}}
section{{background:#fff;border:1px solid var(--line);border-radius:14px;padding:20px;margin-top:24px}}
.head h2{{margin:0;font-size:20px}} .head p{{margin:4px 0 14px;color:var(--dim);max-width:720px}}
.chips{{display:grid;grid-template-columns:repeat(auto-fit,minmax(150px,1fr));gap:10px;margin-bottom:14px}}
.chip{{font-size:13px;line-height:1.35}} .chip span{{display:block;height:44px;border-radius:8px;border:1px solid rgba(0,0,0,.08);margin-bottom:6px}}
.chip b{{display:block;font-size:14px}} .chip small{{color:var(--dim)}}
.row{{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(320px,100%),1fr));gap:12px;margin-bottom:12px}}
.row.three{{grid-template-columns:repeat(auto-fit,minmax(min(220px,100%),1fr))}}
.tile{{border-radius:10px;min-height:150px;display:flex;align-items:center;justify-content:center;padding:20px}}
.hz{{width:min(300px,90%)}} .icon{{width:96px}} .sym{{width:96px}}
.sizes{{gap:14px;align-items:flex-end;flex-wrap:wrap}}
.note{{font-size:13px;color:var(--dim);margin:0}}
</style></head><body><main>
<h1>Wren: four colour options</h1>
<p class="lead">Same logo, four palettes. Each has a main colour for dark backgrounds, a deeper one for light backgrounds, a dark tile colour and a paper colour.</p>
{''.join(sections)}
</main></body></html>
"""
(OUT / "preview" / "colour-options.html").write_text(html, encoding="utf-8")
print("written")
