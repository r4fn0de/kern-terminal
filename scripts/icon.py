#!/usr/bin/env python3
"""Draws kern's icon: a dark rounded square with a prompt chevron and an underscore.

Writes a PNG at the given size. No fonts, no dependencies: every pixel is computed.
"""

import math
import struct
import sys
import zlib

BG = (27, 27, 32)
INK = (126, 223, 158)
RADIUS = 0.22  # corner radius, as a fraction of the size


def rounded_rect(x, y, size):
    """Distance inside a rounded square, in [0, 1] of the size: <0 outside."""
    r = RADIUS * size
    cx = min(max(x, r), size - r)
    cy = min(max(y, r), size - r)
    d = math.hypot(x - cx, y - cy)
    if 0 <= x <= size and 0 <= y <= size:
        return r - d
    return -1.0


def segment(x, y, x0, y0, x1, y1):
    """Distance from (x, y) to the segment, in pixels."""
    dx, dy = x1 - x0, y1 - y0
    t = ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)
    t = min(max(t, 0.0), 1.0)
    return math.hypot(x - (x0 + t * dx), y - (y0 + t * dy))


def shade(px, py, size):
    """Color at a point, with the stroke width scaled to the size."""
    if rounded_rect(px, py, size) < 0:
        return (0, 0, 0, 0)
    width = 0.045 * size
    a = (0.30 * size, 0.30 * size)
    m = (0.46 * size, 0.50 * size)
    b = (0.30 * size, 0.70 * size)
    u0 = (0.55 * size, 0.70 * size)
    u1 = (0.72 * size, 0.70 * size)
    d = min(segment(px, py, *a, *m), segment(px, py, *m, *b), segment(px, py, *u0, *u1))
    if d < width / 2:
        return (*INK, 255)
    # A soft edge, so the strokes do not look stepped.
    if d < width / 2 + 1.0:
        t = width / 2 + 1.0 - d
        return (*[int(BG[i] + (INK[i] - BG[i]) * t) for i in range(3)], 255)
    return (*BG, 255)


def render(size, samples=3):
    rows = []
    step = 1.0 / samples
    for y in range(size):
        row = []
        for x in range(size):
            r = g = b = a = 0
            for sy in range(samples):
                for sx in range(samples):
                    cr, cg, cb, ca = shade(x + (sx + 0.5) * step, y + (sy + 0.5) * step, size)
                    r += cr
                    g += cg
                    b += cb
                    a += ca
            n = samples * samples
            row.append((r // n, g // n, b // n, a // n))
        rows.append(row)
    return rows


def write_png(path, rows):
    size = len(rows)
    raw = b"".join(b"\x00" + b"".join(bytes(p) for p in row) for row in rows)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9))
    png += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


if __name__ == "__main__":
    size = int(sys.argv[1]) if len(sys.argv) > 1 else 1024
    out = sys.argv[2] if len(sys.argv) > 2 else "icon.png"
    write_png(out, render(size))
    print(out)
