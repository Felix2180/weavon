"""Compare the advance widths of each Office font with its open replacement.

Exit codes: 0 when each selected pair and style has equal widths on all test
strings, 1 when one differs or cannot be measured, 2 for a tool error.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import mmap
import os
import random
import shutil
import sys
import tarfile
import tempfile
import urllib.request
import zipfile
from dataclasses import dataclass
from fractions import Fraction
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sfnt  # noqa: E402

STYLES = ("Regular", "Bold", "Italic", "Bold Italic")
STYLE_NAMES = {*STYLES, "Oblique", "Bold Oblique"}
SEED = 20261209
STRING_COUNT = 1000
TOLERANCE = Fraction(1, 2)
SHOWN_STRINGS = 5
LISTED_SHARE = Fraction(1, 5)
MANIFEST = Path(__file__).with_name("open_fonts.json")

WGL4_LATIN_AND_PUNCTUATION = (
    0x0192, 0x01FA, 0x01FB, 0x01FC, 0x01FD, 0x01FE, 0x01FF, 0x02C6, 0x02C7,
    0x02C9, 0x02D8, 0x02D9, 0x02DA, 0x02DB, 0x02DC, 0x02DD, 0x2013, 0x2014,
    0x2015, 0x2017, 0x2018, 0x2019, 0x201A, 0x201B, 0x201C, 0x201D, 0x201E,
    0x2020, 0x2021, 0x2022, 0x2026, 0x2030, 0x2032, 0x2033, 0x2039, 0x203A,
    0x203C, 0x203E, 0x2044, 0x20AC, 0x2116, 0x2122,
)
POOL = tuple(range(0x20, 0x7F)) + tuple(range(0xA0, 0x180)) + WGL4_LATIN_AND_PUNCTUATION

WORDS = (
    "the", "Word", "document", "paragraph", "justified", "hyphenation",
    "Table", "Figure", "WAVE", "AVATAR", "Typography", "office", "ffl",
    "1234567890", "(a)", "[b]", "{c}", "#&@%", "x = y + 1", "Quick brown fox",
    "Résumé", "naïve", "façade", "coöperate", "Œuvre", "Ærø", "Ångström",
    "Straße", "Łódź", "Česká", "Ğüneş", "œil", "Ünïcödé", "€100.00", "£42",
    "¥7", "©2026", "«quote»", "“quoted”", "‘single’", "a—b", "1–2", "wait…",
    "5‰", "†‡", "•item", "x² y³", "½ ¼ ¾", "™", "§ ¶",
)

LINE_LENGTH = 80
PROSE = (
    "A letter of 12 May 2026 asks the board to approve the budget for the next year. The total is "
    "$4,750,000, which is 6.5% more than the budget of 2025. Most of the increase pays for two new "
    "staff members and for the repair of the roof of the north building. The finance committee read "
    "the draft on 3 April and asked for three changes: a clear table of costs, a list of the risks, "
    "and a date for each payment. Section 2 of the report gives the table; section 3 gives the risks. "
    "If the board approves the budget at its meeting in June, the work on the roof can start in July "
    "and end before the winter. The committee recommends approval. Questions about the figures go to "
    "the treasurer (phone 555-0142) before 30 May. Each member receives a printed copy, and the full "
    "report is on the shared drive under Finance/2026/Budget. The minutes of the last meeting state "
    "that the vote needs a majority of the members who are present, and at least seven votes in total. "
    "Table 4 lists the quotes from three companies. Quality Roofing Ltd. asks for $212,400 and needs "
    "nine weeks; Jackson & Wilde asks for $198,950 and needs eleven weeks; the third company did not "
    "give a price for the gutters. The committee prefers the second quote, because its warranty is "
    "valid for 15 years and it includes the removal of the old materials. Figure 1 shows the plan of "
    "the roof with the areas that need new tiles (marked A to F). Area C is the most urgent: water "
    "comes into room 214 when it rains for more than an hour. The insurance company paid for an "
    "inspection in March, but it will not pay for the repair. Next year the board must also decide "
    "about the heating system, which is now 22 years old. An expert from the city visited the site "
    "on Friday, 17 October, and wrote a short report with four questions. Please send your answers "
    "to the secretary by e-mail, or put them in the box at the main office, before the next meeting."
)
LINES = tuple(PROSE[at : at + LINE_LENGTH] for at in range(0, len(PROSE) - LINE_LENGTH + 1, LINE_LENGTH))


def system_font_dirs() -> list[Path]:
    home = Path.home()
    return [
        Path(os.environ.get("WINDIR", r"C:\Windows")) / "Fonts",
        Path(os.environ.get("LOCALAPPDATA", home)) / "Microsoft" / "Windows" / "Fonts",
        Path("/System/Library/Fonts/Supplemental"),
        Path("/System/Library/Fonts"),
        Path("/Library/Fonts"),
        home / "Library" / "Fonts",
        Path("/usr/share/fonts"),
        home / ".local" / "share" / "fonts",
    ]


class ToolError(Exception):
    pass


@dataclass(frozen=True)
class Face:
    family: str
    style: str
    version: str
    licence: str
    sha256: str
    widths: dict[int, Fraction]

    def describe(self) -> dict[str, str]:
        return {
            "family": self.family,
            "style": self.style,
            "version": self.version,
            "licence": self.licence,
            "sha256": self.sha256,
        }


def sha256_of(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def map_file(path: Path) -> mmap.mmap:
    with path.open("rb") as stream:
        return mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ)


def load_face(path: Path, number: int = 0) -> Face:
    try:
        member = sfnt.members(map_file(path))[number]
        table = sfnt.names(member)
        units = sfnt.units_per_em(member)
        widths = {cp: Fraction(width * 1000, units) for cp, width in sfnt.advances(member).items()}
    except (OSError, ValueError, IndexError) as error:
        raise ToolError(f"{path}: cannot read the font: {error}") from error
    version = table.get(5, "").split(";")[0].strip()
    licence = table.get(14) or table.get(13, "")[:120]
    return Face(table.get(1, ""), table.get(2, ""), version, licence, sha256_of(path), widths)


def index_faces(dirs: list[Path]) -> dict[tuple[str, str], tuple[Path, int]]:
    found: dict[tuple[str, str], tuple[Path, int]] = {}
    for folder in dirs:
        for path in sorted(folder.rglob("*")):
            if path.name.startswith("._") or path.suffix.lower() not in {".ttf", ".otf", ".ttc"}:
                continue
            try:
                for number, member in enumerate(sfnt.members(map_file(path))):
                    table = sfnt.names(member)
                    if table.get(2) in STYLE_NAMES:
                        style = STYLES[sfnt.mac_style(member) & 3]
                        found.setdefault((table.get(1, ""), style), (path, number))
            except (OSError, ValueError):
                continue
    return found


def fetch(url: str, sha256: str, cache: Path) -> Path:
    folder = cache / sha256
    target = folder / url.rsplit("/", 1)[-1]
    if not (target.is_file() and sha256_of(target) == sha256):
        folder.mkdir(parents=True, exist_ok=True)
        partial = target.with_name(target.name + ".part")
        try:
            with urllib.request.urlopen(url, timeout=120) as response, partial.open("wb") as out:
                shutil.copyfileobj(response, out)
        except OSError as error:
            raise ToolError(f"{url}: download failed: {error}") from error
        actual = sha256_of(partial)
        if actual != sha256:
            partial.unlink()
            raise ToolError(f"{url}: sha256 is {actual}, the manifest pins {sha256}")
        partial.replace(target)
    unpacked = folder / "unpacked"
    if not unpacked.is_dir():
        if target.name.endswith(".zip"):
            with zipfile.ZipFile(target) as archive:
                archive.extractall(unpacked)
        elif target.name.endswith(".tar.gz"):
            with tarfile.open(target) as archive:
                archive.extractall(unpacked, filter="data")
    return folder


def test_strings(shared: set[int]) -> list[str]:
    strings = [word for word in WORDS if all(ord(char) in shared for char in word)]
    pool = [cp for cp in POOL if cp in shared] or sorted(shared)
    rng = random.Random(SEED)
    while pool and len(strings) < STRING_COUNT:
        strings.append("".join(chr(rng.choice(pool)) for _ in range(rng.randint(1, 24))))
    return strings


def thousandths(value: Fraction) -> float:
    return round(float(value), 3)


def compare(ref: Face, alt: Face) -> dict[str, object]:
    shared = ref.widths.keys() & alt.widths.keys()
    differing = [
        cp for cp in sorted(shared) if abs(ref.widths[cp] - alt.widths[cp]) >= TOLERANCE
    ]
    strings = test_strings(shared)
    differing_strings = []
    for text in strings:
        ref_width = sum(ref.widths[ord(char)] for char in text)
        alt_width = sum(alt.widths[ord(char)] for char in text)
        if abs(ref_width - alt_width) >= TOLERANCE:
            differing_strings.append([text, thousandths(ref_width), thousandths(alt_width)])
    max_diff = max((abs(ref.widths[cp] - alt.widths[cp]) for cp in shared), default=Fraction(0))
    line_errors = [
        abs(sum(ref.widths[ord(char)] - alt.widths[ord(char)] for char in line))
        for line in LINES
        if all(ord(char) in shared for char in line)
    ]
    return {
        "line_error_mean": thousandths(sum(line_errors) / len(line_errors)) if line_errors else None,
        "line_error_max": thousandths(max(line_errors)) if line_errors else None,
        "strings_compared": len(strings),
        "strings_equal": len(strings) - len(differing_strings),
        "chars_compared": len(shared),
        "chars_equal": len(shared) - len(differing),
        "chars_exact": sum(ref.widths[cp] == alt.widths[cp] for cp in shared),
        "max_diff": thousandths(max_diff),
        "pool_missing_in_open": [
            f"U+{cp:04X}" for cp in POOL if cp in ref.widths and cp not in alt.widths
        ],
        "differing_strings": differing_strings[:SHOWN_STRINGS],
        "differing_chars": [
            [f"U+{cp:04X}", thousandths(ref.widths[cp]), thousandths(alt.widths[cp])]
            for cp in differing
        ] if len(differing) <= LISTED_SHARE * len(shared) else None,
    }


def is_equal(row: dict[str, object]) -> bool:
    return row["status"] == "measured" and row["strings_equal"] == STRING_COUNT


def print_row(row: dict[str, object]) -> None:
    label = f"{row['office']} / {row['open']}  {row['style']}"
    if row["status"] != "measured":
        print(f"{label:<44} not measured: {row['reason']}")
        return
    print(
        f"{label:<44} equal {row['strings_equal']} of {row['strings_compared']}"
        f"  chars {row['chars_equal']} of {row['chars_compared']}"
        f" (exact {row['chars_exact']})  max diff {row['max_diff']}"
        f"  missing {len(row['pool_missing_in_open'])}  line error {row['line_error_mean']}"
    )
    for text, ref_width, alt_width in row["differing_strings"]:
        print(f"    {text!r}: {ref_width} vs {alt_width}")


def measure_files(name: str, ref_path: Path, alt_path: Path) -> list[dict[str, object]]:
    ref, alt = load_face(ref_path), load_face(alt_path)
    office, _, open_name = name.partition("/")
    row = {"office": office, "open": open_name or alt.family, "style": ref.style}
    row |= {"status": "measured", "reference": ref.describe(), "open_face": alt.describe()}
    return [row | compare(ref, alt)]


def measure_pairs(
    manifest: dict, pairs: list[dict], ref_dirs: list[Path], cache: Path
) -> list[dict[str, object]]:
    references = index_faces(ref_dirs)
    rows = []
    for pair in pairs:
        source = manifest["open_fonts"][pair["open"]]
        if "dir" in source:
            folders = [Path(source["dir"])]
        else:
            folders = [fetch(item["url"], item["sha256"], cache) for item in source["files"]]
        opens = index_faces(folders)
        family = source.get("family", pair["open"])
        for style in STYLES:
            row: dict[str, object] = {"office": pair["office"], "open": pair["open"], "style": style}
            row |= {key: source[key] for key in ("version", "licence", "usable", "home")}
            ref_at, alt_at = references.get((pair["office"], style)), opens.get((family, style))
            if ref_at is None:
                reason = f"no {pair['office']} {style} in the searched folders"
                rows.append(row | {"status": "no reference font", "reason": reason})
            elif alt_at is None:
                reason = f"{pair['open']} {source['version']} has no {style} face"
                rows.append(row | {"status": "no open face", "reason": reason})
            else:
                ref, alt = load_face(*ref_at), load_face(*alt_at)
                row |= {"status": "measured", "reference": ref.describe(), "open_face": alt.describe()}
                rows.append(row | compare(ref, alt))
    return rows


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    which = parser.add_mutually_exclusive_group(required=True)
    which.add_argument("--all", action="store_true", help="measure each pair of the manifest")
    which.add_argument("--candidates", action="store_true", help="measure each candidate pair of the manifest")
    which.add_argument("--pair", metavar="NAME", help="measure one pair, for example Arial/Arimo")
    parser.add_argument("--ref", type=Path, help="the Office font file (with --open)")
    parser.add_argument("--open", type=Path, help="the open font file (with --ref)")
    parser.add_argument("--ref-dir", type=Path, action="append", help="search only this folder for the Office fonts")
    parser.add_argument("--manifest", type=Path, default=MANIFEST)
    parser.add_argument("--cache", type=Path, default=Path(tempfile.gettempdir()) / "weavon-font-metrics")
    parser.add_argument("--json", type=Path, help="write the result to this file")
    args = parser.parse_args(argv)
    if (args.ref is None) != (args.open is None) or (args.ref and not args.pair):
        parser.error("--ref and --open go together, with --pair")
    try:
        if args.ref:
            rows = measure_files(args.pair, args.ref, args.open)
        else:
            try:
                manifest = json.loads(args.manifest.read_text(encoding="utf-8"))
            except (OSError, ValueError) as error:
                raise ToolError(f"{args.manifest}: cannot read the manifest: {error}") from error
            pairs = manifest.get("candidates", []) if args.candidates else manifest["pairs"]
            if args.pair:
                known_pairs = manifest["pairs"] + manifest.get("candidates", [])
                pairs = [p for p in known_pairs if f"{p['office']}/{p['open']}".lower() == args.pair.lower()]
                if not pairs:
                    known = ", ".join(f"{p['office']}/{p['open']}" for p in known_pairs)
                    raise ToolError(f"no pair {args.pair!r} in {args.manifest}; pairs: {known}")
            rows = measure_pairs(manifest, pairs, args.ref_dir or system_font_dirs(), args.cache)
    except ToolError as error:
        print(f"metric_widths: {error}", file=sys.stderr)
        return 2
    for row in rows:
        print_row(row)
    if args.json:
        result = {
            "platform": sys.platform,
            "seed": SEED,
            "strings": STRING_COUNT,
            "tolerance_thousandths_em": float(TOLERANCE),
            "rows": rows,
        }
        args.json.write_text(json.dumps(result, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    return 0 if all(is_equal(row) for row in rows) else 1


if __name__ == "__main__":
    sys.exit(main())
