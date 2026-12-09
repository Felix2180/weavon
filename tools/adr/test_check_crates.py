#!/usr/bin/env python3
"""Tests for tools/adr/check_crates.py with planted faults."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "check_crates.py"

LAYERS = {
    "weavon-ast": ("0", ""),
    "weavon-layout": ("0", ""),
    "weavon-layout-core": ("0", ""),
    "weavon-core": ("1", ""),
    "weavon-html": ("2a", ""),
    "weavon-latex": ("2a", ""),
    "weavon-latex-core": ("2a", ""),
    "weavon-markdown": ("2b", "`weavon-html`"),
    "weavon-cli": ("5", ""),
}
LINKS = {
    "weavon-ast": [],
    "weavon-layout": ["weavon-layout-core"],
    "weavon-layout-core": [],
    "weavon-core": ["weavon-ast"],
    "weavon-html": ["weavon-core"],
    "weavon-latex": ["weavon-latex-core"],
    "weavon-latex-core": ["weavon-layout-core"],
    "weavon-markdown": ["weavon-html"],
    "weavon-cli": ["weavon-markdown"],
}
PLANNED = {"weavon-pages": "none", "weavon-cos": "not decided"}
ALLOWLIST = [("weavon-latex-core", "weavon-layout-core")]


def record_text(layers: dict, planned: dict, allowlist: list) -> str:
    lines = [
        "# 0006. Crates and layers",
        "",
        "| Crate | Plane | Inputs | Outputs | Allowed dependencies |",
        "| --- | --- | --- | --- | --- |",
        *(f"| `{crate}` | P3 | In | Out | {allowed} |" for crate, allowed in planned.items()),
        "",
        "| Crate | Layer | Format links |",
        "| --- | --- | --- |",
        *(f"| `{crate}` | {layer} | {links} |" for crate, (layer, links) in layers.items()),
        "",
        "| From | To | Reason |",
        "| --- | --- | --- |",
        *(f"| `{source}` | `{target}` | Test |" for source, target in allowlist),
        "",
    ]
    return "\n".join(lines)


def metadata(links: dict, dev: dict | None = None) -> dict:
    dev = dev or {}
    return {
        "packages": [
            {
                "name": crate,
                "dependencies": [{"name": dep, "kind": None} for dep in deps]
                + [{"name": dep, "kind": "dev"} for dep in dev.get(crate, [])],
            }
            for crate, deps in links.items()
        ]
    }


class CheckCratesTest(unittest.TestCase):
    def run_check(self, layers=None, links=None, planned=None, allowlist=None, dev=None, text=None):
        with tempfile.TemporaryDirectory(prefix="weavon-adr-") as tmp:
            record = Path(tmp, "0006-crates.md")
            record.write_text(
                text if text is not None else record_text(layers or LAYERS, PLANNED if planned is None else planned, ALLOWLIST if allowlist is None else allowlist),
                encoding="utf-8",
            )
            meta = Path(tmp, "metadata.json")
            meta.write_text(json.dumps(metadata(links or LINKS, dev)), encoding="utf-8")
            return subprocess.run(
                [sys.executable, "-B", str(SCRIPT), "--record", str(record), "--metadata", str(meta)],
                capture_output=True,
                text=True,
                check=False,
            )

    def assertFailsWith(self, result, message: str) -> None:
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn(message, result.stderr)

    def test_the_workspace_and_the_record_agree(self) -> None:
        result = self.run_check()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("planned: weavon-cos\nplanned: weavon-pages\n", result.stdout)
        self.assertIn(f"{len(LINKS)} crates and {sum(map(len, LINKS.values()))} links agree", result.stdout)

    def test_a_crate_folder_with_no_row_fails(self) -> None:
        result = self.run_check(links={**LINKS, "weavon-new": ["weavon-core"]})
        self.assertFailsWith(result, "weavon-new: crate folder with no row in the layer table")

    def test_a_row_with_no_crate_fails(self) -> None:
        result = self.run_check(layers={**LAYERS, "weavon-gone": ("1", "")})
        self.assertFailsWith(result, "weavon-gone: row names no workspace crate and no planned crate")

    def test_an_upward_link_fails(self) -> None:
        result = self.run_check(links={**LINKS, "weavon-core": ["weavon-ast", "weavon-markdown"]})
        self.assertFailsWith(result, "weavon-core -> weavon-markdown: goes up from layer 1 to layer 2b")

    def test_an_upward_dev_dependency_passes(self) -> None:
        result = self.run_check(dev={"weavon-core": ["weavon-cli"]})
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_a_2a_crate_with_a_format_link_fails(self) -> None:
        result = self.run_check(links={**LINKS, "weavon-html": ["weavon-core", "weavon-latex"]})
        self.assertFailsWith(result, "weavon-html -> weavon-latex: a 2a crate links to the format crate weavon-latex")

    def test_a_2b_link_outside_its_fixed_list_fails(self) -> None:
        result = self.run_check(links={**LINKS, "weavon-markdown": ["weavon-html", "weavon-latex"]})
        self.assertFailsWith(result, "weavon-markdown -> weavon-latex: format link not in the fixed list of weavon-markdown")

    def test_a_stale_entry_of_a_fixed_list_fails(self) -> None:
        result = self.run_check(links={**LINKS, "weavon-markdown": ["weavon-core"]})
        self.assertFailsWith(result, "weavon-markdown: the fixed list names weavon-html, but weavon-markdown has no link to it")

    def test_format_links_on_a_crate_that_is_not_2b_fail(self) -> None:
        result = self.run_check(layers={**LAYERS, "weavon-html": ("2a", "`weavon-latex`")})
        self.assertFailsWith(result, "weavon-html: only a 2b crate has format links")

    def test_a_split_crate_used_by_a_different_crate_fails(self) -> None:
        result = self.run_check(links={**LINKS, "weavon-html": ["weavon-core", "weavon-layout-core"]})
        self.assertFailsWith(result, "weavon-html -> weavon-layout-core: only weavon-layout can depend on its split crate weavon-layout-core")

    def test_the_allowlist_entry_is_the_exception(self) -> None:
        result = self.run_check(allowlist=[])
        self.assertFailsWith(result, "weavon-latex-core -> weavon-layout-core: only weavon-layout can depend on its split crate")

    def test_an_allowlist_entry_with_no_dependency_fails(self) -> None:
        result = self.run_check(allowlist=[*ALLOWLIST, ("weavon-html", "weavon-layout-core")])
        self.assertFailsWith(result, "weavon-html -> weavon-layout-core: allowlist entry with no such dependency")

    def test_a_built_planned_crate_with_no_decision_fails(self) -> None:
        result = self.run_check(layers={**LAYERS, "weavon-cos": ("1", "")}, links={**LINKS, "weavon-cos": ["weavon-core"]})
        self.assertFailsWith(result, "weavon-cos: the crate folder exists, so its allowed dependencies must be decided")

    def test_a_built_planned_crate_with_a_dependency_outside_its_list_fails(self) -> None:
        result = self.run_check(layers={**LAYERS, "weavon-pages": ("0", "")}, links={**LINKS, "weavon-pages": ["weavon-ast"]})
        self.assertFailsWith(result, "weavon-pages -> weavon-ast: not an allowed dependency of this planned crate")

    def test_a_built_planned_crate_inside_its_list_passes(self) -> None:
        result = self.run_check(
            layers={**LAYERS, "weavon-pages": ("1", "")},
            links={**LINKS, "weavon-pages": ["weavon-core"]},
            planned={"weavon-pages": "`weavon-core`"},
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("planned: weavon-pages", result.stdout)

    def test_a_record_with_no_layer_table_is_an_input_error(self) -> None:
        result = self.run_check(text="# 0006. Crates and layers\n")
        self.assertEqual(result.returncode, 2)
        self.assertIn("no table with the header '| Crate | Layer | Format links |'", result.stderr)


if __name__ == "__main__":
    unittest.main()
