# Wren: logo kit

**Mark: "Note bird".** A round body with a raised tail. It is a wren, and it is also a music note (an eighth note with its stem leaning back). A wren is a tiny bird with a very loud song, which suits a small program that makes a lot of sound. The mark uses no gradient, no glow and no outline effects. It is flat and works in one colour.

See `preview/kit-board.png` for everything on one sheet and `concepts/overview.html` for the three directions explored.

![The logo kit: horizontal and stacked logos on dark and light, the app icon from 256 to 16 px, and the four colours](preview/kit-board.png)

## Files

| Folder | Contents |
|---|---|
| `svg/` | Masters (all shapes, no live text). `symbol` (black, white, violet, deep violet) and its small cut, `wordmark`, `horizontal` and `stacked` logos, `app-icon` and `app-icon-small`. |
| `png/` | The same at fixed sizes with transparent backgrounds. The app icon from 16 to 1024 px. |
| `ico/` | `wren.ico` (16 to 256 px) for the Windows programs. |
| `web/` | `favicon.ico`, `favicon.svg`, touch and manifest icons, `site.webmanifest`, `head-snippet.html`. |
| `concepts/` | The three first ideas, kept for reference. |
| `preview/` | The kit board, a page with everything at once (`board.html`) and the other palettes that were considered (`colour-options.html`). |
| `source/` | The scripts that drew all of this (`make_kit.py <folder>`, then `make_board.py <folder>`; they need Python with Pillow) and the page behind the kit board. Change the numbers there, not the SVGs by hand. |

The app and the setup program use this kit. The program's own copies of the icon are in `crates/ld-app/assets`; copy them again from here if the logo changes.

## Colour

The palette is called **Nightsong**: wrens sing at dusk. The app uses the violet as its one colour, with black and white (`crates/ld-app/src/ui/theme.rs`).

| Name | HEX | RGB | Use |
|---|---|---|---|
| Nightsong Violet | `#9B8CFF` | 155 140 255 | The logo on dark backgrounds (6.6:1 on Night) |
| Deep Violet | `#5B47D6` | 91 71 214 | The logo on light backgrounds (5.7:1 on Paper) |
| Night | `#14132A` | 20 19 42 | Dark backgrounds and the app icon tile |
| Paper | `#F4F2FF` | 244 242 255 | Light backgrounds |

Nightsong Violet is too light on white or Paper (2.8:1 on white), so Deep Violet goes there. The logo can also be plain black or plain white, and white works on Deep Violet or Night. CMYK and Pantone values have not been chosen.

## Construction

- 256-unit canvas. A circle for the body (radius 62), the tail as a rounded bar leaning back 15 degrees, a triangle beak whose base sits inside the body, and the eye as a hole.
- The name is lowercase, drawn with a stroke of 22 on an x-height of 100. The bar of the "e" is thinner (18) so it looks even. No font is used anywhere.
- Below 48 px use the small cut (`wren-symbol-small-*`, `wren-app-icon-small`): no eye, a thicker tail and a bigger beak, so it holds up at 16 px.

## Usage

- **Clear space:** keep empty space around the logo at least as wide as the tail (1/8 of the symbol's height).
- **Minimum size:** symbol 16 px (small cut), horizontal logo 96 px wide, stacked logo 64 px wide.
- **Which one:** the symbol for icons and square places, the horizontal logo for headers, the stacked logo for square spaces such as an About box.
- **Don't:** redraw the name in a font, stretch, tilt or outline it, add shadows or gradients, change the tail's angle, turn the bird to face right, or put it on a busy picture without a Night or white panel behind it.

## Test notes

- Checked by eye at 512, 64, 32, 24 and 16 px, on light and dark, in a browser and as PNG.
- A real trademark search has not been done. Run one (WIPO / EUIPO / USPTO, app stores and a reverse image search) before relying on the name or mark commercially: music-note birds have been drawn before.
