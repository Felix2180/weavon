from __future__ import annotations

import json
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import site_proof  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
PAGE = (ROOT / "site/proof.html").read_text(encoding="utf-8")
FIRST = re.search(r'<a class="receipt" href="[^"]*" data-receipt="spec/capabilities\.json" data-pointer="/summary/units/passing">([^<]*)</a>', PAGE)

RECEIPT = {
    "schema": 1,
    "gate": "verapdf",
    "command": "python3 check.py --out spec/proof/verapdf.json",
    "commit": "657139fd",
    "measured_utc": "2026-12-11T10:00:00Z",
    "tool": "veraPDF",
    "passed": 41,
    "total": 42,
}


def with_receipt(receipt: dict) -> tuple[tempfile.TemporaryDirectory, Path]:
    tmp = tempfile.TemporaryDirectory()
    root = Path(tmp.name)
    (root / site_proof.RECEIPT_DIR).mkdir(parents=True)
    (root / site_proof.RECEIPT_DIR / f"{receipt['gate']}.json").write_text(json.dumps(receipt), encoding="utf-8")
    return tmp, root


class PublishedPageTest(unittest.TestCase):
    def test_each_number_on_the_page_has_a_receipt(self) -> None:
        self.assertEqual(site_proof.check_receipts(PAGE, ROOT), [])

    def test_the_page_links_each_result_file(self) -> None:
        receipts = set(re.findall(r'data-receipt="([^"]+)"', PAGE))
        for path in ("spec/capabilities.json", "spec/pandoc-testsuite.json", "spec/corpus.json", "spec/server-summary.json"):
            self.assertIn(path, receipts)
        self.assertEqual(len([p for p in receipts if p.startswith("benchmarks/results/")]), 3)

    def test_checks_with_no_receipt_are_pending(self) -> None:
        rows = re.findall(r'<tr><th scope="row">([^<]+)</th><td>(Pending|Pass|Fail)</td>', PAGE)
        self.assertEqual(rows, [(gate.name, "Pending") for gate in site_proof.GATES])


class PlantedFaultTest(unittest.TestCase):
    def test_a_broken_receipt_path_fails(self) -> None:
        broken = PAGE.replace('data-receipt="spec/corpus.json"', 'data-receipt="spec/corpus-missing.json"', 1)
        problems = site_proof.check_receipts(broken, ROOT)
        self.assertEqual(len(problems), 1)
        self.assertIn("'spec/corpus-missing.json' does not exist", problems[0])

    def test_a_link_to_a_different_file_fails(self) -> None:
        broken = PAGE.replace(f'href="{site_proof.BLOB}spec/corpus.json" data-receipt', f'href="{site_proof.BLOB}spec/baseline.json" data-receipt', 1)
        problems = site_proof.check_receipts(broken, ROOT)
        self.assertEqual(len(problems), 1)
        self.assertIn("does not open 'spec/corpus.json'", problems[0])

    def test_a_changed_number_fails(self) -> None:
        self.assertIsNotNone(FIRST)
        broken = PAGE.replace(FIRST.group(0), FIRST.group(0).replace(f">{FIRST.group(1)}<", ">66,998<"), 1)
        problems = site_proof.check_receipts(broken, ROOT)
        self.assertEqual(len(problems), 1)
        self.assertIn("'66,998' differs from", problems[0])

    def test_a_pointer_to_no_value_fails(self) -> None:
        broken = PAGE.replace('data-pointer="/summary/units/passing"', 'data-pointer="/summary/units/missing"', 1)
        problems = site_proof.check_receipts(broken, ROOT)
        self.assertEqual(len(problems), 1)
        self.assertIn("has no value at /summary/units/missing", problems[0])

    def test_a_number_without_a_receipt_fails(self) -> None:
        broken = PAGE.replace('<section id="method"', "<p>See table 7.</p>\n<section id=\"method\"", 1)
        problems = site_proof.check_receipts(broken, ROOT)
        self.assertEqual(problems, [problems[0]])
        self.assertIn("number without a receipt link: 'See table 7.'", problems[0])

    def test_names_with_digits_are_not_numbers(self) -> None:
        html = "<main><p>W3C, SHA-256, PDF/UA-1, Apache-2.0, x86_64</p></main>"
        self.assertEqual(site_proof.check_receipts(html, ROOT), [])


class ReceiptHookTest(unittest.TestCase):
    def test_a_receipt_turns_a_pending_check_into_numbers(self) -> None:
        tmp, root = with_receipt(RECEIPT)
        with tmp:
            html = f"<main>{site_proof.gates_section(site_proof.Receipts(root))}</main>"
            self.assertEqual(site_proof.check_receipts(html, root), [])
        self.assertIn('<th scope="row">veraPDF validation</th><td>Fail</td>', html)
        self.assertIn('data-receipt="spec/proof/verapdf.json" data-pointer="/passed">41</a> of ', html)
        self.assertEqual(html.count("<td>Pending</td>"), len(site_proof.GATES) - 1)

    def test_a_receipt_that_breaks_the_schema_is_refused(self) -> None:
        tmp, root = with_receipt({key: value for key, value in RECEIPT.items() if key != "commit"})
        with tmp, self.assertRaisesRegex(ValueError, r"\$\.commit is missing"):
            site_proof.gates_section(site_proof.Receipts(root))

    def test_a_receipt_with_more_passed_than_total_is_refused(self) -> None:
        tmp, root = with_receipt({**RECEIPT, "passed": 43})
        with tmp, self.assertRaisesRegex(ValueError, "larger than"):
            site_proof.gates_section(site_proof.Receipts(root))

    def test_the_served_schema_is_the_schema_the_page_checks(self) -> None:
        served = json.loads((ROOT / "site/data/proof.schema.json").read_text(encoding="utf-8"))
        self.assertEqual(served["required"], ["schema", "gate", "command", "commit", "measured_utc", "passed", "total"])
        self.assertEqual(served["properties"]["gate"]["enum"], [gate.key for gate in site_proof.GATES])
        self.assertEqual(site_proof.schema_problems(RECEIPT, served), [])


if __name__ == "__main__":
    unittest.main()
