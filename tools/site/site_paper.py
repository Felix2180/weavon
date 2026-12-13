"""Build the paper models for the Overview page.

The x axis points right. The y axis points to the viewer. The z axis points up.
A parent group sets the position of each joint. JavaScript turns the joint in
the local coordinates of that group.
"""

from __future__ import annotations

import math
from html import escape

import brand


def num(value: float) -> str:
    return f"{value:.2f}".rstrip("0").rstrip(".")


def pose(x: float = 0, y: float = 0, z: float = 0, rz: float = 0, ry: float = 0, rx: float = 0, lift: float = 0) -> str:
    parts = [f"translate3d({num(x)}px,{num(y)}px,{num(z)}px)"] if x or y or z else []
    parts += [f"rotate{axis}({num(angle)}deg)" for axis, angle in (("Z", rz), ("Y", ry), ("X", rx)) if angle]
    if lift:
        parts.append(f"translateY({num(-lift)}px)")
    return " ".join(parts)


def node(kind: str, cls: str, j: str, style: list[str], inner: str) -> str:
    attrs = f' class="{kind} {cls}"' if cls else f' class="{kind}"'
    if j:
        attrs += f' data-j="{j}"'
    if style:
        attrs += f' style="{";".join(style)}"'
    return f"<i{attrs}>{inner}</i>"


def group(inner: str, j: str = "", cls: str = "", style: str = "", **p: float) -> str:
    tf = pose(**p)
    return node("g", cls, j, [*([f"transform:{tf}"] if tf else []), *([style] if style else [])], inner)


def face(w: float, h: float, cls: str = "", inner: str = "", j: str = "", **p: float) -> str:
    tf = pose(**p)
    return node("f", cls, j, [f"width:{num(w)}px", f"height:{num(h)}px", *([f"transform:{tf}"] if tf else [])], inner)


def up(w: float, h: float, x: float = 0, y: float = 0, z: float = 0, rz: float = 0, cls: str = "", inner: str = "", j: str = "") -> str:
    """A face that stands on (x, y, z), faces +y, and is h high."""
    return face(w, h, cls, inner, j, x=x, y=y, z=z, rz=rz, rx=-90, lift=h)


def box(x: float, y: float, z: float, w: float, d: float, h: float, top: str = "", front: str = "s1", side: str = "s2", inner: str = "", top_inner: str = "") -> str:
    """A box with its low corner at (x, y, z), w wide on x, d deep on y, and h high. It has no bottom face."""
    return (
        face(w, h, side, x=x + w, y=y, z=z + h, rz=180, rx=-90)
        + face(d, h, side, x=x + w, y=y + d, z=z + h, rz=-90, rx=-90)
        + face(d, h, front, x=x, y=y, z=z + h, rz=90, rx=-90)
        + face(w, h, front, inner, x=x, y=y + d, z=z + h, rx=-90)
        + face(w, d, top, top_inner, x=x, y=y, z=z + h)
    )


def lines(*widths: int) -> str:
    return "".join(f'<span class="ln" style="width:{w}%"></span>' for w in widths)


def page_svg(w: int, h: int, ear: int) -> str:
    return (
        f'<svg viewBox="0 0 {w} {h}"><path class="pp" d="M.75 .75H{w - ear}L{w - .75} {ear}V{h - .75}H.75Z"/>'
        f'<path class="pd" d="M{w - ear} .75V{ear}H{w - .75}Z"/></svg>'
    )


BELT = '<span class="bm" data-j="belt"></span>'


def shadow(w: float, d: float, x: float = 0, y: float = 0) -> str:
    return face(w, d, "sh", x=x - w / 2, y=y - d / 2, z=0.3)


FAN = ("MD", "TEX", "DOCX", "HTML", "PDF", "EPUB", "ODT")


def formats() -> str:
    cards = "".join(
        group(
            group(up(76, 100, x=-38, z=-14, cls="sv", inner=f'{page_svg(76, 100, 16)}<b class="lb v">{label}</b><span class="tx">{lines(70, 92, 84, 56)}</span>'), j="card", ry=(i - 3) * 19.4),
            y=(i - 3) * 2.4, z=36,
        )
        for i, label in enumerate(FAN)
    )
    rivet = up(12, 12, x=-6, y=10, z=30, cls="k rnd")
    return shadow(250, 64, y=4) + box(-40, -14, 0, 80, 30, 24) + cards + rivet


def parity(pct: str) -> str:
    def pan(side: int, label: str, j: str) -> str:
        sheets = "".join(face(40, 28, "pa", lines(80, 60, 72), x=-20, y=-14 - k, z=-63.4 + k * 1.6, rz=side * 4 * (k + 1)) for k in range(2))
        load = group(sheets, j="load") if j else sheets
        threads = "".join(group(up(1.2, 62.8, x=-0.6, cls="k"), x=side_x, z=-58, ry=-side_x / 24 * 22.5) for side_x in (-24, 24))
        return group(group(threads + box(-32, -20, -74, 64, 40, 10, inner=f'<b class="lb ct">{label}</b>') + load, j="hang"), x=side * 104)

    beam = group(
        group(box(-112, -4, -3, 224, 8, 6) + up(3, 26, x=-1.5, y=4.5, z=3, cls="k") + pan(-1, "pandoc", "") + pan(1, "weavon", "load"), j="beam"),
        z=150,
    )
    dial = up(48, 24, x=-24, y=-7, z=154, cls="sv", inner='<svg viewBox="0 0 48 24"><path class="pp" d="M.75 23.25A23.25 23.25 0 0 1 47.25 23.25Z"/><path class="tk" d="M24 3v6M10 8.5l3 4.5M38 8.5l-3 4.5M4 18l5 2M44 18l-5 2"/></svg>')
    return (
        shadow(280, 70)
        + box(-56, -24, 0, 112, 48, 20, inner=f'<b class="lb ct">{escape(pct)} stored</b>')
        + box(-5, -5, 20, 10, 10, 128)
        + dial
        + beam
    )


def filters() -> str:
    belt = box(-170, -20, 0, 340, 40, 6, top="belt", top_inner=BELT)
    rollers = box(-182, -22, 0, 12, 44, 12, top="s1") + box(170, -22, 0, 12, 44, 12, top="s1")
    posts = "".join(box(x, y, 0, 10, 8, 90) for x in (-36, 26) for y in (-29, 21))
    lintel = box(-44, -31, 90, 88, 60, 24, top="s1", inner='<b class="lb ct big">lua</b>')
    tiles = group("".join(
        group(
            up(40, 54, x=-20, cls="flip", inner='<b class="gl it">a</b><b class="lb sm">Emph</b>')
            + up(40, 54, x=20, rz=180, cls="flip", inner='<b class="gl bd">a</b><b class="lb sm">Strong</b>'),
            j="tile", x=-140 + i * 70, rz=180 if -140 + i * 70 > 0 else 0,
        )
        for i in range(5)
    ), z=6)
    return shadow(380, 70) + belt + rollers + posts + tiles + lintel


WORDS = ((18, 26, 12, 30, 16), (22, 14, 28, 20), (30, 16, 24, 18, 10), (14, 26, 18, 22))


def forme_lines(width: int) -> str:
    out = []
    for row, words in enumerate(WORDS):
        x = 0
        for w in words:
            out.append(f'<span class="wd" data-j="word" data-row="{row}" style="width:{w}px;left:{x}px;top:{8 + row * 11}px"></span>')
            x += w + 4
    return f'<span class="fm" style="width:{width}px">{"".join(out)}</span>'


def pdf() -> str:
    bed = box(-80, -36, 0, 160, 72, 22)
    forme = face(136, 58, "forme", forme_lines(120), x=-68, y=-29, z=22.6)
    printed = f'<span class="pr" data-j="print"><span class="tx">{lines(100, 100, 100, 64)}</span><b class="lb sm">1</b></span>'
    platen = group(group(box(-74, 0, 0, 148, 74, 8, top="s1") + face(148, 74, "pa", printed, x=-74, y=74, z=-0.3, rx=180), j="platen", rx=80), y=-38, z=25)
    wheel = group(group(face(76, 76, "sv rnd", '<svg viewBox="0 0 76 76"><circle class="pp" cx="38" cy="38" r="37.25"/><circle class="pp" cx="38" cy="38" r="29"/><path class="tk" d="M38 9V67M9 38H67M17.5 17.5l41 41M58.5 17.5l-41 41"/><circle class="pd" cx="38" cy="38" r="6"/><circle class="pd" cx="38" cy="13" r="4.5"/></svg>', x=-38, z=-38, rx=-90, lift=76), j="wheel", ry=308), x=-120, y=4, z=48)
    frame = up(12, 52, x=-126, y=-4, cls="s2") + box(-118, -4, 44, 38, 8, 8)
    tray = "".join(face(58, 44, "pa", lines(90, 100, 76, 88, 50), x=34 + k * 3, y=46 - k * 2, z=0.5 + k * 1.4, rz=-6 + k * 3) for k in range(3))
    return shadow(320, 110, x=-10, y=10) + bed + forme + frame + wheel + tray + platen


SURFACES = (("Books", -152), ("Diff", -121), ("RAG", -90), ("MCP", -59), ("HTTP", -28))
HUB = (0.0, 34.0)
RING = (0.0, -2.0, 128.0)


def terminal(label: str) -> str:
    if label == "Books":
        art = group(up(26, 32, rz=123, cls="pa", inner=lines(80, 64, 72)) + up(26, 32, rz=57, cls="pa", inner=lines(80, 64, 72)) + box(-2, -3, 0, 4, 4, 32, front="k", side="k"), y=-14)
    elif label == "Diff":
        art = up(24, 32, x=-27, rz=8, cls="pa", inner='<span class="tx"><span class="ln del" style="width:80%"></span>' + lines(60, 72) + "</span>") + up(24, 32, x=3, y=-3, rz=-8, cls="pa", inner='<span class="tx"><span class="ln ins" style="width:80%"></span>' + lines(70, 56) + "</span>")
    elif label == "RAG":
        art = "".join(face(30, 20, "pa", '<span class="cb"></span>' + lines(70, 50), x=-15 + k * 2, y=-10 - k * 2, z=0.5 + k * 5) for k in range(4))
    elif label == "MCP":
        art = box(-13, -8, 0, 26, 16, 18) + box(-8, -2, 18, 4, 4, 10, front="k", side="k") + box(4, -2, 18, 4, 4, 10, front="k", side="k")
    else:
        art = up(38, 30, x=-19, cls="pa", inner='<span class="bar"></span>' + lines(80, 60, 70))
    return art + up(44, 13, x=-22, y=16, cls="plate", inner=f'<b class="lb ct">{label}</b>')


def surfaces() -> str:
    hx, hy = HUB
    cx, cy, r = RING
    paths, ends = [], []
    for label, angle in SURFACES:
        tx, ty = cx + r * math.cos(math.radians(angle)), cy + r * math.sin(math.radians(angle))
        length = math.hypot(tx - hx, ty - hy) - 76
        heading = math.degrees(math.atan2(ty - hy, tx - hx))
        half = length / 2
        strip = face(half, 12, "strip", x=48, y=-6)
        fold = group(group(face(half, 12, "strip", x=0, y=-6), j="fold"), x=48 + half, z=0.2)
        packet = group(box(-5, -5, 0.6, 10, 10, 10, top="k"), j="pkt", style=f"--len:{num(length)}", x=48)
        paths.append(group(strip + fold + packet, x=hx, y=hy, z=0.4, rz=heading))
        ends.append(group(terminal(label), x=tx, y=ty))
    mark = up(72, 72, x=-36, y=6, z=6, cls="sv", inner=f'<svg viewBox="0 0 64 64" class="mk3"><path d="{brand.ORIGAMI_PAGE}" class="pp"/>{brand.origami_body("currentColor")}</svg>')
    hub = group(box(-40, -22, 0, 80, 44, 14) + group(group(mark, j="mark"), z=10), x=hx, y=hy)
    return shadow(390, 230, y=-20) + "".join(paths) + "".join(ends) + hub


MAT = (
    '<svg class="dio-mat" viewBox="0 0 440 440" aria-hidden="true">'
    '<g class="reg"><circle cx="24" cy="24" r="6"/><path d="M12 24h24M24 12v24"/><circle cx="416" cy="24" r="6"/><path d="M404 24h24M416 12v24"/></g>'
    '<path class="ink-h" d="M16 386H424"/><path class="ink-h" d="'
    + "".join(f"M16 {y}h{8 if y % 64 == 24 else 4}" for y in range(24, 417, 16))
    + '"/><path class="ink-h" d="M220 378v16M96 382v8M158 382v8M282 382v8M344 382v8"/></svg>'
)


def diorama(keys: list[str], pct: str) -> str:
    models = {"formats": formats(), "parity": parity(pct), "filters": filters(), "pdf": pdf(), "surfaces": surfaces()}
    stages = "".join(f'<i class="g st{" on" if i == 0 else ""}" data-k="{k}">{models[k]}</i>' for i, k in enumerate(keys))
    turntable = face(290, 290, "tt", x=-145, y=-145)
    world = group(group(group(turntable + stages, rz=-18), j="orb"), cls="cam")
    return f'<div class="dio p3" id="dio" role="button" tabindex="0" aria-label="Move the paper model" aria-keyshortcuts="ArrowLeft ArrowRight ArrowUp ArrowDown">{MAT}<div class="dio-w">{world}</div></div>'


def tray(x: float, j: str, inner: str) -> str:
    sheets = "".join(group(group(up(22, 28, x=-11, cls="sv", inner=page_svg(22, 28, 6) + inner), j=j if k == 2 else ""), y=-6 + k * 4, z=6, rx=16 - k * 2) for k in range(3))
    return group(box(-20, -14, 0, 40, 26, 6) + sheets, x=x)


def pipe() -> str:
    belt = box(-148, -9, 0, 296, 18, 5, top="belt", top_inner=BELT)

    def leaf(x: int) -> str:
        return group(group(up(16, 11, x=-8, cls="k"), j="leaf"), x=x, y=-14, z=5)

    def stem(x: int, angle: int) -> str:
        return group(up(1.6, 18, x=-0.8, cls="k"), x=x, y=-14, z=16, ry=angle)

    tree = (
        box(-24, -20, 0, 48, 12, 5)
        + stem(-14, 52) + stem(14, -52)
        + leaf(-16) + leaf(16)
        + group(group(up(18, 12, x=-9, cls="k"), j="root"), y=-14, z=27)
    )
    out_mark = '<b class="kd" data-j="kind">html</b>'
    tokens = "".join(group(up(20, 26, x=-10, cls="sv", inner=page_svg(20, 26, 6) + f'<span class="tx">{lines(80, 60, 70)}</span>'), j="tok", cls="off") for _ in range(3))
    labels = "".join(f'<span class="pl" style="left:{x}px">{t}</span>' for x, t in ((74, "in"), (240, "AST"), (406, "out")))
    world = group(belt + tray(-166, "src", f'<span class="tx">{lines(80, 60, 70)}</span>') + tree + tray(166, "dst", out_mark) + tokens, cls="cam")
    return f'<div class="pipe p3" id="pipe" role="button" tabindex="0" aria-label="Replay document conversion"><div class="pipe-w">{world}{labels}</div></div>'
