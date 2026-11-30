"""Draws the setup wizard's pictures from the logo kit.

Usage: python installer/make_images.py   (needs Pillow and Windows' Segoe UI)

The pictures are kept in installer/images, so building the setup does not need
Python. Solid colours only, as the logo rules ask (docs/logo/README.md).
"""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
LOGO = ROOT / "docs" / "logo" / "png"
OUT = ROOT / "installer" / "images"
FONTS = Path("C:/Windows/Fonts")

NIGHT = (0x14, 0x13, 0x2A)
VIOLET = (0x9B, 0x8C, 0xFF)
DEEP_VIOLET = (0x5B, 0x47, 0xD6)
PAPER = (0xF4, 0xF2, 0xFF)

# Inno Setup picks the closest size for the screen's scaling (100 % to 250 %).
SIDE_SIZES = [(202, 386), (269, 515), (336, 643), (430, 824), (534, 1022)]
SMALL_SIZES = [58, 77, 97, 124, 159]

# The side panel is drawn large and scaled down, which smooths its edges.
WIDTH, HEIGHT = 1068, 2044

# Heights of the waveform's bars, from 0 to 1. Fixed, so every run draws the
# same picture.
WAVE = [0.18, 0.34, 0.22, 0.58, 0.40, 0.82, 0.52, 0.30, 0.66, 1.00, 0.72, 0.44,
        0.86, 0.56, 0.36, 0.62, 0.28, 0.46, 0.24, 0.14]


def font(name: str, size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(str(FONTS / name), size)


def centred(draw: ImageDraw.ImageDraw, y: int, text: str, face, colour) -> None:
    left, _, right, _ = draw.textbbox((0, 0), text, font=face)
    draw.text(((WIDTH - (right - left)) / 2 - left, y), text, font=face, fill=colour)


def side_panel() -> Image.Image:
    panel = Image.new("RGB", (WIDTH, HEIGHT), NIGHT)
    draw = ImageDraw.Draw(panel)

    logo = Image.open(LOGO / "wren-stacked-violet-653.png").convert("RGBA")
    logo = logo.crop(logo.getbbox())
    width = 660
    logo = logo.resize((width, round(logo.height * width / logo.width)), Image.LANCZOS)
    top = 240
    panel.paste(logo, ((WIDTH - width) // 2, top), logo)

    y = top + logo.height + 130
    for line in ("Studio and practice", "room for guitarists"):
        centred(draw, y, line, font("seguisb.ttf", 82), PAPER)
        y += 112

    # A waveform: bars of one solid colour each, mirrored about a middle line.
    middle, tallest, bar, gap = 1560, 360, 28, 20
    x = (WIDTH - (len(WAVE) * (bar + gap) - gap)) // 2
    for index, level in enumerate(WAVE):
        half = max(bar // 2, round(level * tallest / 2))
        colour = VIOLET if index < 12 else DEEP_VIOLET
        draw.rounded_rectangle((x, middle - half, x + bar, middle + half), radius=bar // 2, fill=colour)
        x += bar + gap

    centred(draw, HEIGHT - 170, "Free and open source", font("segoeui.ttf", 64), VIOLET)
    return panel


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    panel = side_panel()
    for width, height in SIDE_SIZES:
        panel.resize((width, height), Image.LANCZOS).save(OUT / f"wizard-{width}.png", optimize=True)

    # The app icon with some empty space around it, so it does not touch the
    # window's edges.
    icon = Image.open(LOGO / "wren-app-icon-1024.png").convert("RGBA")
    for size in SMALL_SIZES:
        inner = round(size * 0.82)
        tile = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        tile.paste(icon.resize((inner, inner), Image.LANCZOS), ((size - inner) // 2, (size - inner) // 2))
        tile.save(OUT / f"wizard-small-{size}.png", optimize=True)
    print(f"wrote {len(SIDE_SIZES) + len(SMALL_SIZES)} pictures to {OUT}")


if __name__ == "__main__":
    main()
