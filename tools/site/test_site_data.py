from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import site_data  # noqa: E402

ROOT = site_data.ROOT


def recorded_units(expected: Path) -> int:
    """The number of units in the stored oracle results. The harness compares each of them."""
    return sum(
        len(json.loads(path.read_text(encoding="utf-8"))["units"])
        for path in expected.rglob("*.json")
        if not path.name.startswith("._")
    )


class UnsafeOverrideTest(unittest.TestCase):
    def crate_with(self, source: str) -> bool:
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp) / "src"
            (src / "ffi").mkdir(parents=True)
            (src / "lib.rs").write_text("pub mod ffi;\n", encoding="utf-8")
            (src / "ffi" / "mod.rs").write_text(source, encoding="utf-8")
            return site_data.has_unsafe_override(src)

    def test_crate_level_allow(self) -> None:
        self.assertTrue(self.crate_with("#![allow(unsafe_code)]\n"))

    def test_item_allow_with_reason(self) -> None:
        self.assertTrue(self.crate_with('#[allow(unsafe_code, reason = "exports a C ABI symbol")]\nfn f() {}\n'))

    def test_crate_level_deny_with_reason(self) -> None:
        self.assertTrue(self.crate_with('#![deny(unsafe_code, reason = "only the FFI module needs it")]\n'))

    def test_item_allow_on_several_lines(self) -> None:
        self.assertTrue(self.crate_with('#[allow(\n    unsafe_code,\n    reason = "reads guest memory"\n)]\nfn f() {}\n'))

    def test_forbid_is_no_override(self) -> None:
        self.assertFalse(self.crate_with("#![forbid(unsafe_code)]\n"))


class ConformanceCountTest(unittest.TestCase):
    def test_published_units_match_the_stored_oracle_results(self) -> None:
        published = json.loads((ROOT / "site/data/latest.json").read_text(encoding="utf-8"))["summary"]["conformance"]
        recorded = recorded_units(ROOT / "conformance/expected")
        self.assertEqual(
            published["total"],
            recorded,
            f"site/data/latest.json counts {published['total']:,} units, and conformance/expected/ records {recorded:,}. "
            "Run scripts/gate.sh --update-spec.",
        )

    def test_published_passing_units_match_the_baseline(self) -> None:
        published = json.loads((ROOT / "site/data/latest.json").read_text(encoding="utf-8"))["summary"]["conformance"]
        baseline = json.loads((ROOT / "spec/baseline.json").read_text(encoding="utf-8"))["passing"]
        self.assertEqual(published["passing"], len(baseline))


if __name__ == "__main__":
    unittest.main()
