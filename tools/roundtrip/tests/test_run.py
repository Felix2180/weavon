from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
RUN = HERE.parent / "run.py"
sys.path.insert(0, str(HERE.parent))
import corpus  # noqa: E402
import run  # noqa: E402

FAKE_WEAVON = """\
import json, os, sys
args = sys.argv[1:]
if args == ["--version"]:
    print("weavon fake")
    sys.exit(0)
to = args[args.index("-t") + 1]
source = next(a for i, a in enumerate(args) if not a.startswith("-") and args[i - 1] not in ("-f", "-t", "-o"))
tree = json.loads(open(source, encoding="utf-8").read())
if to == "json":
    sys.exit(3) if os.environ.get("PLANT_FAIL") else print(json.dumps(tree))
    sys.exit(0)
if to != "markdown" and os.environ.get("PLANT_DROP_TABLES"):
    tree["blocks"] = [block for block in tree["blocks"] if block["t"] != "Table"]
open(args[args.index("-o") + 1], "w", encoding="utf-8").write(json.dumps(tree))
"""


def para(*words: str) -> dict:
    inlines: list[dict] = []
    for word in words:
        inlines += [{"t": "Space"}] if inlines else []
        inlines.append({"t": "Str", "c": word})
    return {"t": "Para", "c": inlines}


def table(*cells: str) -> dict:
    row = [["", [], []], [[["", [], []], {"t": "AlignDefault"}, 1, 1, [{"t": "Plain", "c": [{"t": "Str", "c": cell}]}]] for cell in cells]]
    return {"t": "Table", "c": [["", [], []], [None, []], [], [["", [], []], []], [[["", [], []], 0, [], [row]]], [["", [], []], []]]}


DOCUMENT = {"pandoc-api-version": [1, 23, 1, 2], "meta": {}, "blocks": [para("one", "two", "three"), table("four", "five"), para("six")]}


class RoundTripRunTest(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-roundtrip-test-")
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.weavon = self.tmp / "weavon"
        self.weavon.write_text(f"#!{sys.executable}\n{FAKE_WEAVON}", encoding="utf-8")
        self.weavon.chmod(0o755)
        (self.tmp / "doc.docx").write_text(json.dumps(DOCUMENT), encoding="utf-8")
        (self.tmp / "doc.md").write_text(json.dumps(DOCUMENT), encoding="utf-8")
        self.files = self.tmp / "files.txt"
        self.files.write_text("docx doc.docx\nmarkdown doc.md\n", encoding="utf-8")

    def run_suite(self, out: str, *extra: str, **plants: str) -> tuple[subprocess.CompletedProcess, dict]:
        env = {key: value for key, value in os.environ.items() if not key.startswith("PLANT_")} | plants
        argv = [sys.executable, "-B", str(RUN), "--weavon", str(self.weavon), "--out", str(self.tmp / out)]
        proc = subprocess.run(
            [*argv, "--files", str(self.files), "--root", str(self.tmp), *extra], env=env, capture_output=True, text=True
        )
        result = json.loads((self.tmp / out).read_text(encoding="utf-8")) if (self.tmp / out).exists() else {}
        return proc, result

    def test_a_lossless_writer_scores_100(self) -> None:
        proc, result = self.run_suite("clean.json")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(result["summary"]["docx"], {"files": 1, "errors": 0, "text": 100.0, "structure": 100.0})
        self.assertIn("docx           1      0  100.0     100.0", proc.stdout)

    def test_a_planted_writer_loss_lowers_the_scores_of_that_format_only(self) -> None:
        proc, result = self.run_suite("lossy.json", PLANT_DROP_TABLES="1")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        docx = next(row for row in result["files"] if row["format"] == "docx")
        self.assertEqual(docx["changed"], {"Table": [1, 0]})
        self.assertLess(result["summary"]["docx"]["structure"], 100.0)
        self.assertLess(result["summary"]["docx"]["text"], 100.0)
        self.assertEqual(result["summary"]["markdown"]["structure"], 100.0)

    def test_a_lower_score_than_the_baseline_exits_1(self) -> None:
        self.run_suite("baseline.json")
        baseline = str(self.tmp / "baseline.json")
        proc, _ = self.run_suite("same.json", "--baseline", baseline)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        proc, _ = self.run_suite("lossy.json", "--baseline", baseline, PLANT_DROP_TABLES="1")
        self.assertEqual(proc.returncode, 1)
        self.assertIn("docx: the structure score", proc.stderr)

    def test_a_different_file_count_than_the_baseline_exits_1(self) -> None:
        self.run_suite("baseline.json")
        self.files.write_text("docx doc.docx\ndocx doc.docx\nmarkdown doc.md\n", encoding="utf-8")
        proc, _ = self.run_suite("more.json", "--baseline", str(self.tmp / "baseline.json"))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("docx: 2 files, the baseline has 1", proc.stderr)

    def test_a_failed_conversion_scores_0_and_is_not_a_match(self) -> None:
        proc, result = self.run_suite("failed.json", PLANT_FAIL="1")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(result["summary"]["docx"], {"files": 1, "errors": 1, "text": 0.0, "structure": 0.0})
        self.assertIn("exit code 3", result["files"][0]["error"])

    def test_a_missing_program_exits_with_the_tool_missing_code(self) -> None:
        self.weavon.unlink()
        proc, _ = self.run_suite("none.json")
        self.assertEqual(proc.returncode, 77)
        self.assertIn("is not an executable file", proc.stderr)


class ScoreTest(unittest.TestCase):
    def test_the_text_score_is_the_share_of_equal_words(self) -> None:
        first = {"blocks": [para("a", "b", "c", "d")]}
        last = {"blocks": [para("a", "b", "c")]}
        self.assertEqual(run.score(first, last)["text"], 85.7)

    def test_the_structure_score_weights_each_element(self) -> None:
        first = {"blocks": [table("x"), table("y"), para("z")]}
        last = {"blocks": [table("x"), para("y"), para("z")]}
        self.assertEqual(run.score(first, last)["structure"], 50.0)


class CorpusTest(unittest.TestCase):
    def test_files_txt_is_the_output_of_the_corpus_tool(self) -> None:
        stored = corpus.FILES.read_text(encoding="utf-8")
        self.assertEqual(stored, corpus.render(corpus.selection()), "run python3 tools/roundtrip/corpus.py")

    def test_each_format_has_100_inputs_that_load(self) -> None:
        chosen = corpus.read_list()
        for fmt in corpus.FORMATS:
            with self.subTest(format=fmt):
                sources = [source for f, source in chosen if f == fmt]
                self.assertEqual(len(sources), corpus.PER_FORMAT)
                self.assertTrue(all(corpus.source_bytes(fmt, source) for source in sources))


if __name__ == "__main__":
    unittest.main()
