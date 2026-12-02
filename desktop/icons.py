"""Draws the desktop app's placeholder icons (docs/desktop.md): a rounded square in the web app's accent with a
white ring, at the sizes Tauri bundles, and a monochrome template for the macOS menu bar's tray. Run from desktop/:

    python3 icons.py && iconutil -c icns src-tauri/icons/icon.iconset -o src-tauri/icons/icon.icns

A real icon replaces these before a release."""
import struct
import zlib
from pathlib import Path

OUT = Path(__file__).parent / 'src-tauri' / 'icons'


def png(size, pixel):
    rows = []
    for y in range(size):
        row = bytearray(b'\x00')
        for x in range(size):
            row += bytes(pixel(x / size, y / size))
        rows.append(bytes(row))

    def chunk(kind, data):
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data) & 0xFFFFFFFF)

    head = struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', head) + chunk(b'IDAT', zlib.compress(b''.join(rows), 9)) + chunk(b'IEND', b'')


def inside_rounded(x, y, r=0.22, m=0.06):
    lo, hi = m, 1 - m
    if not (lo <= x <= hi and lo <= y <= hi):
        return False
    cx = min(max(x, lo + r), hi - r)
    cy = min(max(y, lo + r), hi - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r


def ring(x, y, outer=0.27, inner=0.15):
    d = ((x - 0.5) ** 2 + (y - 0.5) ** 2) ** 0.5
    return inner <= d <= outer


def app(x, y):
    if not inside_rounded(x, y):
        return (0, 0, 0, 0)
    return (255, 255, 255, 255) if ring(x, y) else (37, 99, 235, 255)


def tray(x, y):
    return (0, 0, 0, 255) if ring(x, y, 0.42, 0.24) else (0, 0, 0, 0)


OUT.mkdir(parents=True, exist_ok=True)
for name, size in [('32x32.png', 32), ('128x128.png', 128), ('128x128@2x.png', 256), ('icon.png', 512)]:
    (OUT / name).write_bytes(png(size, app))
(OUT / 'tray.png').write_bytes(png(44, tray))
iconset = OUT / 'icon.iconset'
iconset.mkdir(exist_ok=True)
for size in [16, 32, 128, 256, 512]:
    (iconset / f'icon_{size}x{size}.png').write_bytes(png(size, app))
    (iconset / f'icon_{size}x{size}@2x.png').write_bytes(png(size * 2, app))
