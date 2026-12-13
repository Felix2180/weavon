from __future__ import annotations

import contextlib
import io
import json
import shlex
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import corpus  # noqa: E402
import verapdf_check  # noqa: E402
import visual_gate  # noqa: E402
from tool_missing import EXIT_TOOL_MISSING  # noqa: E402

FAKE_WEAVON = r'''
import json, sys
args = sys.argv[1:]
if args == ["--version"]:
    print("weavon test-build")
    sys.exit(0)
source, output = args[0], args[2]
spec = json.loads(open(source, encoding="utf-8").read())
if spec.get("convert") == "fail":
    sys.exit(3)
standard = any(a.startswith("--pdf-standard=") for a in args)
if standard and "standard_shift" in spec:
    spec["shift"] = spec["standard_shift"]
diagnostics = []
if spec.get("glyphs_lost"):
    diagnostics.append({"code": "W_PDF_GLYPH_MISSING", "severity": "warning"})
    spec["text"] = spec.get("text", "") + "?" * spec["glyphs_lost"]
spec["standard"] = standard
open(output, "w", encoding="utf-8").write(json.dumps(spec))
sys.stderr.write(json.dumps(diagnostics))
'''

FAKE_PDFTOPPM = r'''
import json, sys
args = sys.argv[1:]
if args == ["-v"]:
    sys.stderr.write("pdftoppm test-build\n")
    sys.exit(0)
pdf, prefix = args[-2], args[-1]
spec = json.loads(open(pdf, encoding="utf-8").read())
width, height, shift = 64, 48, spec.get("shift", 0)
for number in range(1, spec.get("pages", 1) + 1):
    pixels = bytes(0 if ((x + shift) // 3 + y // 5 + number) % 4 == 0 else 255 for y in range(height) for x in range(width))
    open(f"{prefix}-{number}.pgm", "wb").write(b"P5\n%d %d\n255\n" % (width, height) + pixels)
'''

FAKE_PDFTOTEXT = r'''
import json, sys
spec = json.loads(open(sys.argv[-2], encoding="utf-8").read())
sys.stdout.buffer.write(spec.get("text", "").encode("utf-8"))
'''

FAKE_VERAPDF = r'''
import json, sys
args = sys.argv[1:]
if args == ["--version"]:
    print("veraPDF test-build")
    sys.exit(0)
flavour = args[args.index("--flavour") + 1]
files = args[args.index("--format") + 2:]
jobs = []
for name in files:
    spec = json.loads(open(name, encoding="utf-8").read())
    verdict = spec.get("verapdf", {}).get(flavour, "pass")
    if verdict == "crash":
        print("Exception in thread main")
        sys.exit(9)
    if verdict == "omit":
        continue
    if verdict == "parse-error":
        jobs.append({"itemDetails": {"name": name}, "taskException": {"exceptionMessage": "Couldn't parse stream"}})
        continue
    rules = [] if verdict == "pass" else [{"clause": "6.2.11.4.1", "testNumber": 1, "status": "failed"}]
    jobs.append({"itemDetails": {"name": name}, "validationResult": [
        {"jobEndStatus": "normal", "compliant": verdict == "pass", "details": {"ruleSummaries": rules}}]})
print(json.dumps({"report": {"jobs": jobs}}))
'''

FAKE_EPUBCHECK = r'''
import json, sys
args = sys.argv[1:]
if args == ["--version"]:
    print("EPUBCheck test-build")
    sys.exit(0)
epub, report = args[0], args[args.index("--json") + 1]
verdict = json.loads(open(epub, encoding="utf-8").read()).get("epubcheck", "pass")
if verdict == "crash":
    sys.exit(2)
messages = [] if verdict == "pass" else [{"ID": "RSC-005", "severity": "ERROR"}]
open(report, "w", encoding="utf-8").write(json.dumps({"checker": {"checkerVersion": "test-build"}, "messages": messages}))
'''


def quiet(main, argv: list[str]) -> int:
    with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
        return main(argv)


class Corpus:
    def __init__(self, folder: Path, documents: dict[str, dict], lines: list[str]) -> None:
        self.folder = folder
        self.commands: dict[str, str] = {}
        for name, source in (
            ("weavon", FAKE_WEAVON),
            ("pdftoppm", FAKE_PDFTOPPM),
            ("pdftotext", FAKE_PDFTOTEXT),
            ("verapdf", FAKE_VERAPDF),
            ("epubcheck", FAKE_EPUBCHECK),
        ):
            script = folder / f"fake_{name}.py"
            script.write_text(source, encoding="utf-8")
            self.commands[name] = shlex.join([sys.executable, str(script)])
        for name, spec in documents.items():
            (folder / name).write_text(json.dumps(spec), encoding="utf-8")
        inputs = folder / "inputs.txt"
        inputs.write_text("\n".join(line.replace("DOC/", f"{folder.as_posix()}/") for line in lines) + "\n", encoding="utf-8")
        self.out = folder / "out"
        self.manifest = self.out / corpus.MANIFEST
        assert quiet(corpus.main, ["--weavon", self.commands["weavon"], "--inputs", str(inputs), "--out", str(self.out)]) == 0

    def compliance(self, *extra: str) -> tuple[int, dict]:
        receipt = self.folder / "compliance.json"
        code = quiet(
            verapdf_check.main,
            ["--manifest", str(self.manifest), "--out", str(receipt), "--verapdf", self.commands["verapdf"], "--epubcheck", self.commands["epubcheck"], *extra],
        )
        return code, json.loads(receipt.read_text(encoding="utf-8"))

    def visual(self, *extra: str) -> tuple[int, dict]:
        receipt = self.folder / "visual.json"
        code = quiet(
            visual_gate.main,
            ["--manifest", str(self.manifest), "--out", str(receipt), "--pdftoppm", self.commands["pdftoppm"], "--pdftotext", self.commands["pdftotext"], *extra],
        )
        return code, json.loads(receipt.read_text(encoding="utf-8"))


def verdicts(receipt: dict) -> dict[tuple[str, str, str], str]:
    return {(r["id"], r["check"], r["profile"]): r["verdict"] for r in receipt["records"]}


CLEAN_LINES = [
    "pdf DOC/latin.json",
    "pdf DOC/latin.json --pdf-standard=pdfa-2u,pdfua-1",
    "pdf DOC/report.json --pdf-standard=pdfa-2b",
    "epub DOC/latin.json",
]


class ComplianceTests(unittest.TestCase):
    def run_corpus(self, documents: dict[str, dict], lines: list[str] = CLEAN_LINES) -> Corpus:
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        return Corpus(folder, documents, lines)

    def test_clean_corpus_passes_with_one_record_for_each_profile(self):
        run = self.run_corpus({"latin.json": {"text": "Why?"}, "report.json": {"text": "Report"}})
        code, receipt = run.compliance()
        self.assertEqual(code, 0, receipt["problems"])
        self.assertEqual(
            verdicts(receipt),
            {
                ("latin-json.pdf", "verapdf", "PDF/A-2u"): "pass",
                ("latin-json.pdf", "verapdf", "PDF/UA-1"): "pass",
                ("latin-json-pdf-standard-pdfa-2u-pdfua-1.pdf", "verapdf", "PDF/A-2u"): "pass",
                ("latin-json-pdf-standard-pdfa-2u-pdfua-1.pdf", "verapdf", "PDF/UA-1"): "pass",
                ("report-json-pdf-standard-pdfa-2b.pdf", "verapdf", "PDF/A-2b"): "pass",
                ("report-json-pdf-standard-pdfa-2b.pdf", "verapdf", "PDF/A-2u"): "pass",
                ("report-json-pdf-standard-pdfa-2b.pdf", "verapdf", "PDF/UA-1"): "pass",
                ("latin-json.epub", "epubcheck", "EPUB"): "pass",
            },
        )
        self.assertEqual(receipt["checkers"], {"verapdf": "veraPDF test-build", "epubcheck": "EPUBCheck test-build"})
        self.assertEqual(receipt["counts"]["verapdf PDF/UA-1"], {"pass": 3, "fail": 0, "error": 0})
        self.assertEqual(receipt["weavon"], "weavon test-build")

    def test_unclaimed_violation_is_recorded_and_does_not_fail(self):
        run = self.run_corpus({"latin.json": {"verapdf": {"2u": "fail"}}, "report.json": {}}, ["pdf DOC/latin.json"])
        code, receipt = run.compliance()
        self.assertEqual(code, 0, receipt["problems"])
        failed = [r for r in receipt["records"] if r["verdict"] == "fail"]
        self.assertEqual([(r["profile"], r["claimed"], r["rules"]) for r in failed], [("PDF/A-2u", False, ["6.2.11.4.1-1"])])
        code, _ = run.compliance("--fail-on-claimed")
        self.assertEqual(code, 0)

    def test_claimed_violation_fails_only_with_fail_on_claimed(self):
        run = self.run_corpus({"latin.json": {"verapdf": {"ua1": "fail"}}}, ["pdf DOC/latin.json --pdf-standard=pdfua-1"])
        code, receipt = run.compliance()
        self.assertEqual(code, 0)
        self.assertTrue(next(r for r in receipt["records"] if r["profile"] == "PDF/UA-1")["claimed"])
        code, receipt = run.compliance("--fail-on-claimed")
        self.assertEqual(code, 1)
        self.assertEqual(len(receipt["problems"]), 1)
        self.assertIn("PDF/UA-1", receipt["problems"][0])

    def test_standard_in_the_xmp_metadata_is_claimed_without_the_option(self):
        both = "<pdfaid:part>2</pdfaid:part><pdfaid:conformance>U</pdfaid:conformance><pdfuaid:part>1</pdfuaid:part>"
        archive_only = "<pdfaid:part>2</pdfaid:part><pdfaid:conformance>U</pdfaid:conformance>"
        documents = {
            "both.json": {"xmp": f"<x:xmpmeta>{both}</x:xmpmeta>", "verapdf": {"ua1": "fail"}},
            "archive.json": {"xmp": f"<x:xmpmeta>{archive_only}</x:xmpmeta>", "verapdf": {"ua1": "fail"}},
            "attribute.json": {"xmp": "<rdf:Description pdfaid:part='2' pdfaid:conformance='A'/>"},
        }
        run = self.run_corpus(documents, ["pdf DOC/both.json", "pdf DOC/archive.json", "pdf DOC/attribute.json"])
        code, receipt = run.compliance("--fail-on-claimed")
        self.assertEqual(code, 1)
        self.assertEqual(
            receipt["problems"],
            ["attribute-json.pdf: no verapdf PDF/A-2a record", "both-json.pdf: breaks the claimed PDF/UA-1 (6.2.11.4.1-1)"],
        )
        claimed = {(r["id"], r["profile"]): r["claimed"] for r in receipt["records"]}
        self.assertEqual(claimed[("archive-json.pdf", "PDF/A-2u")], True)
        self.assertEqual(claimed[("archive-json.pdf", "PDF/UA-1")], False)

    def test_epubcheck_error_fails_only_with_fail_on_claimed(self):
        run = self.run_corpus({"latin.json": {"epubcheck": "fail"}}, ["epub DOC/latin.json"])
        code, receipt = run.compliance()
        self.assertEqual((code, verdicts(receipt)[("latin-json.epub", "epubcheck", "EPUB")]), (0, "fail"))
        code, _ = run.compliance("--fail-on-claimed")
        self.assertEqual(code, 1)

    def test_verapdf_crash_fails_each_file_of_the_batch(self):
        run = self.run_corpus({"latin.json": {"verapdf": {"ua1": "crash"}}}, ["pdf DOC/latin.json"])
        code, receipt = run.compliance()
        self.assertEqual(code, 1)
        self.assertEqual(verdicts(receipt)[("latin-json.pdf", "verapdf", "PDF/UA-1")], "error")

    def test_verapdf_parse_error_fails(self):
        run = self.run_corpus({"latin.json": {"verapdf": {"2u": "parse-error"}}}, ["pdf DOC/latin.json"])
        code, receipt = run.compliance()
        self.assertEqual(code, 1)
        self.assertIn("Couldn't parse stream", receipt["problems"][0])

    def test_epubcheck_crash_fails(self):
        run = self.run_corpus({"latin.json": {"epubcheck": "crash"}}, ["epub DOC/latin.json"])
        code, receipt = run.compliance()
        self.assertEqual(code, 1)
        self.assertEqual(verdicts(receipt)[("latin-json.epub", "epubcheck", "EPUB")], "error")

    def test_output_with_no_record_fails(self):
        run = self.run_corpus({"latin.json": {"verapdf": {"2u": "omit", "ua1": "omit"}}}, ["pdf DOC/latin.json"])
        code, receipt = run.compliance()
        self.assertEqual(code, 1)
        self.assertEqual(receipt["problems"], ["latin-json.pdf: no verapdf PDF/A-2u record", "latin-json.pdf: no verapdf PDF/UA-1 record"])

    def test_output_with_no_record_for_one_profile_fails(self):
        run = self.run_corpus({"latin.json": {"verapdf": {"ua1": "omit"}}}, ["pdf DOC/latin.json --pdf-standard=pdfua-1"])
        code, receipt = run.compliance()
        self.assertEqual(code, 1)
        self.assertEqual(receipt["problems"], ["latin-json-pdf-standard-pdfua-1.pdf: no verapdf PDF/UA-1 record"])

    def test_failed_conversion_fails_both_checks(self):
        run = self.run_corpus({"latin.json": {"convert": "fail"}}, ["pdf DOC/latin.json"])
        self.assertEqual(run.compliance()[0], 1)
        code, receipt = run.visual()
        self.assertEqual(code, 1)
        self.assertEqual(receipt["problems"], ["latin-json.pdf: conversion failed (exit 3)"])

    def test_missing_checker_exits_with_the_tool_missing_code(self):
        run = self.run_corpus({"latin.json": {}}, ["pdf DOC/latin.json"])
        code = quiet(verapdf_check.main, ["--manifest", str(run.manifest), "--verapdf", "no-such-verapdf-program", "--epubcheck", run.commands["epubcheck"]])
        self.assertEqual(code, EXIT_TOOL_MISSING)


class VisualGateTests(unittest.TestCase):
    def run_corpus(self, documents: dict[str, dict], lines: list[str]) -> Corpus:
        folder = Path(self.enterContext(tempfile.TemporaryDirectory()))
        return Corpus(folder, documents, lines)

    def test_clean_pdfs_pass_tofu_and_standard_ssim(self):
        run = self.run_corpus({"latin.json": {"text": "Why? Because.", "pages": 2}}, CLEAN_LINES[:2])
        code, receipt = run.visual()
        self.assertEqual(code, 0, receipt["problems"])
        self.assertEqual(
            verdicts(receipt),
            {
                ("latin-json.pdf", "tofu", "glyphs"): "pass",
                ("latin-json-pdf-standard-pdfa-2u-pdfua-1.pdf", "tofu", "glyphs"): "pass",
                ("latin-json-pdf-standard-pdfa-2u-pdfua-1.pdf", "ssim", "standard"): "pass",
            },
        )

    def test_planted_pixel_shift_fails_the_ssim_gate(self):
        run = self.run_corpus({"latin.json": {"standard_shift": 2}}, CLEAN_LINES[:2])
        code, receipt = run.visual()
        self.assertEqual(code, 1)
        ssim = next(r for r in receipt["records"] if r["check"] == "ssim")
        self.assertEqual(ssim["verdict"], "fail")
        self.assertLess(ssim["score"], visual_gate.MIN_SSIM)

    def test_missing_glyph_fails_the_tofu_gate(self):
        run = self.run_corpus({"latin.json": {"text": "Why?", "glyphs_lost": 6}}, ["pdf DOC/latin.json"])
        code, receipt = run.visual()
        self.assertEqual(code, 1)
        (tofu,) = receipt["records"]
        self.assertEqual(tofu["verdict"], "fail")
        self.assertEqual(tofu["rules"], ["W_PDF_GLYPH_MISSING", "U+003F 7 in the PDF, 1 in the source"])

    def test_white_square_and_replacement_character_fail_the_tofu_gate(self):
        run = self.run_corpus({"latin.json": {"text": "中□�"}}, ["pdf DOC/latin.json"])
        code, receipt = run.visual()
        self.assertEqual(code, 1)
        self.assertEqual(receipt["records"][0]["rules"], ["U+FFFD 1 in the PDF, 0 in the source", "U+25A1 1 in the PDF, 0 in the source"])

    def test_question_marks_of_the_source_are_not_tofu(self):
        run = self.run_corpus({"latin.json": {"text": "Why? How?"}}, ["pdf DOC/latin.json"])
        self.assertEqual(run.visual()[0], 0)

    def test_baseline_run_with_a_shifted_page_fails(self):
        base = self.run_corpus({"latin.json": {}}, ["pdf DOC/latin.json"])
        head = self.run_corpus({"latin.json": {"shift": 3}}, ["pdf DOC/latin.json"])
        code, receipt = head.visual("--baseline", str(base.manifest))
        self.assertEqual(code, 1)
        self.assertEqual(verdicts(receipt)[("latin-json.pdf", "ssim", "baseline")], "fail")
        same = self.run_corpus({"latin.json": {}}, ["pdf DOC/latin.json"])
        self.assertEqual(same.visual("--baseline", str(base.manifest))[0], 0)

    def test_page_count_change_fails_the_baseline_gate(self):
        base = self.run_corpus({"latin.json": {"pages": 1}}, ["pdf DOC/latin.json"])
        head = self.run_corpus({"latin.json": {"pages": 2}}, ["pdf DOC/latin.json"])
        code, receipt = head.visual("--baseline", str(base.manifest))
        self.assertEqual(code, 1)
        self.assertIn("2 pages, the reference has 1", next(r["detail"] for r in receipt["records"] if r["check"] == "ssim"))

    def test_missing_renderer_exits_with_the_tool_missing_code(self):
        run = self.run_corpus({"latin.json": {}}, ["pdf DOC/latin.json"])
        code = quiet(visual_gate.main, ["--manifest", str(run.manifest), "--pdftoppm", "no-such-pdftoppm", "--pdftotext", run.commands["pdftotext"]])
        self.assertEqual(code, EXIT_TOOL_MISSING)


def text_page(width: int = 425, height: int = 550, deleted: tuple[int, int] | None = None) -> visual_gate.Page:
    pixels = bytearray(b"\xff" * width * height)
    for line in range(40):
        top = 40 + line * 12
        for word in range(20):
            left = 30 + word * 18
            if (line, word) == deleted:
                continue
            for y in range(top, top + 6):
                for x in range(left, left + 14, 2):
                    pixels[y * width + x] = 0
    return visual_gate.Page(width, height, bytes(pixels))


def flat_page(width: int, height: int, shade: int) -> visual_gate.Page:
    return visual_gate.Page(width, height, bytes([shade]) * width * height)


class PageGateTests(unittest.TestCase):
    output = {"id": "a.pdf", "input": "a.md", "args": []}

    def verdict(self, page: visual_gate.Page, reference: visual_gate.Page) -> str:
        return visual_gate.check_pages(self.output, [page], "b.pdf", [reference], "standard", visual_gate.MIN_SSIM, visual_gate.MIN_TILE_SSIM)["verdict"]

    def test_same_page_passes(self):
        self.assertEqual(self.verdict(text_page(), text_page()), "pass")

    def test_one_deleted_word_on_a_full_page_fails(self):
        self.assertEqual(self.verdict(text_page(deleted=(17, 9)), text_page()), "fail")

    def test_mark_in_the_last_five_columns_fails(self):
        reference = flat_page(45, 16, 255)
        marked = bytearray(reference.pixels)
        marked[3 * 45 + 42] = 0
        self.assertEqual(self.verdict(visual_gate.Page(45, 16, bytes(marked)), reference), "fail")

    def test_page_smaller_than_one_tile_fails_on_a_change(self):
        self.assertEqual(self.verdict(flat_page(5, 5, 0), flat_page(5, 5, 255)), "fail")


class SsimTests(unittest.TestCase):
    def page(self, shift: int = 0, noise: int = 0) -> visual_gate.Page:
        pixels = bytes(
            min(255, (0 if ((x + shift) // 3 + y // 5) % 4 == 0 else 230) + (noise if (x * 7 + y) % 11 == 0 else 0))
            for y in range(40)
            for x in range(40)
        )
        return visual_gate.Page(40, 40, pixels)

    def test_identical_pages_score_one(self):
        self.assertEqual(visual_gate.page_ssim(self.page(), self.page()), visual_gate.Score(1.0, 1.0))

    def test_light_noise_keeps_a_high_score_and_a_shift_drops_it(self):
        self.assertGreater(visual_gate.page_ssim(self.page(), self.page(noise=4)).mean, 0.99)
        self.assertLess(visual_gate.page_ssim(self.page(), self.page(shift=2)).mean, 0.9)

    def test_pgm_reader_reads_the_pdftoppm_grey_format(self):
        page = visual_gate.parse_pgm(b"P5\n3 2\n255\n" + bytes(range(6)))
        self.assertEqual((page.width, page.height, page.pixels), (3, 2, bytes(range(6))))
        with self.assertRaises(ValueError):
            visual_gate.parse_pgm(b"P5\n3 2\n255\n" + bytes(5))


class InputListTests(unittest.TestCase):
    def test_duplicate_output_is_an_error(self):
        with self.assertRaises(ValueError):
            corpus.parse_inputs("pdf a.md\npdf a.md\n")

    def test_unknown_kind_is_an_error(self):
        with self.assertRaises(ValueError):
            corpus.parse_inputs("docx a.md\n")

    def test_standard_output_refers_to_the_default_output(self):
        (job,) = corpus.parse_inputs("pdf dir/a.md --toc --pdf-standard=pdfa-2u,pdfua-1\n")
        self.assertEqual(job.id, "a-md-toc-pdf-standard-pdfa-2u-pdfua-1.pdf")
        self.assertEqual(job.standards, ("pdfa-2u", "pdfua-1"))
        self.assertEqual(job.without_standard.id, "a-md-toc.pdf")

    def test_repository_corpus_covers_the_promised_outputs(self):
        jobs = corpus.parse_inputs(corpus.INPUTS.read_text(encoding="utf-8"))
        pdfs = [j for j in jobs if j.kind == "pdf"]
        self.assertGreaterEqual(len(pdfs), 50)
        self.assertGreaterEqual(len([j for j in jobs if j.kind == "epub"]), 20)
        self.assertTrue({"pdfa-2b", "pdfa-2u", "pdfua-1"} <= {s for j in pdfs for s in j.standards})
        missing = [j.input for j in jobs if not (corpus.ROOT / j.input).is_file()]
        self.assertEqual(missing, [])
        references = {j.without_standard.id for j in pdfs if j.standards}
        self.assertTrue(references <= {j.id for j in pdfs})


if __name__ == "__main__":
    unittest.main()
