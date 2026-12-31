#!/usr/bin/env python3
"""Generuje ikonę Ejectry (apps/ejectra/ejectra.ico) — czysty Python, bez zależności.

Ikona: ciemny, zaokrąglony kwadrat + miętowy dysk z diodą LED (ten sam motyw co
proceduralna ikona w apps/ejectra/src/icon.rs, te same kolory).
Rozmiary w ICO: 16, 24, 32, 48, 64, 128 (BMP) oraz 256 (PNG) — standard Vista+.
Renderowanie z 4x supersamplingiem i uśrednianiem premultiplied daje gładkie krawędzie.

Użycie:
    python scripts/generate_icon.py [ścieżka_wynikowa.ico]
Domyślnie: apps/ejectra/ejectra.ico (względem katalogu repo).
build.bat wywołuje ten skrypt tylko, gdy plik .ico nie istnieje.
"""

import struct
import sys
import zlib
from pathlib import Path

FG = (124, 227, 196, 255)        # miętowy dysk
BG = (23, 27, 34, 255)           # ciemne tło okna (jak icon.rs)
LED = (BG[0] + 30, BG[1] + 30, BG[2] + 30, 255)
SIZES = [16, 24, 32, 48, 64, 128, 256]


def in_rounded_rect(x, y, cx, cy, hw, hh, r):
    qx = abs(x - cx) - (hw - r)
    qy = abs(y - cy) - (hh - r)
    ax = max(qx, 0.0)
    ay = max(qy, 0.0)
    return ax * ax + ay * ay <= r * r or (qx <= 0.0 and qy <= 0.0)


def pixel_at(x, y, s):
    """Kolor piksela w układzie continuous (x,y w pikselach [0,s))."""
    color = (0, 0, 0, 0)
    if in_rounded_rect(x, y, s / 2, s / 2, s * 0.46, s * 0.46, s * 0.16):
        color = BG
    if in_rounded_rect(x, y, s / 2, s / 2, s * 0.34, s * 0.20, s * 0.07):
        color = FG
    dx = x - s * 0.66
    dy = y - s / 2
    r = s * 0.045
    if dx * dx + dy * dy <= r * r:
        color = LED
    return color


def render(size):
    """Renderuje rozmiar `size` z supersamplingiem; zwraca listę wierszy RGBA (top-down)."""
    ss = 4 if size <= 128 else 2
    big = size * ss
    # Duży render w premultiplied RGBA.
    buf = bytearray(big * big * 4)
    for py in range(big):
        y = py + 0.5
        row = py * big * 4
        for px in range(big):
            r, g, b, a = pixel_at(px + 0.5, y, big)
            if a == 0:
                continue
            i = row + px * 4
            buf[i] = (r * a + 127) // 255
            buf[i + 1] = (g * a + 127) // 255
            buf[i + 2] = (b * a + 127) // 255
            buf[i + 3] = a
    # Downsample: uśrednianie premultiplied.
    out = []
    for py in range(size):
        row = []
        for px in range(size):
            sr = sg = sb = sa = 0
            for oy in range(ss):
                base = ((py * ss + oy) * big + px * ss) * 4
                for ox in range(ss):
                    i = base + ox * 4
                    sr += buf[i]
                    sg += buf[i + 1]
                    sb += buf[i + 2]
                    sa += buf[i + 3]
            n = ss * ss
            a_out = sa // n
            if sa > 0:
                row.append((
                    min(255, (sr * 255) // sa),
                    min(255, (sg * 255) // sa),
                    min(255, (sb * 255) // sa),
                    a_out,
                ))
            else:
                row.append((0, 0, 0, 0))
        out.append(row)
    return out


def bmp_entry(rows, size):
    """Entrada ICO typu BMP (DIB): nagłówek + XOR (BGRA, bottom-up) + maska AND."""
    xor = bytearray()
    for row in reversed(rows):
        for r, g, b, a in row:
            xor += bytes((b, g, r, a))
    and_row_bytes = ((size + 31) // 32) * 4
    and_mask = bytes(and_row_bytes * size)  # alfa w pełni opisuje przezroczystość
    header = struct.pack(
        "<IiiHHIIiiII",
        40, size, size * 2, 1, 32, 0, len(xor) + len(and_mask), 0, 0, 0, 0,
    )
    return header + bytes(xor) + and_mask


def png_entry(rows, size):
    """Entrada ICO typu PNG (tylko 256x256)."""
    raw = bytearray()
    for row in rows:
        raw.append(0)  # filtr None
        for r, g, b, a in row:
            raw += bytes((r, g, b, a))

    def chunk(tag, data):
        c = struct.pack(">I", len(data)) + tag + data
        return c + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", ihdr)
            + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
            + chunk(b"IEND", b""))


def main():
    repo = Path(__file__).resolve().parent.parent
    out_path = Path(sys.argv[1]) if len(sys.argv) > 1 else repo / "apps" / "ejectra" / "ejectra.ico"

    entries = []
    for size in SIZES:
        rows = render(size)
        data = png_entry(rows, size) if size == 256 else bmp_entry(rows, size)
        entries.append((size, data))

    header_size = 6 + 16 * len(entries)
    offset = header_size
    directory = bytearray()
    blobs = bytearray()
    for size, data in entries:
        directory += struct.pack(
            "<BBBBHHII",
            size if size < 256 else 0,
            size if size < 256 else 0,
            0, 0, 1, 32, len(data), offset,
        )
        blobs += data
        offset += len(data)

    ico = struct.pack("<HHH", 0, 1, len(entries)) + bytes(directory) + bytes(blobs)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_bytes(ico)
    print(f"Zapisano {out_path} ({len(ico)} B, rozmiary: {', '.join(str(s) for s in SIZES)})")


if __name__ == "__main__":
    main()
