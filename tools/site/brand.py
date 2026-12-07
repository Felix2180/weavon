"""The Weavon origami document mark geometry.

`build_site.py` writes each SVG file from the functions here so the README logo,
the site mark, the favicon, and the social card share one exact geometry.
"""

from __future__ import annotations

# --------------------------------------------------------------------------
# The origami mark is a document page with two folded top corners, drawn in
# one ink in a 64 by 64 box. The marks in the site header, the footer, and the
# favicon use it.

ORIGAMI_PAGE = "M22 8H42L54 20V57H10V20Z"
ORIGAMI_EARS = ("M22 8V20H10Z", "M42 8V20H54Z")
ORIGAMI_FEATURES = (
    '<ellipse cx="24.5" cy="35.5" rx="4.6" ry="6.6" transform="rotate(32 24.5 35.5)"/>'
    '<ellipse cx="39.5" cy="35.5" rx="4.6" ry="6.6" transform="rotate(-32 39.5 35.5)"/>'
    '<ellipse cx="32" cy="46" rx="3.6" ry="2.6"/>'
)


def origami_body(ink: str) -> str:
    """Returns the elements of the origami mark in the 64 box. The folds have classes so CSS can animate them."""
    line = f'stroke="{ink}" stroke-width="4.5" stroke-linejoin="round"'
    left, right = ORIGAMI_EARS
    return (
        f'<path d="{ORIGAMI_PAGE}" fill="none" {line}/>'
        f'<path class="mk-ear mk-ear-l" d="{left}" fill="{ink}" {line}/>'
        f'<path class="mk-ear mk-ear-r" d="{right}" fill="{ink}" {line}/>'
        f'<g fill="{ink}">{ORIGAMI_FEATURES}</g>'
    )


def origami_svg(ink: str, style: str = "") -> str:
    """Returns the origami mark as a 32 by 32 file. `style` is an optional <style> element."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="32" height="32">'
        f'<title>Weavon</title>{style}<g transform="scale(0.5)">{origami_body(ink)}</g></svg>\n'
    )


MONO_INK, MONO_PAPER = "#0b0b0b", "#fafafa"
FAVICON_STYLE = f"<style>svg{{color:{MONO_INK}}}@media (prefers-color-scheme: dark){{svg{{color:{MONO_PAPER}}}}}</style>"


def favicon_svg() -> str:
    """Returns the origami mark in dark ink, or in light ink when the browser uses a dark theme."""
    return origami_svg("currentColor", FAVICON_STYLE)


def origami_logo_svg(ink: str, bg: str, border: str, title: str = "Weavon origami mark") -> str:
    """Returns the origami mark centered on a crisp monochrome rounded tile in a 256 by 256 box."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256" role="img">'
        f"<title>{title}</title>"
        f'<rect x="2" y="2" width="252" height="252" rx="56" fill="{bg}" stroke="{border}" stroke-width="3"/>'
        f'<g transform="translate(32 32) scale(3)">{origami_body(ink)}</g></svg>\n'
    )


def origami_themed_svg() -> str:
    """Returns the adaptive light and dark origami mark badge in a 256 by 256 box."""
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
    """Returns the 512 by 512 monochrome origami avatar for GitHub and web manifests."""
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512" role="img">'
        '<title>Weavon</title><rect width="512" height="512" fill="#fbfbfb"/>'
        f'<g transform="translate(96 96) scale(5)">{origami_body(MONO_INK)}</g></svg>\n'
    )
