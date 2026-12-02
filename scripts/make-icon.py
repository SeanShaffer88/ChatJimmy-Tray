#!/usr/bin/env python3
"""Generate assets/icon.ico — charcoal rounded badge + crimson 'J'.

The per-pixel geometry/colors are an exact port of create_crimson_j_icon()
in src/tray.rs so the app icon and the tray icon match pixel-for-pixel at
32x32, and scale consistently at every other size.

Each ICO entry is PNG-encoded (supported on Windows Vista and later).
Requires Pillow (used only to encode PNGs; all drawing is done here).

Usage: python3 scripts/make-icon.py [output.ico]
"""

import io
import struct
import sys

from PIL import Image

SIZES = [16, 20, 24, 32, 48, 64, 128, 256]

CHARCOAL = (0x18, 0x19, 0x1C, 0xFF)  # #18191C
CRIMSON = (0xD9, 0x38, 0x48, 0xFF)  # #D93848
TRANSPARENT = (0x00, 0x00, 0x00, 0x00)


def render(size: int) -> Image.Image:
    """Draw the badge at `size` using the tray.rs formulas verbatim."""
    img = Image.new("RGBA", (size, size), TRANSPARENT)
    px = img.load()

    pad = max(size // 8, 2)
    r_inner = size - pad
    bar_top = size // 5
    bar_h = max(size // 6, 3)
    stem_w = max(size // 5, 3)
    stem_x = (size * 3) // 5
    hook_bottom = (size * 4) // 5
    hook_left = size // 4

    for y in range(size):
        for x in range(size):
            in_badge = pad <= x < r_inner and pad <= y < r_inner
            if not in_badge:
                continue  # stays transparent
            in_top_bar = bar_top <= y < bar_top + bar_h and size // 3 <= x <= (size * 4) // 5
            in_stem = stem_x <= x < stem_x + stem_w and bar_top <= y < hook_bottom
            in_hook_bottom = (
                hook_bottom - bar_h <= y < hook_bottom and hook_left <= x < stem_x + stem_w
            )
            in_hook_left = (
                hook_left <= x < hook_left + stem_w and (size * 3) // 5 <= y < hook_bottom
            )
            if in_top_bar or in_stem or in_hook_bottom or in_hook_left:
                px[x, y] = CRIMSON
            else:
                px[x, y] = CHARCOAL
    return img


def png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return buf.getvalue()


def main() -> int:
    out = sys.argv[1] if len(sys.argv) > 1 else "assets/icon.ico"
    entries = [(s, png_bytes(render(s))) for s in SIZES]

    header = struct.pack("<HHH", 0, 1, len(entries))
    offset = len(header) + 16 * len(entries)
    directory = b""
    blobs = b""
    for size, data in entries:
        dim = 0 if size >= 256 else size  # 0 means 256 in ICO entries
        directory += struct.pack(
            "<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset
        )
        blobs += data
        offset += len(data)

    with open(out, "wb") as f:
        f.write(header + directory + blobs)
    print(f"wrote {out}: {len(entries)} sizes {SIZES}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
