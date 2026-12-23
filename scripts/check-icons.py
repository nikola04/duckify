#!/usr/bin/env python3
"""Check that Duckify.icns holds the images that macOS draws correctly.

In our tests macOS showed 16 and 32 px PNGs in the slots `icp4` and `icp5` as
colored noise in app icons on non-Retina displays. With those sizes as ARGB in
`ic04` and `ic05` it drew the icon on a grey plate. Without these slots it scales
down a larger image, which looks right.

Usage: scripts/check-icons.py [Duckify.icns]
"""

import struct
import sys
from pathlib import Path

PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
# Slot -> pixel size.
PNG_SLOTS = {
    b"ic07": 128,
    b"ic08": 256,
    b"ic09": 512,
    b"ic10": 1024,
    b"ic11": 32,
    b"ic12": 64,
    b"ic13": 256,
    b"ic14": 512,
}
# Not images: table of contents, version and metadata.
IGNORED_SLOTS = {b"TOC ", b"icnV", b"info"}


def read_slots(data):
    if data[:4] != b"icns" or len(data) < 8:
        raise ValueError("not an .icns file")
    if struct.unpack(">I", data[4:8])[0] != len(data):
        raise ValueError("the length in the header does not match the file")
    slots = {}
    offset = 8
    while offset < len(data):
        if offset + 8 > len(data):
            raise ValueError("truncated slot header")
        name = data[offset : offset + 4]
        length = struct.unpack(">I", data[offset + 4 : offset + 8])[0]
        if length < 8 or offset + length > len(data):
            raise ValueError(f"slot {name!r} has a wrong length")
        slots[name] = data[offset + 8 : offset + length]
        offset += length
    return slots


def check_png(data, size):
    if data[:8] != PNG_MAGIC or len(data) < 24:
        raise ValueError("expected a PNG")
    width, height = struct.unpack(">II", data[16:24])
    if (width, height) != (size, size):
        raise ValueError(f"expected {size}x{size} pixels, found {width}x{height}")


def problems(path):
    try:
        slots = read_slots(path.read_bytes())
    except (OSError, ValueError) as error:
        return [str(error)]
    found = []
    for name, size in PNG_SLOTS.items():
        if name not in slots:
            found.append(f"{name.decode()} ({size} px) is missing")
            continue
        try:
            check_png(slots[name], size)
        except ValueError as error:
            found.append(f"{name.decode()} ({size} px): {error}")
    for name in slots.keys() - PNG_SLOTS.keys() - IGNORED_SLOTS:
        found.append(f"unexpected slot {name.decode('latin-1')}")
    return sorted(found)


def main():
    default = Path(__file__).resolve().parent.parent / "packaging/icons/Duckify.icns"
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else default
    found = problems(path)
    for problem in found:
        print(f"{path.name}: {problem}", file=sys.stderr)
    if found:
        print(
            "Build the file with iconutil, from an iconset without "
            "icon_16x16.png and icon_32x32.png",
            file=sys.stderr,
        )
        return 1
    print(f"{path.name}: all sizes are fine")
    return 0


if __name__ == "__main__":
    sys.exit(main())
