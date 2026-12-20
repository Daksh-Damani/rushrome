#!/usr/bin/env python3
"""Render assets/logo.svg into every icon format the app needs.

Needs `resvg` (cargo install resvg). On macOS also uses `iconutil`.
Outputs are committed, so normal builds do not need this script.
"""
import os, shutil, struct, subprocess, sys, tempfile, zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SVG = os.path.join(ROOT, "assets", "logo.svg")
OUT = os.path.join(ROOT, "assets", "icons")


def render(size, path):
    subprocess.run(["resvg", "-w", str(size), "-h", str(size), SVG, path], check=True)


def png_to_rgba(path):
    """Minimal decoder for the 8-bit RGBA, non-interlaced PNGs resvg writes."""
    data = open(path, "rb").read()
    pos, idat, w = 8, b"", 0
    while pos < len(data):
        n, typ = struct.unpack(">I4s", data[pos:pos + 8])
        body = data[pos + 8:pos + 8 + n]
        if typ == b"IHDR":
            w, h, depth, color = struct.unpack(">IIBB", body[:10])
            assert depth == 8 and color == 6, "expected 8-bit RGBA"
        elif typ == b"IDAT":
            idat += body
        pos += 12 + n
    raw, stride, out, prev = zlib.decompress(idat), w * 4, bytearray(), bytearray(w * 4)
    for y in range(h):
        f, line = raw[y * (stride + 1)], bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        for i in range(stride):
            a = line[i - 4] if i >= 4 else 0
            b = prev[i]
            c = prev[i - 4] if i >= 4 else 0
            if f == 1: line[i] = (line[i] + a) & 255
            elif f == 2: line[i] = (line[i] + b) & 255
            elif f == 3: line[i] = (line[i] + (a + b) // 2) & 255
            elif f == 4:
                p = a + b - c; pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                line[i] = (line[i] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        out += line
        prev = line
    return bytes(out)


def main():
    if not shutil.which("resvg"):
        sys.exit("resvg not found: cargo install resvg")
    os.makedirs(OUT, exist_ok=True)
    for s in (16, 32, 48, 64, 128, 256, 512, 1024):
        render(s, os.path.join(OUT, f"icon-{s}.png"))

    # Raw RGBA for the runtime window icon (Windows/Linux title bar and taskbar).
    open(os.path.join(OUT, "icon-64.rgba"), "wb").write(png_to_rgba(os.path.join(OUT, "icon-64.png")))

    # Windows .ico (PNG-compressed entries).
    sizes = (16, 24, 32, 48, 64, 128, 256)
    tmp = tempfile.mkdtemp()
    blobs = []
    for s in sizes:
        p = os.path.join(tmp, f"{s}.png"); render(s, p); blobs.append(open(p, "rb").read())
    ico = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    for s, b in zip(sizes, blobs):
        ico += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(b), offset)
        offset += len(b)
    open(os.path.join(OUT, "rushrome.ico"), "wb").write(ico + b"".join(blobs))

    # macOS .icns
    if shutil.which("iconutil"):
        iconset = os.path.join(tmp, "rushrome.iconset"); os.makedirs(iconset)
        for s in (16, 32, 128, 256, 512):
            render(s, os.path.join(iconset, f"icon_{s}x{s}.png"))
            render(s * 2, os.path.join(iconset, f"icon_{s}x{s}@2x.png"))
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", os.path.join(OUT, "rushrome.icns")], check=True)

    # Android launcher icons
    res = os.path.join(ROOT, "android", "app", "src", "main", "res")
    for name, s in (("mdpi", 48), ("hdpi", 72), ("xhdpi", 96), ("xxhdpi", 144), ("xxxhdpi", 192)):
        d = os.path.join(res, f"mipmap-{name}"); os.makedirs(d, exist_ok=True)
        render(s, os.path.join(d, "ic_launcher.png"))
    shutil.rmtree(tmp)
    print("icons written to", OUT)


main()
