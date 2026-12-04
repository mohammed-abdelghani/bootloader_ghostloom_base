#!/usr/bin/env python3
# SPDX-License-Identifier: CC0-1.0
"""build_font_atlas.py — build the UI glyph atlas (`*.glf`) for
GLB's Arabic/Latin text rendering (docs/03-building.md, docs/02-components.md).

Pipeline (build-time only; the firmware never parses fonts):
  1. Instantiate the vendored variable font at wght=400/wdth=100 (FreeType).
  2. Shape probes with HarfBuzz: Latin/digits/punct one char each; every
     Arabic letter in four tatweel contexts -> iso/init/med/fin composites.
     Letters that do not join forward keep their isolated composite in the
     init/med slots (the runtime shaper never selects those).
  3. Render each composite to an 8bpp bitmap positioned relative to the pen
     origin (dx, dy) with its exact advance - joining strokes stay connected
     because advances are the shaped ones, not ink widths.
  4. Emit `ui-font.glf` (little-endian) + a PNG contact sheet.

.glf v1 layout:
  0  magic "GLF1"
  4  u8 version (=1)
  5  u8 pixel_size
  6  u16 reserved (=0)
  8  u16 n_chars    # char -> composite (Latin/digits/punct/space)
  10 u16 n_arabic   # char -> 4 composites (iso, init, med, fin)
  12 u32 blob_len   # 8bpp alpha bytes
  16 char entries   [n_chars]  = {u16 ch, u16 w, u16 h, i16 dx, i16 dy,
                                   u16 advance, u32 offset}
     arabic entries [n_arabic] = {u16 ch, 4 x (u16 w, u16 h, i16 dx, i16 dy,
                                   u16 advance, u32 offset)}
     blob                       = alpha bitmaps, top-down rows, stride = w

Draw contract (gl-ui): ink drawn at (pen + dx, baseline + dy); pen advances
by `advance`. Arabic runs are mirrored at line level (entries placed right
to left) - bitmaps themselves are never mirrored.

Deterministic: fixed probe order, dedupe by content, pinned tool versions
(scripts/requirements-assets.txt). Budget: <= 256 KiB (docs/03-building.md rule 5).
"""

import struct
import sys
import zlib

import freetype
import uharfbuzz as hb

BUDGET = 256 * 1024
PIXEL_SIZE = 18
WGHT, WDTH = 400, 100
TATWEEL = "ـ"

ARABIC_LETTERS = (
    "ابتثجحخدذرزسشصضطظعغفقكلمنهويءأإآىةئ"
)
LATIN = (
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"
    ".,:;!?[]/\\-_=+*'\"<>@#$%&|~^«»"
)


def main() -> int:
    font_path, out_path, png_path = sys.argv[1], sys.argv[2], sys.argv[3]

    face = freetype.Face(font_path)
    coords = []
    for ax in face.get_variation_info().axes:
        tag = str(ax.tag)
        if tag == "wght":
            coords.append(WGHT)
        elif tag == "wdth":
            coords.append(WDTH)
        else:
            coords.append(float(ax.default))
    face.set_var_design_coords(coords)
    face.set_pixel_sizes(0, PIXEL_SIZE)

    blob = hb.Blob.from_file_path(font_path)
    hbface = hb.Face(blob)
    hbfont = hb.Font(hbface)
    hbfont.set_variations({"wght": WGHT, "wdth": WDTH})
    upem = hbface.upem
    scale = PIXEL_SIZE / upem

    def shape(text):
        buf = hb.Buffer()
        buf.add_str(text)
        buf.guess_segment_properties()
        hb.shape(hbfont, buf, {"kern": True, "liga": False})
        return buf.glyph_infos, buf.glyph_positions

    def composite(text):
        """Render one shaped probe: (w, h, dx, dy, advance, data)."""
        infos, positions = shape(text)
        pen = 0.0
        placed = []
        for inf, pos in zip(infos, positions):
            face.load_glyph(inf.codepoint, freetype.FT_LOAD_RENDER)
            g = face.glyph
            bm = g.bitmap
            # freetype-py reuses one internal buffer per face: snapshot now.
            data = bytes(bm.buffer) if bm.rows and bm.width else b""
            x = pen + pos.x_offset * scale + g.bitmap_left
            y = -pos.y_offset * scale - g.bitmap_top
            placed.append((x, y, bm.width, bm.rows, data))
            pen += pos.x_advance * scale
        if not placed:
            return (0, 0, 0, 0, 1, b"")
        minx = min(x for x, _, _, _, _ in placed)
        miny = min(y for _, y, _, _, _ in placed)
        w = int(max(x + bw for x, _, bw, _, _ in placed) - minx) + 1
        h = int(max(y + bh for _, y, _, bh, _ in placed) - miny) + 1
        img = bytearray(b"\x00" * (w * h))
        for x, y, bw, bh, data in placed:
            if not (bh and bw):
                continue
            ox = int(round(x - minx))
            oy = int(round(y - miny))
            for yy in range(bh):
                base = (oy + yy) * w + ox
                for xx in range(bw):
                    a = data[yy * bw + xx]
                    if a > img[base + xx]:
                        img[base + xx] = a
        advance = max(1, round(pen))
        return (w, h, int(round(minx)), int(round(miny)), advance, bytes(img))

    entries = {}  # composite bytes tuple -> index
    order = []

    def intern(comp):
        if comp not in entries:
            entries[comp] = len(order)
            order.append(comp)
        return entries[comp]

    char_map = {}
    for c in LATIN + " ":
        char_map[ord(c)] = intern(composite(c))

    arabic_map = {}
    for c in ARABIC_LETTERS:
        iso = intern(composite(c))
        init = intern(composite(c + TATWEEL))
        fin = intern(composite(TATWEEL + c))
        med = intern(composite(TATWEEL + c + TATWEEL))
        arabic_map[ord(c)] = (iso, init, med, fin)

    blobdata = bytearray()
    offsets = []
    for comp in order:
        w, h, dx, dy, advance, data = comp
        offsets.append((w, h, dx, dy, advance, len(blobdata)))
        blobdata.extend(data)

    char_entries = sorted(char_map.items())
    arabic_entries = sorted(arabic_map.items())

    header = struct.pack(
        "<4sBBHHHI",
        b"GLF1",
        1,
        PIXEL_SIZE,
        0,
        len(char_entries),
        len(arabic_entries),
        len(blobdata),
    )
    out = bytearray(header)
    for ch, comp_idx in char_entries:
        w, h, dx, dy, adv, off = offsets[comp_idx]
        out.extend(struct.pack("<HHHhhHI", ch, w, h, dx, dy, adv, off))
    for ch, quad in arabic_entries:
        out.extend(struct.pack("<H", ch))
        for comp_idx in quad:
            w, h, dx, dy, adv, off = offsets[comp_idx]
            out.extend(struct.pack("<HHhhHI", w, h, dx, dy, adv, off))
    out.extend(blobdata)

    if len(out) > BUDGET:
        print(f"glf budget exceeded: {len(out)} > {BUDGET}", file=sys.stderr)
        return 1
    open(out_path, "wb").write(out)

    # --- contact sheet PNG ---
    cols = 12
    cell = PIXEL_SIZE + 30
    rows_n = (len(order) + cols - 1) // cols
    sheet = bytearray(b"\xff" * (cols * cell * rows_n * cell))
    for idx, comp in enumerate(order):
        w, h, dx, dy, _adv, off = offsets[idx]
        gx = (idx % cols) * cell + 3
        gy = (idx // cols) * cell + 20  # baseline row inside the cell
        for yy in range(h):
            base = (gy + yy) * cols * cell + gx
            for xx in range(w):
                a = blobdata[off + yy * w + xx]
                if a:
                    sheet[base + xx] = 255 - a

    def chunk(kind, body):
        c = struct.pack(">I", len(body)) + kind + body
        return c + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF)

    png = bytearray(b"\x89PNG\r\n\x1a\n")
    png.extend(
        chunk(b"IHDR", struct.pack(">IIBBBBB", cols * cell, rows_n * cell, 8, 0, 0, 0, 0))
    )
    raw = bytearray()
    for yy in range(rows_n * cell):
        raw.append(0)
        raw.extend(sheet[yy * cols * cell : (yy + 1) * cols * cell])
    png.extend(chunk(b"IDAT", zlib.compress(bytes(raw), 9)))
    png.extend(chunk(b"IEND", b""))
    open(png_path, "wb").write(png)

    print(
        f"glf: {out_path} {len(out)} bytes (budget {BUDGET}) px={PIXEL_SIZE} "
        f"chars={len(char_entries)} arabic={len(arabic_entries)} composites={len(order)}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
