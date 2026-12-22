# Wren: logo kit

**Mark: "Pick wren".** A wren with its tail up, whose body is a guitar pick. The tail and wing are one light leaf, the head and breast one darker shape. A wren is a tiny bird with a very loud song, which suits a small program that makes a lot of sound.

See `preview/kit-board.png` for everything on one sheet.

![The logo kit: horizontal and stacked logos on dark and light, the app icon from 256 to 16 px, and the four colours](preview/kit-board.png)

## Files

| Folder | Contents |
|---|---|
| `svg/` | Masters (all shapes, no live text): `symbol` and its small cut, `wordmark`, `horizontal`, `stacked`, `app-icon` and `app-icon-small`. |
| `png/` | The same at fixed sizes with clear backgrounds. The app icon from 16 to 1024 px. |
| `ico/` | `wren.ico` (16 to 256 px) for the Windows programs. |
| `web/` | `favicon.ico`, `favicon.svg`, touch and manifest icons, `site.webmanifest`, `head-snippet.html`. |
| `github/` | `social-preview.png` (1280 x 640), the picture shown when the repository is linked. |
| `source/` | `make_kit.py`, which draws all of this, the setup program's pictures and the program's own icons. Change the numbers there, not the SVGs by hand. |

Each logo comes in six versions:

| Name ends in | Use |
|---|---|
| `on-dark` | The main logo, on dark backgrounds |
| `on-light` | The main logo, on light backgrounds |
| `white`, `black` | One colour, for print, stamps and engraving |
| `violet`, `deep-violet` | One flat colour, violet on dark and deep violet on light |

## Colour

| Name | HEX | RGB | Use |
|---|---|---|---|
| Nightsong Violet | `#9B8CFF` | 155 140 255 | The logo on dark backgrounds |
| Deep Violet | `#5B47D6` | 91 71 214 | The logo on light backgrounds |
| Night | `#14132A` | 20 19 42 | Dark backgrounds |
| Paper | `#F4F2FF` | 244 242 255 | Light backgrounds |

The icon tile runs from `#38325A` at the top to `#1F1B30` at the bottom. CMYK and Pantone values have not been chosen.

## Usage

- **Clear space:** keep empty space around the logo at least as wide as the beak and eye together (1/4 of the symbol's width).
- **Small sizes:** at 48 px and under use the small cut (`symbol-small`, `app-icon-small`): no eye, fuller tail and beak. Minimum 16 px.
- **Which one:** the symbol for icons and square places, the horizontal logo for headers, the stacked logo for square spaces.
- **Don't:** turn the bird round, stretch, tilt or outline it, change its colours, or put it on a busy picture.

## The name

"Wren" is set in Inter Display Medium, with the spaces between letters tightened by eye, and saved as shapes. Inter is by The Inter Project Authors, under the SIL Open Font License 1.1. The two font files in `source/` carry that licence inside them.

A trademark search has not been done. Run one (WIPO, EUIPO, USPTO, app stores and a reverse image search) before relying on the name or mark commercially.
