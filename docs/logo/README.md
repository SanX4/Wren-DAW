# Wren logo

**Wren** is the new name for LightDAW. A wren is a tiny bird with a very
loud song, which suits a small program that makes a lot of sound.

**The idea:** a round body with a raised tail. It is a wren, and it is also a
music note (an eighth note with its stem leaning back).

Open [board.html](board.html) to see everything at once.

## Files

| Folder | What is in it |
|---|---|
| `svg/` | Masters. Symbol (black, white, violet, deep violet), small cut, name alone, horizontal and stacked logos, app icon. |
| `png/` | The same at fixed sizes, with transparent backgrounds. App icon from 16 to 1024 px. |
| `wren.ico` | Windows icon, 16 to 256 px, for the program and its window. |
| `web/` | `favicon.ico`, `favicon.svg`, touch and manifest icons, `site.webmanifest`, and `head-snippet.html` to paste into a page's `<head>`. |
| `tools/` | The Python scripts that drew all of this (`make_kit.py <folder>`, then `make_board.py <folder>`; needs Pillow). Change the numbers there, not the SVGs by hand. |
| `concepts/` | The three first ideas, kept for reference. |

## Colours

The palette is called **Nightsong**: wrens sing at dusk.

| Name | HEX | RGB | Use |
|---|---|---|---|
| Nightsong Violet | `#9B8CFF` | 155 140 255 | The logo on dark backgrounds. 6.6:1 on Night. |
| Deep Violet | `#5B47D6` | 91 71 214 | The logo on light backgrounds. 5.7:1 on Paper. |
| Night | `#14132A` | 20 19 42 | Dark backgrounds and the app icon tile. |
| Paper | `#F4F2FF` | 244 242 255 | Light backgrounds. |

Nightsong Violet is too light on white or Paper (2.8:1 on white). Use Deep Violet
there. The logo can always be plain black or plain white too, and white works on
Deep Violet or Night. CMYK and Pantone values have not been chosen; pick them with
the printer if you ever print the logo.

The editor uses Nightsong Violet as its one colour, with black and white, in
`crates/ld-app/src/ui/theme.rs`. The same palette covers both the
editor and the Practice screen (Practice sits on pure black). The window icon and the `.exe` icon are in
`crates/ld-app/assets`; copy them again from here if the logo changes.
[colour-options.html](colour-options.html) shows the other palettes that were
considered.

## Versions

- **Symbol:** the bird alone. Use it for icons and anywhere square.
- **Horizontal:** bird + name side by side. The first choice for headers.
- **Stacked:** bird above the name. For square spaces such as an About box.
- **Small cut:** below 48 px use `wren-symbol-small-*` or `wren-app-icon-small`:
  no eye, a thicker tail and a bigger beak, so it holds up at 16 px.

## Space and size

- **Clear space:** keep empty space around the logo at least as wide as the
  tail (1/8 of the symbol's height).
- **Smallest size:** symbol 16 px (small cut), horizontal logo 96 px wide,
  stacked logo 64 px wide.

## Don't

- Don't redraw the name in a font. The letters are drawn shapes.
- Don't stretch, tilt, outline or add shadows or gradients.
- Don't change the tail's angle or put the bird facing right.
- Don't put Nightsong Violet on white, Paper or light grey.
- Don't put the logo on busy pictures without a Night or white panel behind it.

## Notes

- How it was drawn: a circle for the body (radius 62 in a 256 box), the tail
  as a rounded bar leaning back 15 degrees, a triangle beak whose base sits inside
  the body, and the eye as a hole. The name is lowercase, drawn with a stroke of
  22 on an x-height of 100. The bar of the "e" is thinner (18) so it looks even.
- Checked by eye at 512, 64, 32, 24 and 16 px, on light and dark, in a browser
  and as PNG.
- **Not checked:** trademarks for the name or the logo. Search trademark
  databases and app stores before using either in public. Music-note birds have
  been drawn before, so also do a reverse image search.
- No outside fonts are used, so there is no font licence to worry about.
