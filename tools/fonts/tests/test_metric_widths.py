from __future__ import annotations

import hashlib
import json
import os
import shutil
import string
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TOOL = Path(__file__).resolve().parents[1] / "metric_widths.py"
sys.path.insert(0, str(TOOL.parent))
from metric_widths import LINES  # noqa: E402

CHARS = string.ascii_letters + string.digits + " .,"


def font_tables(
    family: str, units: int, width_of, cmap_format: int = 4, style: str = "Regular", mac_style: int = 0, chars: str = CHARS
) -> dict[bytes, bytes]:
    codes = sorted(ord(char) for char in chars)
    head = bytearray(54)
    struct.pack_into(">H", head, 18, units)
    struct.pack_into(">H", head, 44, mac_style)
    hhea = bytearray(36)
    struct.pack_into(">H", hhea, 34, len(codes) + 1)
    hmtx = b"".join(struct.pack(">Hh", width, 0) for width in [units // 2] + [width_of(chr(cp)) for cp in codes])
    texts = [(1, family.encode("utf-16-be")), (2, style.encode("utf-16-be"))]
    name = struct.pack(">HHH", 0, len(texts), 6 + 12 * len(texts))
    offset = 0
    for name_id, text in texts:
        name += struct.pack(">6H", 3, 1, 0x409, name_id, len(text), offset)
        offset += len(text)
    name += b"".join(text for _, text in texts)
    if cmap_format == 4:
        ends = codes + [0xFFFF]
        starts = codes + [0xFFFF]
        deltas = [(gid - cp) & 0xFFFF for gid, cp in enumerate(codes, 1)] + [1]
        count = len(ends)
        body = struct.pack(f">{count}HH{count}H{count}H{count}H", *ends, 0, *starts, *deltas, *[0] * count)
        subtable = struct.pack(">7H", 4, 14 + len(body), 0, 2 * count, 0, 0, 0) + body
        encoding = 1
    else:
        runs: list[list[int]] = []
        for gid, cp in enumerate(codes, 1):
            if runs and cp == runs[-1][1] + 1:
                runs[-1][1] = cp
            else:
                runs.append([cp, cp, gid])
        groups = b"".join(struct.pack(">3I", *run) for run in runs)
        subtable = struct.pack(">HHIII", 12, 0, 16 + len(groups), 0, len(runs)) + groups
        encoding = 10
    cmap = struct.pack(">HHHHI", 0, 1, 3, encoding, 12) + subtable
    return {b"cmap": cmap, b"head": bytes(head), b"hhea": bytes(hhea), b"hmtx": hmtx, b"name": name}


def write_font_file(path: Path, fonts: list[dict[bytes, bytes]]) -> Path:
    collection = len(fonts) > 1
    header_size = 12 + 4 * len(fonts) if collection else 0
    data_at = header_size + sum(12 + 16 * len(tables) for tables in fonts)
    directories, blobs = [], b""
    for tables in fonts:
        entries = b""
        for tag in sorted(tables):
            body = tables[tag]
            entries += struct.pack(">4sIII", tag, 0, data_at + len(blobs), len(body))
            blobs += body + b"\0" * (-len(body) % 4)
        directories.append(struct.pack(">IHHHH", 0x00010000, len(tables), 0, 0, 0) + entries)
    header = b""
    if collection:
        offsets, at = [], header_size
        for directory in directories:
            offsets.append(at)
            at += len(directory)
        header = struct.pack(f">4sII{len(fonts)}I", b"ttcf", 0x00010000, len(fonts), *offsets)
    path.write_bytes(header + b"".join(directories) + blobs)
    return path


def build_font(path: Path, family: str, units: int, width_of, cmap_format: int = 4, **face) -> Path:
    return write_font_file(path, [font_tables(family, units, width_of, cmap_format, **face)])


def base_width(char: str) -> int:
    return 250 + 10 * (ord(char) % 40)


def steps(char: str) -> int:
    return 1 + ord(char) % 6


def run(*args: str, encoding: str = "utf-8") -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, "-B", str(TOOL), *args],
        capture_output=True,
        encoding=encoding,
        env=os.environ | {"PYTHONIOENCODING": encoding},
        timeout=120,
    )


def shown_strings(stdout: str) -> list[str]:
    return [line.strip() for line in stdout.splitlines() if line.startswith("    ")]


class MetricWidthsTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        self.office = build_font(self.tmp / "office.ttf", "Test Office", 1000, base_width)

    def test_equal_widths_give_1000_of_1000_and_exit_0(self) -> None:
        same = build_font(self.tmp / "same.ttf", "Test Open", 1000, base_width)
        result = run("--pair", "Test Office/Test Open", "--ref", str(self.office), "--open", str(same))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("equal 1000 of 1000", result.stdout)
        self.assertIn(f"chars {len(CHARS)} of {len(CHARS)}", result.stdout)

    def test_other_units_per_em_with_the_same_widths_are_equal(self) -> None:
        ref = build_font(self.tmp / "ref.ttf", "Test Office", 1000, lambda c: 125 * steps(c))
        scaled = build_font(self.tmp / "scaled.ttf", "Test Open", 2048, lambda c: 256 * steps(c), cmap_format=12)
        result = run("--pair", "X/Y", "--ref", str(ref), "--open", str(scaled))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("equal 1000 of 1000", result.stdout)
        self.assertIn(f"(exact {len(CHARS)})", result.stdout)

    def test_differences_below_the_tolerance_add_up_along_a_string(self) -> None:
        ref = build_font(self.tmp / "ref.ttf", "Test Office", 1000, lambda c: 125 * steps(c))
        near = build_font(self.tmp / "near.ttf", "Test Open", 2048, lambda c: 256 * steps(c) + (c == "e"))
        result = run("--pair", "X/Y", "--ref", str(ref), "--open", str(near))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(f"chars {len(CHARS)} of {len(CHARS)} (exact {len(CHARS) - 1})", result.stdout)
        shown = shown_strings(result.stdout)
        self.assertTrue(shown)
        for line in shown:
            self.assertGreaterEqual(line.rsplit(": ", 1)[0].count("e"), 2, line)

    def test_one_changed_width_is_reported_with_both_widths_and_exit_1(self) -> None:
        changed = build_font(self.tmp / "changed.ttf", "Test Open", 1000, lambda c: base_width(c) + 7 * (c == "e"))
        result = run("--pair", "X/Y", "--ref", str(self.office), "--open", str(changed))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertNotIn("equal 1000 of 1000", result.stdout)
        self.assertIn(f"chars {len(CHARS) - 1} of {len(CHARS)}", result.stdout)
        shown = shown_strings(result.stdout)
        self.assertEqual(len(shown), 5)
        text, widths = shown[0].rsplit(": ", 1)
        text = text[1:-1]
        expected = sum(base_width(char) for char in text)
        self.assertEqual(widths, f"{float(expected)} vs {float(expected + 7 * text.count('e'))}")

    def test_all_finds_a_face_in_a_collection_and_reports_missing_faces(self) -> None:
        open_font = build_font(self.tmp / "open.ttf", "Test Open", 1000, base_width)
        refs = self.tmp / "refs"
        refs.mkdir()
        write_font_file(refs / "office.ttc", [
            font_tables("Other Font", 1000, lambda c: 600),
            font_tables("Test Office", 1000, base_width),
        ])
        manifest = self.write_manifest(open_font, hashlib.sha256(open_font.read_bytes()).hexdigest())
        out = self.tmp / "result.json"
        result = run("--all", "--manifest", str(manifest), "--ref-dir", str(refs),
                     "--cache", str(self.tmp / "cache"), "--json", str(out))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        rows = {row["style"]: row for row in json.loads(out.read_text(encoding="utf-8"))["rows"]}
        self.assertEqual(rows["Regular"]["status"], "measured")
        self.assertEqual(rows["Regular"]["strings_equal"], 1000)
        self.assertEqual(rows["Regular"]["licence"], "OFL-1.1")
        for style in ("Bold", "Italic", "Bold Italic"):
            self.assertEqual(rows[style]["status"], "no reference font")

    def test_a_wrong_sha256_is_a_tool_error(self) -> None:
        open_font = build_font(self.tmp / "open.ttf", "Test Open", 1000, base_width)
        manifest = self.write_manifest(open_font, "0" * 64)
        result = run("--all", "--manifest", str(manifest), "--ref-dir", str(self.tmp),
                     "--cache", str(self.tmp / "cache"))
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn("sha256", result.stderr)
        self.assertEqual(result.stdout, "")

    def test_a_missing_manifest_is_a_tool_error(self) -> None:
        result = run("--all", "--manifest", str(self.tmp / "missing.json"), "--ref-dir", str(self.tmp))
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn("cannot read the manifest", result.stderr)

    def test_line_error_adds_the_width_differences_of_each_line(self) -> None:
        changed = build_font(self.tmp / "changed.ttf", "Test Open", 1000, lambda c: base_width(c) + 7 * (c == "e"))
        out = self.tmp / "result.json"
        result = run("--pair", "X/Y", "--ref", str(self.office), "--open", str(changed), "--json", str(out))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        row = json.loads(out.read_text(encoding="utf-8"))["rows"][0]
        counts = [7 * line.count("e") for line in LINES if set(line) <= set(CHARS)]
        self.assertGreater(len(counts), 1)
        self.assertEqual(row["line_error_max"], max(counts))
        self.assertAlmostEqual(row["line_error_mean"], sum(counts) / len(counts), places=3)

    def test_a_font_with_other_widths_gives_counts_and_no_width_list(self) -> None:
        other = build_font(self.tmp / "other.ttf", "Test Open", 1000, lambda c: base_width(c) + 7)
        out = self.tmp / "result.json"
        run("--pair", "X/Y", "--ref", str(self.office), "--open", str(other), "--json", str(out))
        row = json.loads(out.read_text(encoding="utf-8"))["rows"][0]
        self.assertEqual(row["chars_equal"], 0)
        self.assertIsNone(row["differing_chars"])

    def test_candidates_compare_a_local_folder_by_its_family_name(self) -> None:
        refs, local = self.tmp / "refs", self.tmp / "local"
        refs.mkdir()
        local.mkdir()
        build_font(refs / "office.ttf", "Test Office", 1000, base_width)
        build_font(local / "older.ttf", "Test Office", 2000, lambda c: 2 * base_width(c) + 2 * (c == "e"))
        manifest = {
            "pairs": [],
            "candidates": [{"office": "Test Office", "open": "Test Office (local)"}],
            "open_fonts": {"Test Office (local)": {
                "family": "Test Office", "version": "local", "licence": "none", "usable": False,
                "home": str(local), "dir": str(local),
            }},
        }
        path = self.tmp / "manifest.json"
        path.write_text(json.dumps(manifest), encoding="utf-8")
        out = self.tmp / "result.json"
        result = run("--candidates", "--manifest", str(path), "--ref-dir", str(refs), "--json", str(out))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        regular = json.loads(out.read_text(encoding="utf-8"))["rows"][0]
        self.assertEqual(regular["status"], "measured")
        self.assertEqual(regular["differing_chars"], [["U+0065", 460.0, 461.0]])

    def test_an_oblique_face_with_the_italic_bit_is_the_italic_face(self) -> None:
        refs = self.tmp / "refs"
        refs.mkdir()
        build_font(refs / "office-oblique.ttf", "Test Office", 1000, base_width, style="Oblique", mac_style=2)
        open_font = build_font(self.tmp / "open.ttf", "Test Open", 1000, base_width, style="Italic", mac_style=2)
        manifest = self.write_manifest(open_font, hashlib.sha256(open_font.read_bytes()).hexdigest())
        out = self.tmp / "result.json"
        run("--all", "--manifest", str(manifest), "--ref-dir", str(refs), "--cache", str(self.tmp / "cache"),
            "--json", str(out))
        rows = {row["style"]: row for row in json.loads(out.read_text(encoding="utf-8"))["rows"]}
        self.assertEqual(rows["Italic"]["status"], "measured")
        self.assertEqual(rows["Italic"]["strings_equal"], 1000)
        self.assertEqual(rows["Regular"]["status"], "no reference font")

    def test_a_symbol_font_gets_strings_of_its_own_characters(self) -> None:
        symbols = "".join(chr(cp) for cp in range(0xF020, 0xF07F))
        ref = build_font(self.tmp / "ref.ttf", "Test Symbol", 1000, base_width, chars=symbols)
        same = build_font(self.tmp / "same.ttf", "Test Open Symbol", 1000, base_width, chars=symbols)
        result = run("--pair", "X/Y", "--ref", str(ref), "--open", str(same))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("equal 1000 of 1000", result.stdout)

    def test_a_console_without_the_characters_shows_them_as_escapes(self) -> None:
        chars = CHARS + "\u0149"
        ref = build_font(self.tmp / "ref.ttf", "Test Office", 1000, base_width, chars=chars)
        changed = build_font(
            self.tmp / "changed.ttf", "Test Open", 1000, lambda c: base_width(c) + 7 * (c == "\u0149"), chars=chars
        )
        result = run("--pair", "X/\u014a", "--ref", str(ref), "--open", str(changed), encoding="cp1252")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual(result.stderr, "")
        self.assertTrue(result.stdout.startswith("X / \\u014a  Regular"), result.stdout)
        self.assertIn("\\u0149", "".join(shown_strings(result.stdout)))

    def write_manifest(self, font: Path, sha256: str) -> Path:
        manifest = {
            "pairs": [{"office": "Test Office", "open": "Test Open"}],
            "open_fonts": {
                "Test Open": {
                    "version": "1.0",
                    "licence": "OFL-1.1",
                    "usable": True,
                    "home": "https://example.org/",
                    "files": [{"url": font.as_uri(), "sha256": sha256}],
                }
            },
        }
        path = self.tmp / "manifest.json"
        path.write_text(json.dumps(manifest), encoding="utf-8")
        return path


if __name__ == "__main__":
    unittest.main()
