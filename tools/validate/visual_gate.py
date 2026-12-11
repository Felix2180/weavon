#!/usr/bin/env python3
"""Renders each PDF of the corpus manifest and checks it for missing glyphs and for changed pages.

Two checks make records:

- `tofu`: the conversion reported `W_PDF_GLYPH_MISSING`, or the PDF text has
  more U+FFFD, U+25A1 or `?` characters than the source text.
- `ssim`: each page has a mean SSIM score of at least --min-ssim against the
  page of the reference, and each 8x8 tile of the page has an SSIM score of at
  least --min-tile-ssim. The reference of an output with `--pdf-standard` is
  the same conversion with no standard (`standard`). With --baseline, the
  reference is also the output with the same name in the manifest of a
  different run (`baseline`).

Each failed or missing record fails the run (exit 1). A missing pdftoppm or
pdftotext gives exit 77.

    python3 -B tools/validate/visual_gate.py [--manifest FILE] [--baseline FILE]
        [--out FILE] [--dpi N] [--min-ssim X] [--min-tile-ssim X]
        [--pdftoppm CMD] [--pdftotext CMD]
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
import zipfile
from dataclasses import dataclass
from pathlib import Path

import corpus
from tool_missing import EXIT_TOOL_MISSING, ToolMissing

OUT = corpus.ROOT / "bench/visual/result.json"
DPI = 50
MIN_SSIM = 0.99
MIN_TILE_SSIM = 0.9
TILE = 8
GLYPH_MISSING = "W_PDF_GLYPH_MISSING"
TOFU_MARKS = {"�": "U+FFFD", "□": "U+25A1", "?": "U+003F"}
SOURCE_PARTS = (".xml", ".xhtml", ".html", ".htm", ".opf", ".ncx", ".rels")
RENDER_SECONDS = 300


@dataclass(frozen=True)
class Page:
    width: int
    height: int
    pixels: bytes


@dataclass(frozen=True)
class NotRendered:
    reason: str


def parse_pgm(data: bytes) -> Page:
    match = re.match(rb"P5\s+(\d+)\s+(\d+)\s+255\s", data)
    if match is None:
        raise ValueError("not an 8-bit binary PGM file")
    width, height = int(match.group(1)), int(match.group(2))
    pixels = data[match.end():match.end() + width * height]
    if len(pixels) != width * height:
        raise ValueError("the PGM file is shorter than its size")
    return Page(width, height, pixels)


def tile_ssim(a: bytes, b: bytes) -> float:
    n = len(a)
    mean_a, mean_b = sum(a) / n, sum(b) / n
    var_a = sum(v * v for v in a) / n - mean_a * mean_a
    var_b = sum(v * v for v in b) / n - mean_b * mean_b
    cov = sum(p * q for p, q in zip(a, b)) / n - mean_a * mean_b
    c1, c2 = (0.01 * 255) ** 2, (0.03 * 255) ** 2
    return ((2 * mean_a * mean_b + c1) * (2 * cov + c2)) / ((mean_a**2 + mean_b**2 + c1) * (var_a + var_b + c2))


@dataclass(frozen=True)
class Score:
    mean: float
    worst_tile: float


def page_ssim(a: Page, b: Page) -> Score:
    if a.pixels == b.pixels:
        return Score(1.0, 1.0)
    scores = []
    for y in range(0, a.height, TILE):
        for x in range(0, a.width, TILE):
            width, height = min(TILE, a.width - x), min(TILE, a.height - y)
            rows = range(y * a.width + x, (y + height) * a.width + x, a.width)
            tile_a = b"".join(a.pixels[r:r + width] for r in rows)
            tile_b = b"".join(b.pixels[r:r + width] for r in rows)
            scores.append(1.0 if tile_a == tile_b else tile_ssim(tile_a, tile_b))
    return Score(sum(scores) / len(scores), min(scores))


def compare(pages: list[Page], reference: list[Page]) -> tuple[Score, str]:
    if len(pages) != len(reference):
        return Score(0.0, 0.0), f"{len(pages)} pages, the reference has {len(reference)}"
    scores = []
    for number, (page, ref) in enumerate(zip(pages, reference), 1):
        if (page.width, page.height) != (ref.width, ref.height):
            return Score(0.0, 0.0), f"page {number} is {page.width}x{page.height}, the reference is {ref.width}x{ref.height}"
        scores.append(page_ssim(page, ref))
    if not scores:
        return Score(1.0, 1.0), "no pages"
    worst = min(range(len(scores)), key=lambda i: (scores[i].worst_tile, scores[i].mean))
    return Score(min(s.mean for s in scores), min(s.worst_tile for s in scores)), f"lowest tile SSIM on page {worst + 1} of {len(scores)}"


def render(pdftoppm: list[str], pdf: Path, dpi: int) -> list[Page]:
    with tempfile.TemporaryDirectory() as temp:
        prefix = Path(temp) / "page"
        proc = subprocess.run([*pdftoppm, "-r", str(dpi), "-gray", str(pdf), str(prefix)], capture_output=True, text=True, timeout=RENDER_SECONDS)
        if proc.returncode != 0:
            raise ValueError(f"pdftoppm exit {proc.returncode}: {proc.stderr.strip()[-300:]}")
        files = sorted(Path(temp).glob("page-*.pgm"), key=lambda p: int(p.stem.rsplit("-", 1)[1]))
        return [parse_pgm(f.read_bytes()) for f in files]


def source_text(path: Path) -> str:
    if zipfile.is_zipfile(path):
        with zipfile.ZipFile(path) as package:
            parts = [package.read(name) for name in package.namelist() if name.endswith(SOURCE_PARTS)]
        return re.sub(r"<[^>]*>", " ", b" ".join(parts).decode("utf-8", "ignore"))
    return path.read_bytes().decode("utf-8", "ignore")


def record(output: dict, check: str, profile: str, verdict: str, rules: list[str], detail: str = "", score: Score | None = None) -> dict:
    result = {
        "id": output["id"],
        "input": output["input"],
        "args": output["args"],
        "check": check,
        "profile": profile,
        "verdict": verdict,
        "rules": rules,
        "detail": detail,
    }
    if score is not None:
        result["score"] = round(score.mean, 5)
        result["tile_score"] = round(score.worst_tile, 5)
    return result


def check_tofu(pdftotext: list[str], folder: Path, output: dict) -> dict:
    proc = subprocess.run([*pdftotext, "-enc", "UTF-8", str(folder / output["id"]), "-"], capture_output=True, timeout=RENDER_SECONDS)
    if proc.returncode != 0:
        return record(output, "tofu", "glyphs", "error", [], f"pdftotext exit {proc.returncode}")
    text = proc.stdout.decode("utf-8", "replace")
    source = source_text(corpus.ROOT / output["input"])
    rules = [GLYPH_MISSING] if GLYPH_MISSING in output["diagnostics"] else []
    rules += [
        f"{name} {text.count(mark)} in the PDF, {source.count(mark)} in the source"
        for mark, name in TOFU_MARKS.items()
        if text.count(mark) > source.count(mark)
    ]
    return record(output, "tofu", "glyphs", "fail" if rules else "pass", rules)


def check_pages(output: dict, own: list[Page] | NotRendered, reference_id: str, reference: list[Page] | NotRendered, profile: str, min_ssim: float, min_tile_ssim: float) -> dict:
    for name, value in ((output["id"], own), (reference_id, reference)):
        if isinstance(value, NotRendered):
            return record(output, "ssim", profile, "error", [], f"{name}: {value.reason}")
    score, detail = compare(own, reference)
    rules = []
    if score.mean < min_ssim:
        rules.append(f"SSIM {score.mean:.4f} below {min_ssim}")
    if score.worst_tile < min_tile_ssim:
        rules.append(f"tile SSIM {score.worst_tile:.4f} below {min_tile_ssim}")
    return record(output, "ssim", profile, "fail" if rules else "pass", rules, f"{detail} against {reference_id}", score)


def render_all(pdftoppm: list[str], folder: Path, outputs: list[dict], dpi: int) -> dict[str, list[Page] | NotRendered]:
    pages: dict[str, list[Page] | NotRendered] = {}
    for output in outputs:
        if not output["converted"]:
            pages[output["id"]] = NotRendered("the conversion failed")
            continue
        try:
            pages[output["id"]] = render(pdftoppm, folder / output["id"], dpi)
        except ValueError as error:
            pages[output["id"]] = NotRendered(str(error))
    return pages


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--manifest", type=Path, default=corpus.OUT / corpus.MANIFEST)
    parser.add_argument("--baseline", type=Path, help="manifest of a reference run, for example of the base commit")
    parser.add_argument("--out", type=Path, default=OUT)
    parser.add_argument("--dpi", type=int, default=DPI)
    parser.add_argument("--min-ssim", type=float, default=MIN_SSIM)
    parser.add_argument("--min-tile-ssim", type=float, default=MIN_TILE_SSIM)
    parser.add_argument("--pdftoppm", help="pdftoppm command (default: $PDFTOPPM, then pdftoppm)")
    parser.add_argument("--pdftotext", help="pdftotext command (default: $PDFTOTEXT, then pdftotext)")
    args = parser.parse_args(argv)
    try:
        pdftoppm = corpus.tool_command(args.pdftoppm, "PDFTOPPM", "pdftoppm")
        pdftotext = corpus.tool_command(args.pdftotext, "PDFTOTEXT", "pdftotext")
    except ToolMissing as error:
        print(f"visual_gate: {error}", file=sys.stderr)
        return EXIT_TOOL_MISSING
    manifest = corpus.load_manifest(args.manifest)
    folder = args.manifest.parent
    pdfs = [o for o in manifest["outputs"] if o["kind"] == "pdf"]
    pages = render_all(pdftoppm, folder, pdfs, args.dpi)
    records = [check_tofu(pdftotext, folder, o) for o in pdfs if o["converted"]]
    for output in pdfs:
        if output["converted"] and output["reference"]:
            reference = pages.get(output["reference"], NotRendered("not in the manifest"))
            records.append(check_pages(output, pages[output["id"]], output["reference"], reference, "standard", args.min_ssim, args.min_tile_ssim))
    if args.baseline:
        baseline = corpus.load_manifest(args.baseline)
        base_pdfs = [o for o in baseline["outputs"] if o["kind"] == "pdf"]
        base_pages = render_all(pdftoppm, args.baseline.parent, base_pdfs, args.dpi)
        for output in pdfs:
            if output["converted"]:
                reference = base_pages.get(output["id"], NotRendered("not in the baseline manifest"))
                records.append(check_pages(output, pages[output["id"]], output["id"], reference, "baseline", args.min_ssim, args.min_tile_ssim))
    problems = corpus.conversion_problems(manifest["outputs"])
    problems += [f"{r['id']}: {r['check']} {r['profile']} {r['verdict']}: {'; '.join(r['rules']) or r['detail']}" for r in records if r["verdict"] != "pass"]
    version = subprocess.run([*pdftoppm, "-v"], capture_output=True, text=True).stderr.strip().partition("\n")[0]
    corpus.write_receipt(args.out, "visual", manifest, {"pdftoppm": version}, records, problems)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
