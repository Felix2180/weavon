"""The Weavon panda: the geometry of the brand marks.

`build_site.py` writes each SVG file from the functions here. One geometry
gives each variant, so the README logo, the site mascot, the favicon and
the social card cannot drift apart.

The panda is a minimalist head: an outline of uniform weight, two round
ears, two tilted eye patches and a rounded nose. The shapes are a trace of
the reference drawing that the owner chose. The trace is in a 256 by 256
box and is symmetric about x = 128. `head_body` draws the same shapes in a
32 by 32 box for the favicon and the header.

A `Palette` gives the colors. Its values can be hex colors or CSS `var()`
references, so an inline SVG follows the theme of the page.
"""

from __future__ import annotations

import math
from dataclasses import dataclass


@dataclass(frozen=True)
class Palette:
    ink: str  # the outline, the ears, the eye patches and the nose
    face: str  # the face inside the outline
    rim: str | None  # a light edge around the silhouette, so that the ears show on a dark background


LIGHT = Palette(ink="#0b0f14", face="#ffffff", rim=None)
DARK = Palette(ink="#0b0f14", face="#f8fafc", rim="#f8fafc")
THEMED = Palette(ink="var(--panda-ink)", face="var(--panda-face)", rim="var(--panda-rim)")

# --------------------------------------------------------------------------
# The geometry, in the 256 by 256 box.

AXIS = 128
STROKE = 11.8  # the weight of the outline
RIM = 4.2  # the width of the light edge outside the silhouette

EAR_DX, EAR_Y, EAR_R = 81.25, 50.9, 36.35

# The right half of the outline: four cubic segments from the top of the
# head to the chin. Each segment is (control 1, control 2, end point).
OUTLINE_TOP = (128, 39.6)
OUTLINE_RIGHT = [
    ((151.6, 39.6), (177.8, 47.2), (200.5, 70.5)),
    ((218.4, 88.9), (237.7, 131.1), (236.0, 160.6)),
    ((234.9, 179.4), (224.9, 198.4), (196.7, 210.3)),
    ((164.6, 223.9), (152.8, 235.6), (128, 235.6)),
]

# The eye patches: rounded rectangles, tilted toward the nose.
PATCH_DX, PATCH_Y = 44.14, 135.4
PATCH_W, PATCH_H, PATCH_R = 41.25, 67.46, 17.77
PATCH_TILT = 41.79  # degrees

# The nose: an inverted triangle with round corners.
NOSE_TOP, NOSE_HALF_W, NOSE_TIP, NOSE_R = 168.2, 25.91, 199.6, 4.93


def _n(value: float) -> str:
    return f"{round(value, 2):g}"


def _pt(x: float, y: float) -> str:
    return f"{_n(x)} {_n(y)}"


def outline_path() -> str:
    """Returns the closed outline of the head: the right half, then its mirror."""
    mirror = lambda p: (2 * AXIS - p[0], p[1])  # noqa: E731
    parts = [f"M{_pt(*OUTLINE_TOP)}"]
    for c1, c2, end in OUTLINE_RIGHT:
        parts.append(f"C{_pt(*c1)} {_pt(*c2)} {_pt(*end)}")
    # Go back up the left side: each segment reversed and mirrored.
    starts = [OUTLINE_TOP] + [seg[2] for seg in OUTLINE_RIGHT[:-1]]
    for (c1, c2, _), start in zip(reversed(OUTLINE_RIGHT), reversed(starts)):
        parts.append(f"C{_pt(*mirror(c2))} {_pt(*mirror(c1))} {_pt(*mirror(start))}")
    return "".join(parts) + "Z"


def rounded_polygon(points: list[tuple[float, float]], r: float) -> str:
    """Returns a path for a convex polygon (clockwise on screen) with corners of radius `r`."""
    count = len(points)
    corners = []
    for i, (x, y) in enumerate(points):
        px, py = points[i - 1]
        nx, ny = points[(i + 1) % count]
        a = math.atan2(py - y, px - x)
        b = math.atan2(ny - y, nx - x)
        half = abs((a - b + math.pi) % (2 * math.pi) - math.pi) / 2
        cut = r / math.tan(half)
        corners.append(((x + cut * math.cos(a), y + cut * math.sin(a)), (x + cut * math.cos(b), y + cut * math.sin(b))))
    parts = [f"M{_pt(*corners[0][1])}"]
    for i in range(1, count + 1):
        enter, leave = corners[i % count]
        parts.append(f"L{_pt(*enter)}A{_n(r)} {_n(r)} 0 0 1 {_pt(*leave)}")
    return "".join(parts) + "Z"


OUTLINE = outline_path()
EARS = [(AXIS - EAR_DX, EAR_Y), (AXIS + EAR_DX, EAR_Y)]
NOSE = rounded_polygon([(AXIS - NOSE_HALF_W, NOSE_TOP), (AXIS + NOSE_HALF_W, NOSE_TOP), (AXIS, NOSE_TIP)], NOSE_R)


def _ears() -> str:
    return "".join(f'<circle cx="{_n(x)}" cy="{_n(y)}" r="{_n(EAR_R)}"/>' for x, y in EARS)


def _patches() -> str:
    out = []
    for side in (-1, 1):
        cx = AXIS + side * PATCH_DX
        out.append(
            f'<rect x="{_n(cx - PATCH_W / 2)}" y="{_n(PATCH_Y - PATCH_H / 2)}" width="{_n(PATCH_W)}" height="{_n(PATCH_H)}" '
            f'rx="{_n(PATCH_R)}" transform="rotate({_n(-side * PATCH_TILT)} {_n(cx)} {_n(PATCH_Y)})"/>'
        )
    return "".join(out)


def mascot_body(p: Palette, weight: float = 1.0) -> str:
    """Returns the SVG elements of the panda head in the 256 box (no <svg> element).

    `weight` scales the outline, for small sizes.
    """
    stroke = STROKE * weight
    rim = ""
    if p.rim:
        rim = (
            f'<g fill="{p.rim}" stroke="{p.rim}" stroke-width="{_n(2 * RIM)}">{_ears()}'
            f'<path d="{OUTLINE}" stroke-width="{_n(stroke + 2 * RIM)}"/></g>'
        )
    return (
        f'{rim}<g fill="{p.ink}">{_ears()}</g>'
        f'<path d="{OUTLINE}" fill="{p.face}" stroke="{p.ink}" stroke-width="{_n(stroke)}"/>'
        f'<g fill="{p.ink}">{_patches()}<path d="{NOSE}"/></g>'
    )


def mascot_svg(p: Palette, title: str = "Weavon panda", size: int | None = 256) -> str:
    dims = f' width="{size}" height="{size}"' if size else ""
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"{dims} role="img">'
        f"<title>{title}</title>{mascot_body(p)}</svg>\n"
    )


def head_body(p: Palette, weight: float = 1.0) -> str:
    """Returns the panda head in the 32 by 32 box."""
    return f'<g transform="scale(0.125)">{mascot_body(p, weight)}</g>'


def head_svg(p: Palette, size: int = 32, weight: float = 1.0) -> str:
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="{size}" height="{size}">'
        f"<title>Weavon</title>{head_body(p, weight)}</svg>\n"
    )


THEME_STYLE = (
    "<style>svg{--panda-ink:#0b0f14;--panda-face:#ffffff;--panda-rim:transparent}"
    "@media (prefers-color-scheme: dark){svg{--panda-face:#f8fafc;--panda-rim:#f8fafc}}</style>"
)


def themed_mascot_svg() -> str:
    """Returns the mascot file that follows the light or dark setting of the viewer."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256" role="img">'
        f"<title>Weavon panda</title>{THEME_STYLE}{mascot_body(THEMED)}</svg>\n"
    )


def avatar_svg() -> str:
    """Returns the 512 by 512 avatar: the panda on off-white.

    The far edge of each ear is at 81% of the radius of the inscribed circle,
    so a round crop of the avatar keeps the ears.
    """
    scale = 1.4
    offset = 256 - 128 * scale
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512" role="img">'
        '<title>Weavon</title><rect width="512" height="512" fill="#f8fafc"/>'
        f'<g transform="translate({_n(offset)} {_n(offset)}) scale({scale:g})">{mascot_body(LIGHT)}</g></svg>\n'
    )
