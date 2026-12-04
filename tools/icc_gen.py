#!/usr/bin/env python3
"""Writes a small ICC v2.1 sRGB display profile (matrix/TRC).

SPDX-License-Identifier: MIT
Copyright (c) 2026 Weavon contributors

The profile uses only public values from IEC 61966-2-1 (sRGB):

- the primaries R (0.64, 0.33), G (0.30, 0.60), B (0.15, 0.06) and the D65
  white point (0.3127, 0.3290);
- the sRGB transfer function, sampled at 32 points in a `curv` table (ICC v2
  has no parametric curve type);
- the colorants adapted from D65 to the ICC D50 PCS with the Bradford
  transform, rounded so that their sum is the PCS white exactly.

The output is deterministic. Usage:

    python3 -I tools/icc_gen.py            write crates/weavon-data/data/srgb_v2.icc
    python3 -I tools/icc_gen.py OUT        write OUT
    python3 -I tools/icc_gen.py --check    exit 1 if the file is not up to date

ICC v2 reserves header bytes 84-99 (the profile ID of ICC v4), so they stay
zero. The header records the profile size.
"""

from __future__ import annotations

import struct
import sys
from pathlib import Path

DEFAULT_OUT = Path(__file__).resolve().parents[1] / "crates/weavon-data/data/srgb_v2.icc"

# The ICC PCS illuminant (D50) in s15Fixed16 numbers, as the ICC specification gives it.
D50_FIXED = (0x0000F6D6, 0x00010000, 0x0000D32D)
D50 = tuple(v / 65536 for v in D50_FIXED)

PRIMARIES = ((0.64, 0.33), (0.30, 0.60), (0.15, 0.06))
WHITE_D65 = (0.3127, 0.3290)

BRADFORD = (
    (0.8951, 0.2664, -0.1614),
    (-0.7502, 1.7135, 0.0367),
    (0.0389, -0.0685, 1.0296),
)

CURVE_POINTS = 32
DESCRIPTION = "Weavon sRGB v2"
COPYRIGHT = "Copyright 2026 Weavon contributors. MIT License."
# The creation date in the header: 2026-12-04 00:00:00.
DATE = (2026, 12, 4, 0, 0, 0)


def xy_to_xyz(x: float, y: float) -> tuple[float, float, float]:
    return (x / y, 1.0, (1.0 - x - y) / y)


def mat_mul(a, b):
    return tuple(tuple(sum(a[i][k] * b[k][j] for k in range(3)) for j in range(3)) for i in range(3))


def mat_vec(m, v):
    return tuple(sum(m[i][k] * v[k] for k in range(3)) for i in range(3))


def mat_inv(m):
    (a, b, c), (d, e, f), (g, h, i) = m
    det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    return (
        ((e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det),
        ((f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det),
        ((d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det),
    )


def colorants() -> list[tuple[int, int, int]]:
    """Returns the D50 colorants rXYZ, gXYZ, bXYZ as s15Fixed16 numbers."""
    white = xy_to_xyz(*WHITE_D65)
    prim = [xy_to_xyz(x, y) for x, y in PRIMARIES]
    # Columns are the primaries; scale them so that R + G + B = white.
    p = tuple(tuple(prim[j][i] for j in range(3)) for i in range(3))
    s = mat_vec(mat_inv(p), white)
    rgb_to_xyz = tuple(tuple(p[i][j] * s[j] for j in range(3)) for i in range(3))
    src = mat_vec(BRADFORD, white)
    dst = mat_vec(BRADFORD, D50)
    scale = ((dst[0] / src[0], 0, 0), (0, dst[1] / src[1], 0), (0, 0, dst[2] / src[2]))
    adapt = mat_mul(mat_inv(BRADFORD), mat_mul(scale, BRADFORD))
    m = mat_mul(adapt, rgb_to_xyz)
    cols = [[round(m[i][j] * 65536) for i in range(3)] for j in range(3)]
    # Put the rounding error on the largest colorant of each row, so that
    # the sum of the colorants is the PCS white exactly.
    for i in range(3):
        error = D50_FIXED[i] - sum(cols[j][i] for j in range(3))
        biggest = max(range(3), key=lambda j: cols[j][i])
        cols[biggest][i] += error
    return [tuple(c) for c in cols]


def srgb_to_linear(v: float) -> float:
    if v <= 0.04045:
        return v / 12.92
    return ((v + 0.055) / 1.055) ** 2.4


def s15(v: float) -> int:
    return round(v * 65536)


def xyz_type(x: int, y: int, z: int) -> bytes:
    return b"XYZ " + bytes(4) + struct.pack(">iii", x, y, z)


def curv_type() -> bytes:
    n = CURVE_POINTS
    points = [round(srgb_to_linear(i / (n - 1)) * 65535) for i in range(n)]
    return b"curv" + bytes(4) + struct.pack(">I", n) + struct.pack(f">{n}H", *points)


def text_type(text: str) -> bytes:
    return b"text" + bytes(4) + text.encode("ascii") + b"\0"


def desc_type(text: str) -> bytes:
    ascii_text = text.encode("ascii") + b"\0"
    return (
        b"desc"
        + bytes(4)
        + struct.pack(">I", len(ascii_text))
        + ascii_text
        # No Unicode description: language code 0, count 0.
        + struct.pack(">II", 0, 0)
        # No ScriptCode description: code 0, count 0, 67 bytes of zeros.
        + struct.pack(">HB", 0, 0)
        + bytes(67)
    )


def pad4(data: bytes) -> bytes:
    return data + bytes(-len(data) % 4)


def build() -> bytes:
    r, g, b = colorants()
    white = tuple(s15(v) for v in xy_to_xyz(*WHITE_D65))
    curve = curv_type()
    # Each tag: signature and element. The three TRC tags share one element.
    elements = [
        (b"desc", desc_type(DESCRIPTION)),
        (b"cprt", text_type(COPYRIGHT)),
        (b"wtpt", xyz_type(*white)),
        (b"rXYZ", xyz_type(*r)),
        (b"gXYZ", xyz_type(*g)),
        (b"bXYZ", xyz_type(*b)),
        (b"rTRC", curve),
        (b"gTRC", curve),
        (b"bTRC", curve),
    ]
    table_len = 4 + 12 * len(elements)
    offset = 128 + table_len
    table = struct.pack(">I", len(elements))
    body = b""
    placed: dict[bytes, tuple[int, int]] = {}
    for sig, data in elements:
        if data not in placed:
            placed[data] = (offset + len(body), len(data))
            body += pad4(data)
        off, size = placed[data]
        table += sig + struct.pack(">II", off, size)
    size = 128 + len(table) + len(body)
    header = (
        struct.pack(">I", size)
        + bytes(4)  # preferred CMM: none
        + struct.pack(">I", 0x02100000)  # version 2.1.0
        + b"mntr"
        + b"RGB "
        + b"XYZ "
        + struct.pack(">6H", *DATE)
        + b"acsp"
        + bytes(4)  # primary platform: none
        + struct.pack(">I", 0)  # flags
        + bytes(4)  # device manufacturer
        + bytes(4)  # device model
        + bytes(8)  # device attributes
        + struct.pack(">I", 0)  # rendering intent: perceptual
        + struct.pack(">III", *D50_FIXED)
        + bytes(4)  # creator
        + bytes(44)  # reserved (the profile ID in ICC v4)
    )
    assert len(header) == 128
    profile = header + table + body
    assert len(profile) == size and size % 4 == 0
    return profile


def main(argv: list[str]) -> int:
    profile = build()
    if argv[1:] == ["--check"]:
        current = DEFAULT_OUT.read_bytes() if DEFAULT_OUT.exists() else b""
        if current != profile:
            print(f"{DEFAULT_OUT} is not up to date; run tools/icc_gen.py", file=sys.stderr)
            return 1
        return 0
    out = Path(argv[1]) if len(argv) > 1 else DEFAULT_OUT
    out.write_bytes(profile)
    print(f"{out}: {len(profile)} bytes")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
