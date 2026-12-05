"""The Weavon panda: the geometry of the brand marks.

`build_site.py` writes each SVG file from the functions here. One geometry
gives each variant, so the README logo, the site mascot, the favicon and
the social card cannot drift apart.

The panda is a minimalist head: an outline of uniform weight, two round
ears, two tilted eye patches and a rounded nose. The shapes are a trace of
the reference drawing that the owner chose. The trace is in a 256 by 256
box and is symmetric about x = 128. Each mark sets the panda on a warm
off-white backdrop (`#f3efe6`) so the charcoal ears and ivory face read
clearly on both dark and light surfaces.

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
    bg: str  # the warm off-white backdrop behind the panda
    border: str | None  # subtle border around the rounded badge
    rim: str | None = None  # optional outer edge if rendered without a badge


OFF_WHITE = "#f3efe6"
LIGHT = Palette(ink="#13171d", face="#fcfbf8", bg=OFF_WHITE, border="#ddd5c7")
DARK = Palette(ink="#13171d", face="#fcfbf8", bg=OFF_WHITE, border="#ebe6da")
THEMED = Palette(
    ink="var(--panda-ink)",
    face="var(--panda-face)",
    bg="var(--panda-bg)",
    border="var(--panda-border)",
)

# --------------------------------------------------------------------------
# The geometry, in the 256 by 256 box.

AXIS = 128
STROKE = 11.8  # the weight of the outline
RIM = 4.2  # the width of an optional light edge outside the silhouette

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


def mascot_badge_body(p: Palette, weight: float = 1.0) -> str:
    """Returns the panda head centered on a warm off-white rounded tile in the 256 box."""
    stroke_attr = f' stroke="{p.border}" stroke-width="3"' if p.border else ""
    return (
        f'<rect x="2" y="2" width="252" height="252" rx="56" fill="{p.bg}"{stroke_attr}/>'
        f'<g transform="translate(25.6 25.6) scale(0.8)">{mascot_body(p, weight)}</g>'
    )


def mascot_svg(p: Palette, title: str = "Weavon panda", size: int | None = 256) -> str:
    dims = f' width="{size}" height="{size}"' if size else ""
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"{dims} role="img">'
        f"<title>{title}</title>{mascot_badge_body(p)}</svg>\n"
    )


def head_body(p: Palette, weight: float = 1.08) -> str:
    """Returns the panda head on a warm off-white rounded tile in the 32 by 32 box."""
    stroke_attr = f' stroke="{p.border}" stroke-width="1"' if p.border else ""
    return (
        f'<rect x="0.75" y="0.75" width="30.5" height="30.5" rx="8.5" fill="{p.bg}"{stroke_attr}/>'
        f'<g transform="translate(3.2 3.2) scale(0.1)">{mascot_body(p, weight)}</g>'
    )


def head_svg(p: Palette, size: int = 32, weight: float = 1.08) -> str:
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="{size}" height="{size}">'
        f"<title>Weavon</title>{head_body(p, weight)}</svg>\n"
    )


THEME_STYLE = (
    "<style>svg{--panda-ink:#13171d;--panda-face:#fcfbf8;--panda-bg:#f3efe6;--panda-border:#ddd5c7}"
    "@media (prefers-color-scheme: dark){svg{--panda-border:#ebe6da}}</style>"
)


def themed_mascot_svg() -> str:
    """Returns the mascot file that follows the light or dark setting of the viewer."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256" role="img">'
        f"<title>Weavon panda</title>{THEME_STYLE}{mascot_badge_body(THEMED)}</svg>\n"
    )


def avatar_svg() -> str:
    """Returns the 512 by 512 avatar: the panda on warm off-white.

    The far edge of each ear is at 81% of the radius of the inscribed circle,
    so a round crop of the avatar keeps the ears.
    """
    scale = 1.4
    offset = 256 - 128 * scale
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512" role="img">'
        f'<title>Weavon</title><rect width="512" height="512" fill="{OFF_WHITE}"/>'
        f'<g transform="translate({_n(offset)} {_n(offset)}) scale({scale:g})">{mascot_body(LIGHT)}</g></svg>\n'
    )


# --------------------------------------------------------------------------
# Logo 04, "Origami": a document page whose two folded top corners are the
# ears, with the eye patches and the nose of the panda. It is drawn in one
# ink in a 64 by 64 box. The marks in the site header, the footer and the
# favicon use it.

ORIGAMI_PAGE = "M22 8H42L54 20V57H10V20Z"
ORIGAMI_EARS = ("M22 8V20H10Z", "M42 8V20H54Z")
ORIGAMI_FEATURES = (
    '<ellipse cx="24.5" cy="35.5" rx="4.6" ry="6.6" transform="rotate(32 24.5 35.5)"/>'
    '<ellipse cx="39.5" cy="35.5" rx="4.6" ry="6.6" transform="rotate(-32 39.5 35.5)"/>'
    '<ellipse cx="32" cy="46" rx="3.6" ry="2.6"/>'
)


def origami_body(ink: str) -> str:
    """Returns the elements of logo 04 in the 64 box. The ears have classes so CSS can fold them."""
    line = f'stroke="{ink}" stroke-width="4.5" stroke-linejoin="round"'
    left, right = ORIGAMI_EARS
    return (
        f'<path d="{ORIGAMI_PAGE}" fill="none" {line}/>'
        f'<path class="mk-ear mk-ear-l" d="{left}" fill="{ink}" {line}/>'
        f'<path class="mk-ear mk-ear-r" d="{right}" fill="{ink}" {line}/>'
        f'<g fill="{ink}">{ORIGAMI_FEATURES}</g>'
    )


def origami_svg(ink: str, style: str = "") -> str:
    """Returns logo 04 as a 32 by 32 file. `style` is an optional <style> element."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="32" height="32">'
        f'<title>Weavon</title>{style}<g transform="scale(0.5)">{origami_body(ink)}</g></svg>\n'
    )


MONO_INK, MONO_PAPER = "#0b0b0b", "#fafafa"
FAVICON_STYLE = f"<style>svg{{color:{MONO_INK}}}@media (prefers-color-scheme: dark){{svg{{color:{MONO_PAPER}}}}}</style>"


def favicon_svg() -> str:
    """Returns logo 04 in dark ink, or in light ink when the browser uses a dark theme."""
    return origami_svg("currentColor", FAVICON_STYLE)


def origami_logo_svg(ink: str, bg: str, border: str, title: str = "Weavon origami mark") -> str:
    """Returns logo 04 centered on a crisp monochrome rounded tile in a 256 by 256 box."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256" role="img">'
        f"<title>{title}</title>"
        f'<rect x="2" y="2" width="252" height="252" rx="56" fill="{bg}" stroke="{border}" stroke-width="3"/>'
        f'<g transform="translate(32 32) scale(3)">{origami_body(ink)}</g></svg>\n'
    )


def origami_themed_svg() -> str:
    """Returns the adaptive light/dark logo 04 badge in a 256 by 256 box."""
    style = (
        "<style>svg{--mark-ink:#0b0b0b;--mark-bg:#fbfbfb;--mark-border:#e4e4e4}"
        "@media (prefers-color-scheme: dark){svg{--mark-ink:#fafafa;--mark-bg:#0b0b0b;--mark-border:#262626}}</style>"
    )
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256" role="img">'
        f"<title>Weavon origami mark</title>{style}"
        '<rect x="2" y="2" width="252" height="252" rx="56" fill="var(--mark-bg)" stroke="var(--mark-border)" stroke-width="3"/>'
        f'<g transform="translate(32 32) scale(3)">{origami_body("var(--mark-ink)")}</g></svg>\n'
    )


def origami_avatar_svg() -> str:
    """Returns the 512 by 512 monochrome logo 04 avatar for GitHub and web manifests."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512" role="img">'
        '<title>Weavon</title><rect width="512" height="512" fill="#fbfbfb"/>'
        f'<g transform="translate(96 96) scale(5)">{origami_body(MONO_INK)}</g></svg>\n'
    )


# --------------------------------------------------------------------------
# The live panda face of the homepage: the round panda head above, with
# parts that a script can move. The face keeps true panda colors in both
# themes: a white face, black ears and black eye patches. On a dark page a
# light rim outlines the silhouette. The CSS of the homepage gives the colors.

GLINT_DX, GLINT_DY, GLINT_R = 40.5, -8.5, 8.2
PAW_DX, PAW_Y, PAW_RX, PAW_RY = 50, 226, 25, 15
RULE_Y = 228  # the line the paws rest on


def _ear_pivot(side: int) -> tuple[float, float]:
    return AXIS + side * EAR_DX * 0.55, EAR_Y + EAR_R * 0.9


def panda_face_parts() -> tuple[str, str]:
    """Returns (head, paws): the SVG elements of the live panda in the 256 box."""
    rim = f'<path class="np-rim" d="{OUTLINE}" stroke-width="{_n(STROKE + 2 * RIM)}"/>'
    ears = []
    for side, name in ((-1, "l"), (1, "r")):
        x, y = AXIS + side * EAR_DX, EAR_Y
        px, py = _ear_pivot(side)
        ears.append(
            f'<g class="np-ear-g" data-ear="{name}" data-px="{_n(px)}" data-py="{_n(py)}">'
            f'<circle class="np-rim" cx="{_n(x)}" cy="{_n(y)}" r="{_n(EAR_R + RIM)}"/>'
            f'<circle class="np-ear" cx="{_n(x)}" cy="{_n(y)}" r="{_n(EAR_R)}"/></g>'
        )
    face = f'<path class="np-face" d="{OUTLINE}" stroke-width="{_n(STROKE)}"/>'
    patches = f'<g class="np-ink">{_patches()}</g>'
    eyes, happy = [], []
    for side in (-1, 1):
        gx, gy = AXIS + side * GLINT_DX, PATCH_Y + GLINT_DY
        eyes.append(f'<g class="np-eye"><circle class="np-glint" cx="{_n(gx)}" cy="{_n(gy)}" r="{_n(GLINT_R)}"/></g>')
        cx = AXIS + side * PATCH_DX
        happy.append(f'<path d="M{_n(cx - 14)} {_n(PATCH_Y + 6)}L{_n(cx)} {_n(PATCH_Y - 9)}L{_n(cx + 14)} {_n(PATCH_Y + 6)}"/>')
    nose = f'<path class="np-ink" d="{NOSE}"/>'
    head = rim + "".join(ears) + face + patches + "".join(eyes) + f'<g class="np-happy">{"".join(happy)}</g>' + nose
    paws = "".join(
        f'<ellipse class="np-paw" cx="{_n(AXIS + side * PAW_DX)}" cy="{PAW_Y}" rx="{PAW_RX}" ry="{PAW_RY}"/>' for side in (-1, 1)
    )
    return head, paws
