#!/usr/bin/env python3
"""Check that every size inside Duckify.icns is stored the way macOS reads it.

macOS shows a PNG in the 16 and 32 px slots `icp4` and `icp5` as colored noise in
Finder lists, while the larger sizes still look fine. `iconutil` writes those two
sizes as ARGB in `ic04` and `ic05`, which is what this check asks for.

Usage: scripts/check-icons.py [Duckify.icns]
"""

import struct
import sys
from pathlib import Path

PNG_MAGIC = b"\x89PNG\r\n\x1a\n"
# Slot -> pixel size.
ARGB_SLOTS = {b"ic04": 16, b"ic05": 32}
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


def unpacked_length(packed):
    """Number of bytes that the run-length encoded ARGB data expands to."""
    total = offset = 0
    while offset < len(packed):
        control = packed[offset]
        if control < 0x80:
            count, step = control + 1, control + 2
        else:
            count, step = control - 0x80 + 3, 2
        if offset + step > len(packed):
            raise ValueError("the ARGB data is cut off")
        total += count
        offset += step
    return total


def check_argb(data, size):
    if data[:4] != b"ARGB":
        raise ValueError("expected ARGB data")
    pixels = unpacked_length(data[4:])
    if pixels != size * size * 4:
        raise ValueError(f"ARGB data does not hold {size}x{size} pixels")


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
    for expected, check in ((ARGB_SLOTS, check_argb), (PNG_SLOTS, check_png)):
        for name, size in expected.items():
            if name not in slots:
                found.append(f"{name.decode()} ({size} px) is missing")
                continue
            try:
                check(slots[name], size)
            except ValueError as error:
                found.append(f"{name.decode()} ({size} px): {error}")
    for name in slots.keys() - ARGB_SLOTS.keys() - PNG_SLOTS.keys() - IGNORED_SLOTS:
        found.append(f"unexpected slot {name.decode('latin-1')}")
    return sorted(found)


def main():
    default = Path(__file__).resolve().parent.parent / "packaging/icons/Duckify.icns"
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else default
    found = problems(path)
    for problem in found:
        print(f"{path.name}: {problem}", file=sys.stderr)
    if found:
        print("Build the file with: iconutil -c icns Duckify.iconset", file=sys.stderr)
        return 1
    print(f"{path.name}: all sizes are fine")
    return 0


if __name__ == "__main__":
    sys.exit(main())
