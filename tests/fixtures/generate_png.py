"""Writes PNG fixtures that ffmpeg cannot: Adam7 interlacing, 2- and 4-bit
samples, and tRNS color keys. Standard library only; run by generate.sh.

The expected pixels for these files still come from ffmpeg's decoder, not
from this script, so the fixtures test our decoder against ffmpeg.
"""

import struct
import zlib

ADAM7 = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def pack_row(samples, depth):
    """Packs sample values (already in 0..2^depth-1) into bytes."""
    if depth == 16:
        return b"".join(struct.pack(">H", s) for s in samples)
    if depth == 8:
        return bytes(samples)
    out, acc, bits = bytearray(), 0, 0
    for s in samples:
        acc = (acc << depth) | s
        bits += depth
        if bits == 8:
            out.append(acc)
            acc, bits = 0, 0
    if bits:
        out.append(acc << (8 - bits))
    return bytes(out)


def scanlines(pixels, width, height, depth, interlaced):
    """pixels[y][x] is a tuple of samples. Filter type 0 on every row."""
    passes = ADAM7 if interlaced else [(0, 0, 1, 1)]
    data = bytearray()
    for x0, y0, dx, dy in passes:
        for y in range(y0, height, dy):
            row = [s for x in range(x0, width, dx) for s in pixels[y][x]]
            if row:
                data += b"\0" + pack_row(row, depth)
    return bytes(data)


def write(name, width, height, color_type, depth, pixels, interlaced=False, extra=()):
    ihdr = struct.pack(">IIBBBBB", width, height, depth, color_type, 0, 0, 1 if interlaced else 0)
    body = chunk(b"IHDR", ihdr)
    for kind, data in extra:
        body += chunk(kind, data)
    body += chunk(b"IDAT", zlib.compress(scanlines(pixels, width, height, depth, interlaced), 9))
    with open(name, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + body + chunk(b"IEND", b""))


W, H = 11, 9  # odd sizes exercise partial Adam7 passes and row padding

rgb = [[((x * 23) % 256, (y * 29) % 256, (x * y * 7) % 256) for x in range(W)] for y in range(H)]
write("png-interlaced-rgb.png", W, H, 2, 8, rgb, interlaced=True)

gray4 = [[((x + y) % 16,) for x in range(W)] for y in range(H)]
write("png-gray4.png", W, H, 0, 4, gray4)
gray2 = [[((x * y) % 4,) for x in range(W)] for y in range(H)]
write("png-gray2-interlaced.png", W, H, 0, 2, gray2, interlaced=True)

# RGB with one fully transparent key color.
key = (10, 20, 30)
keyed = [[key if (x + y) % 5 == 0 else rgb[y][x] for x in range(W)] for y in range(H)]
write("png-trns-rgb.png", W, H, 2, 8, keyed, extra=[(b"tRNS", struct.pack(">HHH", *key))])

# 16-bit gray with a transparent key value.
gray16 = [[(((x * 6151) + (y * 257)) % 65536,) for x in range(W)] for y in range(H)]
gray16[2][3] = (1234,)
gray16[7][9] = (1234,)
write("png-trns-gray16.png", W, H, 0, 16, gray16, extra=[(b"tRNS", struct.pack(">H", 1234))])

# 4-bit palette, three translucent entries in tRNS.
palette = [(i * 16, 255 - i * 16, (i * 37) % 256) for i in range(12)]
indexed = [[((x * 3 + y) % 12,) for x in range(W)] for y in range(H)]
plte = b"".join(bytes(c) for c in palette)
write("png-pal4-trns.png", W, H, 3, 4, indexed, extra=[(b"PLTE", plte), (b"tRNS", bytes([0, 128, 200]))])

print("wrote 6 hand-made PNG fixtures")
