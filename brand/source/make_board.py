"""Builds brand/preview/board.html: one self-contained page with the kit and mockups."""
import base64
import pathlib
import sys

OUT = pathlib.Path(sys.argv[1])
SVG = OUT / "svg"


def uri(name):
    return "data:image/svg+xml;base64," + base64.b64encode((SVG / name).read_bytes()).decode()


def lum(hexc):
    def ch(v):
        v /= 255
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = (int(hexc[i:i + 2], 16) for i in (1, 3, 5))
    return 0.2126 * ch(r) + 0.7152 * ch(g) + 0.0722 * ch(b)


def contrast(a, b):
    la, lb = sorted((lum(a), lum(b)), reverse=True)
    return (la + 0.05) / (lb + 0.05)


INK, VIOLET, DEEP, PAPER = "#14132A", "#9B8CFF", "#5B47D6", "#F4F2FF"
ratios = {
    "violet_ink": contrast(VIOLET, INK),
    "deep_paper": contrast(DEEP, PAPER),
    "violet_white": contrast(VIOLET, "#FFFFFF"),
}
print({k: round(v, 2) for k, v in ratios.items()})

i = {n: uri(n) for n in [
    "wren-symbol-black.svg", "wren-symbol-white.svg", "wren-symbol-violet.svg", "wren-symbol-deep-violet.svg",
    "wren-symbol-small-black.svg", "wren-horizontal-black.svg", "wren-horizontal-white.svg",
    "wren-horizontal-violet.svg", "wren-horizontal-deep-violet.svg", "wren-stacked-deep-violet.svg",
    "wren-stacked-violet.svg", "wren-app-icon.svg", "wren-app-icon-small.svg", "wren-wordmark-black.svg"]}

html = f"""<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Wren logo board</title>
<style>
:root{{--ink:{INK};--violet:{VIOLET};--deep:{DEEP};--paper:{PAPER};--line:#DDE0E5;--text:#22252B;--dim:#646B78}}
*{{box-sizing:border-box}}
body{{margin:0;background:var(--paper);color:var(--text);font:15px/1.5 "Segoe UI",system-ui,sans-serif}}
main{{max-width:1120px;margin:0 auto;padding:32px 16px 64px}}
h1{{font-size:28px;margin:0 0 4px}} h2{{font-size:13px;letter-spacing:.08em;text-transform:uppercase;color:var(--dim);margin:40px 0 12px}}
p.lead{{color:var(--dim);margin:0 0 24px;max-width:640px}}
.grid{{display:grid;gap:16px}} .g2{{grid-template-columns:repeat(auto-fit,minmax(min(400px,100%),1fr))}} .g4{{grid-template-columns:repeat(auto-fit,minmax(200px,1fr))}}
.card{{background:#fff;border:1px solid var(--line);border-radius:12px;padding:24px;display:flex;align-items:center;justify-content:center;min-height:200px}}
.card.dark{{background:var(--ink);border-color:var(--ink)}} .card.violet{{background:var(--violet);border-color:var(--violet)}} .card.deep{{background:var(--deep);border-color:var(--deep)}}
.hero{{min-height:340px}} .hero img{{width:min(560px,90%)}}
.card img.sym{{width:140px}} .card img.hz{{width:min(320px,90%)}} .card img.st{{width:150px}}
.sw{{border-radius:12px;overflow:hidden;border:1px solid var(--line);background:#fff}}
.sw div:first-child{{height:96px}} .sw div:last-child{{padding:12px 14px;font-size:13px}} .sw b{{display:block;font-size:15px}}
.sizes{{display:flex;align-items:flex-end;gap:28px;flex-wrap:wrap}}
.sizes figure{{margin:0;text-align:center;font-size:12px;color:var(--dim)}}
/* mockups */
.win{{background:#100f22;border-radius:10px;overflow:hidden;box-shadow:0 8px 30px rgba(0,0,0,.25);width:100%}}
.title{{display:flex;align-items:center;gap:8px;height:32px;padding:0 10px;background:#1a1934;color:#d6dbe4;font-size:12px}}
.title img{{width:16px;height:16px}} .title .sp{{flex:1}} .title .b{{width:28px;text-align:center;color:#868e9c}}
.menu{{display:flex;gap:14px;padding:4px 12px;color:#d6dbe4;font-size:12px;background:#1e1d3a}}
.lanes{{height:120px;background:repeating-linear-gradient(#17162e 0 38px,#1c1b36 38px 40px);position:relative}}
.clip{{position:absolute;height:32px;border-radius:3px;background:#3a3470;border-top:9px solid #6f62d8}}
.task{{display:flex;justify-content:center;gap:6px;padding:8px;background:rgba(32,34,40,.92);border-radius:10px;width:fit-content;margin:0 auto}}
.task span{{width:40px;height:40px;border-radius:6px;display:flex;align-items:center;justify-content:center;background:#2a2d34}}
.task span.on{{background:#3a3e47;box-shadow:inset 0 -3px 0 var(--violet)}}
.task img{{width:24px;height:24px}} .task i{{width:22px;height:22px;border-radius:5px;background:#555b66;display:block}}
.about{{background:#1e1d3a;border-radius:10px;padding:28px;color:#d6dbe4;text-align:center;width:300px;box-shadow:0 8px 30px rgba(0,0,0,.35)}}
.about img{{width:150px}} .about small{{color:#868e9c;display:block;margin-top:10px}}
.readme{{background:#fff;border:1px solid var(--line);border-radius:10px;padding:24px;width:100%}}
.readme img{{height:48px}} .readme code{{display:block;margin-top:14px;background:#f1f3f5;border-radius:6px;padding:10px 12px;font:13px Consolas,monospace}}
.readme hr{{border:0;border-top:1px solid var(--line);margin:14px 0}}
.note{{font-size:13px;color:var(--dim);margin-top:8px}}
</style></head><body><main>
<h1>Wren</h1>
<p class="lead">A round body with a raised tail: a wren that is also a music note. A small bird with a big song, for a small program that makes a lot of sound.</p>

<div class="card hero"><img src="{i['wren-horizontal-black.svg']}" alt="Wren logo"></div>

<h2>Colours</h2>
<div class="grid g4">
 <div class="sw"><div style="background:{VIOLET}"></div><div><b>Nightsong Violet</b>{VIOLET} · RGB 155 140 255<br>On dark ({ratios['violet_ink']:.1f}:1 on Night)</div></div>
 <div class="sw"><div style="background:{DEEP}"></div><div><b>Deep Violet</b>{DEEP} · RGB 91 71 214<br>On light ({ratios['deep_paper']:.1f}:1 on Paper)</div></div>
 <div class="sw"><div style="background:{INK}"></div><div><b>Night</b>{INK} · RGB 20 19 42<br>Dark backgrounds, icon tile</div></div>
 <div class="sw"><div style="background:{PAPER}"></div><div><b>Paper</b>{PAPER} · RGB 244 242 255<br>Light backgrounds</div></div>
</div>
<p class="note">Nightsong Violet is too light for white or Paper backgrounds ({ratios['violet_white']:.1f}:1 on white); use Deep Violet there. Plain black and plain white always work too.</p>

<h2>Symbol</h2>
<div class="grid g4">
 <div class="card"><img class="sym" src="{i['wren-symbol-black.svg']}" alt=""></div>
 <div class="card"><img class="sym" src="{i['wren-symbol-deep-violet.svg']}" alt=""></div>
 <div class="card dark"><img class="sym" src="{i['wren-symbol-violet.svg']}" alt=""></div>
 <div class="card deep"><img class="sym" src="{i['wren-symbol-white.svg']}" alt=""></div>
</div>

<h2>Logo with the name</h2>
<div class="grid g2">
 <div class="card"><img class="hz" src="{i['wren-horizontal-deep-violet.svg']}" alt=""></div>
 <div class="card dark"><img class="hz" src="{i['wren-horizontal-white.svg']}" alt=""></div>
 <div class="card"><img class="st" src="{i['wren-stacked-deep-violet.svg']}" alt=""></div>
 <div class="card dark"><img class="st" src="{i['wren-stacked-violet.svg']}" alt=""></div>
</div>

<h2>App icon at real sizes</h2>
<div class="card" style="justify-content:flex-start"><div class="sizes">
 <figure><img src="{i['wren-app-icon.svg']}" width="128"><figcaption>128</figcaption></figure>
 <figure><img src="{i['wren-app-icon.svg']}" width="64"><figcaption>64</figcaption></figure>
 <figure><img src="{i['wren-app-icon.svg']}" width="48"><figcaption>48</figcaption></figure>
 <figure><img src="{i['wren-app-icon-small.svg']}" width="32"><figcaption>32 (small cut)</figcaption></figure>
 <figure><img src="{i['wren-app-icon-small.svg']}" width="24"><figcaption>24</figcaption></figure>
 <figure><img src="{i['wren-app-icon-small.svg']}" width="16"><figcaption>16</figcaption></figure>
</div></div>
<p class="note">At 32 px and below the small cut is used: no eye, thicker tail, bigger beak.</p>

<h2>In use</h2>
<div class="grid g2">
 <div class="card dark" style="padding:20px">
  <div class="win">
   <div class="title"><img src="{i['wren-app-icon-small.svg']}" alt=""><span>demo – Wren</span><span class="sp"></span><span class="b">–</span><span class="b">□</span><span class="b">✕</span></div>
   <div class="menu"><span>File</span><span>Edit</span><span>Track</span><span>View</span><span>Options</span><span>Help</span></div>
   <div class="lanes"><div class="clip" style="left:4%;width:46%;top:4px"></div><div class="clip" style="left:50%;width:46%;top:4px"></div><div class="clip" style="left:4%;width:92%;top:44px;background:#322d62"></div><div class="clip" style="left:50%;width:46%;top:84px"></div></div>
  </div>
 </div>
 <div class="card" style="background:linear-gradient(135deg,#3b4a6b,#7a5c7f);border:0;align-items:flex-end;min-height:220px">
  <div class="task"><span><i></i></span><span><i></i></span><span class="on"><img src="{i['wren-app-icon-small.svg']}" alt=""></span><span><i></i></span><span><i></i></span></div>
 </div>
 <div class="card dark"><div class="about"><img src="{i['wren-stacked-violet.svg']}" alt=""><small>Version 0.1 · a small multitrack audio workstation</small></div></div>
 <div class="card"><div class="readme"><img src="{i['wren-horizontal-black.svg']}" alt=""><hr>A small multitrack audio workstation written in Rust.<code>cargo run --release --bin wren</code></div></div>
</div>
<p class="note">Mockups only.</p>
</main></body></html>
"""
(OUT / "preview" / "board.html").write_text(html, encoding="utf-8")
print("board written")
