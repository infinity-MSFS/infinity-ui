"""Builds the globe's base map from Natural Earth (public domain).

    python -I tools/globe-data.py <dir with ne_50m_coastline.geojson and ne_50m_land.geojson>

Writes into crates/infinity-ui/src/vantrel/globe/data/:

coast.bin   u32 line count, then per line: u32 point count and that many
            (i16 lon, i16 lat) pairs, degrees scaled by 32767/180 and
            32767/90. Little-endian.
land.bin    u16 width, u16 height, then u16 run lengths over the
            equirectangular mask read row by row from the north-west
            corner, alternating sea and land and starting with sea. A run
            longer than 65535 is split by a zero-length run.
"""

import json
import os
import struct
import sys

from PIL import Image, ImageDraw

WIDTH, HEIGHT = 4096, 2048
OUT = os.path.join(
    os.path.dirname(os.path.abspath(__file__)),
    "..", "crates", "infinity-ui", "src", "vantrel", "globe", "data",
)


def q(v, span):
    return max(-32767, min(32767, round(v / span * 32767)))


def coast(path):
    g = json.load(open(path, encoding="utf-8"))
    lines = []
    for f in g["features"]:
        geo = f["geometry"]
        parts = [geo["coordinates"]] if geo["type"] == "LineString" else geo["coordinates"]
        lines.extend(p for p in parts if len(p) >= 2)
    out = bytearray(struct.pack("<I", len(lines)))
    for line in lines:
        out += struct.pack("<I", len(line))
        for lon, lat, *_ in line:
            out += struct.pack("<hh", q(lon, 180.0), q(lat, 90.0))
    return bytes(out)


def land(path):
    g = json.load(open(path, encoding="utf-8"))
    img = Image.new("1", (WIDTH, HEIGHT), 0)
    draw = ImageDraw.Draw(img)

    def px(ring):
        return [((lon + 180.0) / 360.0 * WIDTH, (90.0 - lat) / 180.0 * HEIGHT) for lon, lat, *_ in ring]

    for f in g["features"]:
        geo = f["geometry"]
        polys = [geo["coordinates"]] if geo["type"] == "Polygon" else geo["coordinates"]
        for poly in polys:
            draw.polygon(px(poly[0]), fill=1)
            for hole in poly[1:]:
                draw.polygon(px(hole), fill=0)

    bits = img.tobytes()  # 1 bit per pixel, rows padded to bytes (4096 is a multiple of 8)
    runs = []
    current, length = 0, 0
    for byte in bits:
        for i in range(7, -1, -1):
            b = (byte >> i) & 1
            if b == current:
                length += 1
            else:
                runs.append(length)
                current, length = b, 1
    runs.append(length)
    out = bytearray(struct.pack("<HH", WIDTH, HEIGHT))
    for r in runs:
        while r > 65535:
            out += struct.pack("<HH", 65535, 0)
            r -= 65535
        out += struct.pack("<H", r)
    return bytes(out)


def main():
    src = sys.argv[1]
    os.makedirs(OUT, exist_ok=True)
    c = coast(os.path.join(src, "ne_50m_coastline.geojson"))
    open(os.path.join(OUT, "coast.bin"), "wb").write(c)
    m = land(os.path.join(src, "ne_50m_land.geojson"))
    open(os.path.join(OUT, "land.bin"), "wb").write(m)
    print(f"coast.bin {len(c)} bytes, land.bin {len(m)} bytes")


if __name__ == "__main__":
    main()
