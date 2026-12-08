"""Unit tests for bound-span single-source facts, unbound-quantity allowlist, release gate, and live site verifier.

Run from the repository root:

    uv run --python 3.11 python -B -m unittest tools/measure/test_facts.py -v
"""

from __future__ import annotations

import contextlib
import functools
import hashlib
import http.server
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import threading
import unittest
import zipfile
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/site"))

import build_site  # noqa: E402
import check_facts  # noqa: E402
import site_data as D  # noqa: E402


def _copy_file(src_root: Path, dst_root: Path, rel: str) -> None:
    src = src_root / rel
    dst = dst_root / rel
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dst)


def _build_minimal_repo_copy(dst_root: Path) -> None:
    """Builds a fast self-contained repo copy with filtered allowlist for planted-fault tests."""
    repo = D.load_repo_facts(ROOT)
    static_files = [
        "Cargo.toml",
        "rust-toolchain.toml",
        "CHANGELOG.md",
        "README.md",
        "CITATION.cff",
        "Dockerfile",
        "action.yml",
        "AGENTS.md",
        "install.sh",
        "install.ps1",
        "spec/capabilities.json",
        "spec/baseline.json",
        "spec/conformance-summary.json",
        "spec/server-summary.json",
        "spec/corpus.json",
        "spec/pandoc-testsuite.json",
        "benchmarks/results/0.3.0-wall-macos-arm64.json",
        "benchmarks/results/0.3.0-wasm.json",
        "benchmarks/results/0.3.0-release-assets.json",
        "spec/inventory/oracle.json",
        "spec/inventory/input-formats.json",
        "spec/inventory/output-formats.json",
        "spec/inventory/extensions.json",
        "spec/inventory/options.json",
        "spec/inventory/highlight-languages.json",
        "docs/SERVER.md",
        "docs/BENCHMARKS.md",
        "docs/ARCHITECTURE.md",
        "docs/INTEGRATIONS.md",
        "docs/CONTRIBUTING.md",
        "docs/ISSUES.md",
        "docs/ADR.md",
        "tools/bench/corpus_throughput.py",
        "tools/math-parity/make_audit_golden.py",
        "tools/fetch-csl-locales.sh",
        ".github/workflows/release.yml",
        ".github/workflows/ci.yml",
        ".github/workflows/pages.yml",
        ".github/workflows/docker.yml",
        "crates/weavon/src/lib.rs",
        "bindings/python/pyproject.toml",
        "bindings/python/native/Cargo.toml",
        "bindings/node/package.json",
        "bindings/node/native/Cargo.toml",
        "plugins/vscode/package.json",
        "packaging/homebrew/weavon.rb",
        "packaging/homebrew-core/weavon.rb",
        "packaging/scoop/weavon.json",
        "packaging/winget/Weavon.Weavon.yaml",
        "packaging/winget/Weavon.Weavon.installer.yaml",
        "packaging/winget/Weavon.Weavon.locale.en-US.yaml",
        "crates/weavon/src/formats.rs",
        "crates/weavon-data/data/terms.tsv",
        "crates/weavon-highlight/data/syntax-definitions.txt",
        "crates/weavon-highlight/data/replay.txt",
        "crates/weavon-lua/MODULES.md",
    ]
    copied: set[str] = set()
    for rel in static_files:
        _copy_file(ROOT, dst_root, rel)
        copied.add(rel)

    # Copy all generated site/ files and assets/ SVGs so exact byte compare passes.
    for rel in build_site.outputs().keys():
        full = f"site/{rel}"
        _copy_file(ROOT, dst_root, full)
        copied.add(full)
    for rel in build_site.repo_outputs().keys():
        full = f"assets/{rel}"
        _copy_file(ROOT, dst_root, full)
        copied.add(full)

    for rs in (ROOT / "crates/weavon-highlight/clean_defs").glob("*.rs"):
        if not rs.name.startswith("._"):
            rel = rs.relative_to(ROOT).as_posix()
            _copy_file(ROOT, dst_root, rel)
            copied.add(rel)

    for member in repo["workspaceMembers"]:
        rel = f"crates/{member}/Cargo.toml"
        _copy_file(ROOT, dst_root, rel)
        copied.add(rel)

    for unsafe_crate in repo["cratesUnsafeBoundary"]:
        src_dir = ROOT / "crates" / unsafe_crate / "src"
        for rs in src_dir.rglob("*.rs"):
            if rs.name.startswith("._"):
                continue
            text = rs.read_text(encoding="utf-8", errors="ignore")
            if "allow(unsafe_code)" in text or "deny(unsafe_code)" in text:
                rel = rs.relative_to(ROOT).as_posix()
                _copy_file(ROOT, dst_root, rel)
                copied.add(rel)
                break

    # Filter spec/facts-allowlist.json to entries whose path exists in the minimal copy.
    full_allow = json.loads((ROOT / check_facts.ALLOWLIST_REL).read_text(encoding="utf-8"))
    filtered = [e for e in full_allow["entries"] if e["path"] in copied]
    allow_dst = dst_root / check_facts.ALLOWLIST_REL
    allow_dst.parent.mkdir(parents=True, exist_ok=True)
    allow_dst.write_text(json.dumps({"entries": filtered}, indent=2) + "\n", encoding="utf-8")


class TestSingleSourceFacts(unittest.TestCase):
    _tmpdir: tempfile.TemporaryDirectory[str]
    tmp_root: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls._tmpdir = tempfile.TemporaryDirectory(prefix="weavon-facts-test-")
        cls.tmp_root = Path(cls._tmpdir.name)
        _build_minimal_repo_copy(cls.tmp_root)

    @classmethod
    def tearDownClass(cls) -> None:
        cls._tmpdir.cleanup()

    def _mutate_file(self, rel: str, transform) -> None:
        """Temporarily edits a file in `tmp_root` and restores it after the test."""
        path = self.tmp_root / rel
        existed = path.exists()
        original = path.read_text(encoding="utf-8") if existed else None

        def restore() -> None:
            if existed:
                path.write_text(original, encoding="utf-8")
            elif path.exists():
                path.unlink()

        self.addCleanup(restore)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(transform(original or ""), encoding="utf-8")

    def _run_cli(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, "-B", str(ROOT / "tools/site/build_site.py"), *args],
            cwd=ROOT,
            text=True,
            capture_output=True,
            check=False,
        )

    # -------------------------------------------------------------------------
    # Clean repo & CLI smoke checks
    # -------------------------------------------------------------------------

    def test_clean_repo_passes_build_site_check(self) -> None:
        proc = self._run_cli("--check")
        self.assertEqual(proc.returncode, 0, msg=f"stdout:\n{proc.stdout}\nstderr:\n{proc.stderr}")

    def test_list_facts_reports_zero_stale_and_unrecorded_sources(self) -> None:
        proc = self._run_cli("--list-facts")
        self.assertEqual(proc.returncode, 0, msg=proc.stderr)
        self.assertIn("UNRECORDED_RESULT_FILES (unrecorded run, replace):", proc.stdout)
        self.assertIn("stale=0", proc.stdout.splitlines()[-1])

    def test_minimal_temp_copy_passes_clean(self) -> None:
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 0, msg=proc.stderr)

    # -------------------------------------------------------------------------
    # Point 1: Bound fact spans check & rewrite
    # -------------------------------------------------------------------------

    def test_point1_bound_spans_fail_on_drift_and_rewrite_restores(self) -> None:
        """Point 1: drifting a bound span fails check; rewrite_repo restores it from the source."""
        self._mutate_file(
            "README.md",
            lambda text: text.replace("<!-- fact:binary_size_mb -->8.98 MB<!-- /fact -->", "<!-- fact:binary_size_mb -->9.00 MB<!-- /fact -->", 1),
        )
        _, findings = check_facts.check_repo(self.tmp_root)
        stale = [f for f in findings if f.status == "stale" and f.path == "README.md" and f.fact == "binary_size_mb"]
        self.assertTrue(stale, msg=findings)

        files_changed, spans_total = check_facts.rewrite_repo(self.tmp_root)
        self.assertEqual(files_changed, 1)
        self.assertGreater(spans_total, 400)
        _, after = check_facts.check_repo(self.tmp_root)
        self.assertEqual([f for f in after if f.status == "stale"], [])

    def test_point1_unknown_and_unclosed_bound_spans_fail(self) -> None:
        """Point 1: unknown fact keys and unclosed markers fail check."""
        self._mutate_file(
            "docs/INTEGRATIONS.md",
            lambda text: text + "\n<!-- fact:no_such_key -->123<!-- /fact -->\n<!-- fact:binary_size_mb -->8.98 MB\n",
        )
        _, findings = check_facts.check_repo(self.tmp_root)
        stale = [f for f in findings if f.status == "stale" and f.path == "docs/INTEGRATIONS.md"]
        facts = {f.fact for f in stale}
        self.assertIn("no_such_key", facts, msg=stale)
        self.assertIn("bound_span", facts, msg=stale)

    def test_point1_changing_wall_rows_and_rebuilding_site_fails_bound_spans_in_readme_and_benchmarks(self) -> None:
        """Point 1 + Item 3: mutating WALL_ROWS and rebuilding site JSON fails bound spans in README.md and docs/BENCHMARKS.md."""
        def mutate_wall(text: str) -> str:
            doc = json.loads(text)
            for row in doc["wallRows"]:
                if row["slug"] == "md-html":
                    row["weavonMs"] = 19.50
                if row["slug"] == "json-latex-plain":
                    row["weavonRssMiB"] = 7.9
            return json.dumps(doc, indent=2) + "\n"

        self._mutate_file("benchmarks/results/0.3.0-wall-macos-arm64.json", mutate_wall)
        mutated_repo = D.load_repo_facts(self.tmp_root)
        with (
            mock.patch.object(build_site, "ROOT", self.tmp_root),
            mock.patch.object(build_site, "_ACTIVE_REPO", mutated_repo),
            mock.patch.object(D, "WALL_ROWS", mutated_repo["wallRows"]),
            mock.patch.object(D, "WALL_SLUGS", mutated_repo["wallSlugs"]),
        ):
            rebuilt_facts = json.dumps(build_site.facts_json(mutated_repo), indent=2) + "\n"
            rebuilt_latest = json.dumps(build_site.latest_json(mutated_repo), indent=2) + "\n"
        self._mutate_file("site/data/facts.json", lambda _: rebuilt_facts)
        self._mutate_file("site/data/latest.json", lambda _: rebuilt_latest)

        _, findings = check_facts.check_repo(self.tmp_root)
        stale = [f for f in findings if f.status == "stale"]
        stale_paths = {f.path for f in stale}
        self.assertIn("README.md", stale_paths, msg=stale)
        self.assertIn("docs/BENCHMARKS.md", stale_paths, msg=stale)

    # -------------------------------------------------------------------------
    # Point 2 & Point 4: Allowlist unused-entry failure & fix/pandoc-3.14-proof
    # -------------------------------------------------------------------------

    def test_point2_and_point4_allowlist_unused_entry_and_pandoc_branch_entries(self) -> None:
        """Point 2 + Point 4: exact allowlist entries exist for fix/pandoc-3.14-proof and fail when those lines change."""
        full_allow = json.loads((ROOT / check_facts.ALLOWLIST_REL).read_text(encoding="utf-8"))
        branch_entries = [
            e for e in full_allow["entries"]
            if e["reason"] == "owned by branch fix/pandoc-3.14-proof"
        ]
        branch_paths = {e["path"] for e in branch_entries}
        self.assertIn("tools/math-parity/make_audit_golden.py", branch_paths)
        self.assertIn("tools/fetch-csl-locales.sh", branch_paths)

        # Simulate fix/pandoc-3.14-proof updating tools/fetch-csl-locales.sh -> unused allowlist entry MUST fail.
        self._mutate_file(
            "tools/fetch-csl-locales.sh",
            lambda text: text.replace("Pandoc 3.13", "<!-- fact:pandoc_version -->Pandoc 3.14<!-- /fact -->"),
        )
        _, findings = check_facts.check_repo(self.tmp_root)
        unused = [f for f in findings if f.status == "stale" and f.fact == "allowlist" and f.path == "tools/fetch-csl-locales.sh"]
        self.assertTrue(unused, msg=findings)
        self.assertIn("remove unused allowlist entry", unused[0].expected)

    def test_point2_unbound_quantity_message_names_file_line_and_both_fixes(self) -> None:
        """Point 2: unbound quantity error message names file, line, bind-to-fact, and allowlist."""
        self._mutate_file("README.md", lambda text: text + "\nThe binary is 9100000 B.\n")
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("README.md:", proc.stderr)
        self.assertIn("9100000 B", proc.stderr)
        self.assertIn("<!-- fact:KEY -->", proc.stderr)
        self.assertIn("spec/facts-allowlist.json", proc.stderr)

    # -------------------------------------------------------------------------
    # Point 3: 9 orchestrator inputs + 24 verifier inputs + 20 novel wordings
    # -------------------------------------------------------------------------

    def test_point3_all_9_repro_24_verifier_and_20_novel_wordings_fail(self) -> None:
        """Point 3: all 9 orchestrator repro inputs, all 24 verifier inputs, and 20 novel wordings must fail."""
        # Group A: All 9 inputs from the orchestrator reproduction
        repro_9 = [
            ("repro_1_bytes", "README.md", "The binary is 9,256,784 bytes."),
            ("repro_2_html_b", "README.md", "Weavon reads <b>55</b> formats."),
            ("repro_3_md_ms", "README.md", "Markdown to HTML takes 24.90 ms."),
            ("repro_4_plain_B", "README.md", "The binary is 9100000 B."),
            ("repro_5_table_readers", "README.md", "| Readers | 55 |"),
            ("repro_6_strong_of", "README.md", "Weavon passes <strong>66,000</strong> of 66,119 units."),
            ("repro_7_rs_doc", "crates/weavon/src/lib.rs", "//! Matches Pandoc 3.13 output."),
            ("repro_8_rs_comment", "crates/weavon/src/lib.rs", "// Matches Pandoc 3.13 output."),
            ("repro_9_docx_ms_v", "README.md", "DOCX to JSON takes 25.00 ms in v0.3.0."),
        ]

        # Group B (append cases): verifier's first report planted lines
        verifier_append = [
            ("ver_1_space_sep", "docs/INTEGRATIONS.md", "Weavon passes 66 073 conformance units."),
            ("ver_2_dot_sep", "docs/INTEGRATIONS.md", "Weavon passes 66.073 conformance units."),
            ("ver_3_no_sep", "docs/INTEGRATIONS.md", "Weavon passes 66073 conformance units."),
            ("ver_4_mib", "docs/INTEGRATIONS.md", "The stripped macOS ARM64 binary is 8.83 MiB."),
            ("ver_5_bytes", "docs/INTEGRATIONS.md", "The macOS ARM64 binary is 9,256,784 bytes."),
            ("ver_6_about_mb", "docs/INTEGRATIONS.md", "Weavon ships in about 9.3 MB."),
            ("ver_7_html_tags_dash", "site/dashboard.html", "<p>Weavon supports <b>55</b> formats.</p>"),
            ("ver_8_table_cell", "docs/INTEGRATIONS.md", "| Input formats | 55 |"),
            ("ver_9_rust_doc", "crates/weavon/src/lib.rs", "//! Compatible with Pandoc 3.13."),
            ("ver_10_int_speed", "docs/INTEGRATIONS.md", "Weavon runs 22x to 110x faster than Pandoc."),
            ("ver_11_hl_langs", "docs/INTEGRATIONS.md", "Weavon highlights 190 languages."),
            ("ver_12_lua_pair", "docs/INTEGRATIONS.md", "Weavon matches 460 of 468."),
            ("ver_13_wrong_date", "docs/INTEGRATIONS.md", "Weavon v0.3.0 (released 2026-12-01)."),
            ("ver_14_bench_l125", "site/benchmarks.html", "<p>Weavon 0.2.0 is the current release, compatible with Pandoc 3.13.</p>"),
            ("ver_16_contrib_alias", "docs/CONTRIBUTING.md", "Use the alias: Weavon 0.2.0 is the current release, compatible with Pandoc 3.13."),
            ("ver_17_adr_end", "docs/ADR.md", "Weavon 0.2.0 is the current release, compatible with Pandoc 3.13."),
            ("ver_18_tools_py", "tools/bench/corpus_throughput.py", "# Weavon 0.2.0 is the current release, compatible with Pandoc 3.13."),
            ("ver_19_unreg_site", "site/unregistered-guide.html", "<!doctype html><p>Weavon 0.2.0 uses 50 workspace crates.</p>"),
        ]

        # Group C: 20 novel wordings not specifically designed for
        novel_20 = [
            ("novel_1_dl_mb", "README.md", "Download size stays around 9.4 MB on Apple Silicon."),
            ("novel_2_readers", "README.md", "Only 51 readers ship in strict mode."),
            ("novel_3_writers", "README.md", "Total exporters: 80 writers."),
            ("novel_4_plain_bytes", "README.md", "Shipped artifact footprint: 8995752 B."),
            ("novel_5_peak_mib", "README.md", "Peak heap dropped to 14.2 MiB on the report."),
            ("novel_6_startup_ms", "README.md", "Startup latency hovers near 6.10 ms."),
            ("novel_7_batch_s", "README.md", "Typical batch run finishes in 2.45 s."),
            ("novel_8_speed_x", "README.md", "Throughput beats upstream by 33.5x on average."),
            ("novel_9_score_pct", "README.md", "Suite score sits at 99.85% today."),
            ("novel_10_langs", "README.md", "Currently bundles 189 languages out of the box."),
            ("novel_11_crates", "README.md", "Workspace layout splits across 59 crates."),
            ("novel_12_targets", "README.md", "CI publishes 6 targets per tag."),
            ("novel_13_workloads", "README.md", "Suite runs 12 workloads end to end."),
            ("novel_14_tests", "README.md", "CI ran 2,200 tests overnight."),
            ("novel_15_of_pair", "README.md", "Parity log records 465 of 468 callbacks."),
            ("novel_16_html_td", "docs/INTEGRATIONS.md", "<td><em>Writers</em></td><td>79</td>"),
            ("novel_17_md_bold_pipe", "docs/INTEGRATIONS.md", "| **Crates** | `59` |"),
            ("novel_18_bold_vtag", "docs/INTEGRATIONS.md", "We ship **v0.2.9** as the latest tag."),
            ("novel_19_rs_triple_slash", "crates/weavon/src/lib.rs", "/// Targets pandoc 3.12 compatibility behavior."),
            ("novel_20_rs_block_comment", "crates/weavon/src/lib.rs", "/* Measured 18.40 ms on laptop */"),
        ]

        for label, rel, planted in repro_9 + verifier_append + novel_20:
            with self.subTest(case=label):
                path = self.tmp_root / rel
                existed = path.exists()
                original = path.read_text(encoding="utf-8") if existed else ""
                try:
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text(original + "\n" + planted + "\n", encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == rel]
                    self.assertTrue(stale, msg=f"{label}: expected failure in {rel} for {planted!r}")
                finally:
                    if existed:
                        path.write_text(original, encoding="utf-8")
                    elif path.exists():
                        path.unlink()

        # Group B (6 in-place mutation cases from verifier's first report -> total 18 + 6 = 24 verifier cases)
        verifier_inplace = [
            ("ver_15_issues_open", "docs/ISSUES.md", "## Open divergences", "## Open divergences\n\nWeavon 0.2.0 is the current release, compatible with Pandoc 3.13."),
            ("ver_20_og_card_76_out", "site/assets/og-card.svg", "77 out", "76 out"),
            ("ver_21_readme_lua_bound", "README.md", "<!-- fact:lua_of -->468 of 468<!-- /fact -->", "<!-- fact:lua_of -->460 of 468<!-- /fact -->"),
            ("ver_22_readme_hl_bound", "README.md", "<!-- fact:highlight_languages -->194<!-- /fact -->", "<!-- fact:highlight_languages -->190<!-- /fact -->"),
            ("ver_23_manifest_926", "site/manifest.webmanifest", "8.98 MB binary", "9.26 MB binary"),
            ("ver_24_feed_date", "site/feed.xml", "2026-12-07T", "2026-12-01T"),
        ]
        for label, rel, old, new in verifier_inplace:
            with self.subTest(case=label):
                path = self.tmp_root / rel
                original = path.read_text(encoding="utf-8")
                self.assertIn(old, original, msg=f"{label}: {old!r} not in {rel}")
                try:
                    path.write_text(original.replace(old, new, 1), encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == rel]
                    self.assertTrue(stale, msg=f"{label}: expected failure in {rel}")
                finally:
                    path.write_text(original, encoding="utf-8")

    def test_structured_manifest_drift_fails(self) -> None:
        """Structured manifests outside docs fail when version drifts."""
        self._mutate_file(
            "bindings/python/pyproject.toml",
            lambda text: text.replace('version = "0.3.0"', 'version = "0.2.0"', 1),
        )
        self._mutate_file(
            "packaging/scoop/weavon.json",
            lambda text: text.replace('"version": "0.3.0"', '"version": "0.2.0"', 1),
        )
        _, findings = check_facts.check_repo(self.tmp_root)
        stale_paths = {f.path for f in findings if f.status == "stale"}
        self.assertIn("bindings/python/pyproject.toml", stale_paths)
        self.assertIn("packaging/scoop/weavon.json", stale_paths)

    def test_table_bare_number_and_bracketed_noun_number_fail(self) -> None:
        """Bare numeric cells in triggered tables and bracketed noun/number forms fail."""
        cases = [
            ("planted_table_row_readme", "README.md", "| Binary size (MB) | 9.31 |"),
            ("planted_bracketed_arch", "docs/ARCHITECTURE.md", "The workspace holds sixty crates (60)."),
            (
                "md_table_unit_header",
                "docs/INTEGRATIONS.md",
                "| Target | Size (MB) |\n| --- | ---: |\n| macOS | 9.31 |",
            ),
            (
                "md_table_bound_other_row",
                "docs/INTEGRATIONS.md",
                "| Metric | Value |\n| --- | ---: |\n| Crates | <!-- fact:crates -->61<!-- /fact --> |\n| Extra | 42 |",
            ),
            (
                "html_table_unit_header",
                "docs/INTEGRATIONS.md",
                "<table><tr><th>Metric</th><th>Size (MB)</th></tr><tr><td>Weavon</td><td>9.31</td></tr></table>",
            ),
            ("bracketed_formats", "docs/INTEGRATIONS.md", "Native formats (56) and units (66,119) pass."),
            ("bracketed_num_first", "docs/INTEGRATIONS.md", "Total 60 (crates) published."),
        ]
        for label, rel, planted in cases:
            with self.subTest(case=label):
                path = self.tmp_root / rel
                original = path.read_text(encoding="utf-8")
                try:
                    path.write_text(original.rstrip("\n") + "\n\n" + planted + "\n", encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == rel]
                    self.assertTrue(stale, msg=f"{label}: expected failure in {rel} for {planted!r}")
                finally:
                    path.write_text(original, encoding="utf-8")

    def test_item1_regression_against_1325880_fails(self) -> None:
        """Regression guard vs 1325880: spelled crate counts and release date/version lines fail."""
        cases = [
            ("spelled_fifty_one_crates", "README.md", "Weavon has fifty-one crates."),
            ("released_on_date_version", "README.md", "Released on 2026-12-05 as version 0.3.0."),
        ]
        for label, rel, planted in cases:
            with self.subTest(case=label):
                path = self.tmp_root / rel
                original = path.read_text(encoding="utf-8")
                try:
                    path.write_text(original.rstrip("\n") + "\n\n" + planted + "\n", encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == rel]
                    self.assertTrue(stale, msg=f"{label}: expected failure in {rel} for {planted!r}")
                finally:
                    path.write_text(original, encoding="utf-8")

    def test_item2_generated_quantity_grammar_cases_all_fail(self) -> None:
        """Every generated line from QUANTITY_GRAMMAR (each fact, unit, and number form) fails."""
        repo = D.load_repo_facts(self.tmp_root)
        cases = check_facts.generate_grammar_test_cases(repo)
        self.assertGreaterEqual(len(cases), 100)

        readme = self.tmp_root / "README.md"
        original = readme.read_text(encoding="utf-8")
        base_lines = original.rstrip("\n").splitlines()
        start_ln = len(base_lines) + 2
        planted_block = "\n".join(line for _, line in cases)
        try:
            readme.write_text("\n".join(base_lines) + "\n\n" + planted_block + "\n", encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            stale_lines = {
                f.line
                for f in findings
                if f.status == "stale" and f.path == "README.md" and f.fact == "unbound_quantity"
            }
            missed = [
                (cid, start_ln + idx, line)
                for idx, (cid, line) in enumerate(cases)
                if (start_ln + idx) not in stale_lines
            ]
            self.assertEqual(missed, [], msg=f"{len(missed)}/{len(cases)} generated cases missed: {missed[:10]}")
        finally:
            readme.write_text(original, encoding="utf-8")

    def test_item3_allowlist_classes_release_gate_and_merged_branch(self) -> None:
        """Allowlist classes are validated, release gate rejects pending, and merged pending branch fails normal check."""
        # 1. Normal CLI check prints pending count
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 0, msg=proc.stdout + proc.stderr)
        self.assertRegex(proc.stdout, r"pending=\d+")

        # 2. Release gate (--require-recorded) fails on pending allowlist entries even when result files are recorded
        proc_gate = self._run_cli("--check-facts", "--require-recorded", "--root", str(self.tmp_root))
        self.assertEqual(proc_gate.returncode, 1)
        self.assertIn("pending allowlist entries remain", proc_gate.stderr)

        # 3. Missing/invalid class or pending without branch fails check_repo
        al_path = self.tmp_root / "spec/facts-allowlist.json"
        orig_al = al_path.read_text(encoding="utf-8")
        try:
            doc = json.loads(orig_al)
            doc["entries"][0]["class"] = "bogus"
            al_path.write_text(json.dumps(doc), encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            self.assertTrue(any(f.status == "stale" and f.fact == "allowlist" for f in findings))

            doc = json.loads(orig_al)
            doc["entries"][0]["class"] = "pending"
            doc["entries"][0].pop("branch", None)
            al_path.write_text(json.dumps(doc), encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            self.assertTrue(any(f.status == "stale" and "missing branch" in f.found for f in findings))
        finally:
            al_path.write_text(orig_al, encoding="utf-8")

        # 4. Pending entry whose branch IS merged into main fails normal check (real git repo proof)
        with tempfile.TemporaryDirectory(prefix="weavon-git-merge-") as td:
            groot = Path(td)
            env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}
            subprocess.run(["git", "-C", str(groot), "init", "-b", "main"], check=True, capture_output=True)
            (groot / "a.txt").write_text("base\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(groot), "add", "a.txt"], check=True, capture_output=True)
            subprocess.run(["git", "-C", str(groot), "commit", "-m", "base"], check=True, capture_output=True, env=env)
            subprocess.run(["git", "-C", str(groot), "checkout", "-b", "fix/demo-merged"], check=True, capture_output=True)
            (groot / "b.txt").write_text("branch\n", encoding="utf-8")
            subprocess.run(["git", "-C", str(groot), "add", "b.txt"], check=True, capture_output=True)
            subprocess.run(["git", "-C", str(groot), "commit", "-m", "branch"], check=True, capture_output=True, env=env)
            subprocess.run(["git", "-C", str(groot), "checkout", "main"], check=True, capture_output=True)
            self.assertFalse(check_facts._is_branch_merged_into_main(groot, "fix/demo-merged"))
            subprocess.run(["git", "-C", str(groot), "merge", "--no-ff", "fix/demo-merged", "-m", "merge"], check=True, capture_output=True, env=env)
            self.assertTrue(check_facts._is_branch_merged_into_main(groot, "fix/demo-merged"))

        # And check_repo fails normal check when a pending branch is marked merged
        _, findings = check_facts.check_repo(self.tmp_root, merged_branches={"fix/pandoc-3.14-proof"})
        merged_stale = [f for f in findings if f.status == "stale" and f.fact == "allowlist_pending"]
        self.assertTrue(merged_stale, msg="expected allowlist_pending failure for merged branch")
        self.assertIn("fix/pandoc-3.14-proof", merged_stale[0].found)

    def test_item5_unified_counts_match_across_cli_modes_and_allowlist_file(self) -> None:
        """--check-facts, --list-facts, --update-facts, and spec/facts-allowlist.json report one consistent set of counts."""
        p_check = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        p_list = self._run_cli("--list-facts", "--root", str(self.tmp_root))
        p_upd = self._run_cli("--update-facts", "--root", str(self.tmp_root))
        self.assertEqual(p_check.returncode, 0, msg=p_check.stdout + p_check.stderr)
        self.assertEqual(p_list.returncode, 0, msg=p_list.stdout + p_list.stderr)
        self.assertEqual(p_upd.returncode, 0, msg=p_upd.stdout + p_upd.stderr)

        check_summary = p_check.stdout.strip().splitlines()[-1]
        list_summary = p_list.stdout.strip().splitlines()[-1]
        upd_summary = p_upd.stdout.strip().splitlines()[-1]

        # Extract key=value pairs from check and list summaries
        import re as _re
        kv_check = dict(_re.findall(r"(\w+)=(\d+)", check_summary))
        kv_list = dict(_re.findall(r"(\w+)=(\d+)", list_summary))
        kv_upd = dict(_re.findall(r"(\w+)=(\d+)", upd_summary))

        self.assertEqual(kv_check, kv_list, msg=f"check={check_summary!r} list={list_summary!r}")
        self.assertEqual(kv_check["bound_spans"], kv_upd["bound_spans"], msg=f"check={check_summary!r} upd={upd_summary!r}")

        doc = json.loads((self.tmp_root / "spec/facts-allowlist.json").read_text(encoding="utf-8"))
        self.assertEqual(int(kv_check["allowlist_entries"]), len(doc["entries"]))
        pending_file = sum(1 for e in doc["entries"] if e["class"] == "pending")
        self.assertEqual(int(kv_check["pending"]), pending_file)

    def test_times_repeat_count_passes_and_speed_comparisons_fail(self) -> None:
        """Plain repeat counts ('two times') pass, while '41x faster' and 'forty-two times as fast' fail."""
        readme = self.tmp_root / "README.md"
        original = readme.read_text(encoding="utf-8")
        try:
            readme.write_text(original.rstrip("\n") + "\n\nRun the command two times to see the cache.\n", encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            stale = [f for f in findings if f.status == "stale"]
            self.assertEqual(stale, [], msg=f"unexpected false alarm on repeat count: {stale}")

            for label, line in (
                ("41x_faster", "Weavon is 41x faster than Pandoc."),
                ("42_times_as_fast", "It is about forty-two times as fast."),
            ):
                with self.subTest(case=label):
                    readme.write_text(original.rstrip("\n") + "\n\n" + line + "\n", encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == "README.md"]
                    self.assertTrue(stale, msg=f"expected failure for {line!r}")
        finally:
            readme.write_text(original, encoding="utf-8")

    # -------------------------------------------------------------------------
    # PR 45 inventory & generator defect tests
    # -------------------------------------------------------------------------

    def test_lua_single_count_in_latest_and_facts_json(self) -> None:
        """PR 45 defect 1: latest.json and facts.json share one validated Lua count."""
        def flip_one_lua_row(text: str) -> str:
            updated = text.replace("| `FORMAT` | equal |", "| `FORMAT` | absent |", 1)
            self.assertNotEqual(updated, text)
            return updated.replace("Equal 468, different 0, absent 0.", "Equal 467, different 0, absent 1.", 1)

        self._mutate_file("crates/weavon-lua/MODULES.md", flip_one_lua_row)
        with mock.patch.object(build_site, "ROOT", self.tmp_root), mock.patch.object(build_site, "_ACTIVE_REPO", None):
            latest = build_site.latest_json()
            facts = build_site.facts_json()

        self.assertEqual(latest["summary"]["lua"], {"equal": 467, "total": 468})
        self.assertEqual(facts["values"]["luaEqual"]["value"], 467)
        self.assertEqual(facts["values"]["luaTotal"]["value"], 468)
        _, findings = check_facts.check_repo(self.tmp_root)
        stale_lua = [f for f in findings if f.status == "stale" and f.fact == "lua_names"]
        self.assertTrue(any(f.path == "site/data/latest.json" for f in stale_lua), msg=stale_lua)
        self.assertTrue(any(f.path == "site/data/facts.json" for f in stale_lua), msg=stale_lua)

    def test_lua_inventory_rejects_invalid_state(self) -> None:
        """PR 45 defect 2a: invalid Lua state ('missing') fails parsing and CLI check."""
        self._mutate_file(
            "crates/weavon-lua/MODULES.md",
            lambda text: text.replace("| `FORMAT` | equal |", "| `FORMAT` | missing |", 1),
        )
        with self.assertRaisesRegex(ValueError, "invalid Lua state 'missing'"):
            D.parse_lua_modules(self.tmp_root / "crates/weavon-lua/MODULES.md")

    def test_lua_inventory_parses_extra_spaced_unmatched_row(self) -> None:
        """PR 45 defect 2a: extra-spaced row with unmatched name is parsed, not ignored."""
        self._mutate_file(
            "crates/weavon-lua/MODULES.md",
            lambda text: text.replace(
                "| `FORMAT` | equal |",
                "| `FORMAT` | equal |\n|   `pandoc.unmatched_extra`   |   absent   |",
                1,
            ),
        )
        with self.assertRaisesRegex(ValueError, "disagrees with table rows"):
            D.parse_lua_modules(self.tmp_root / "crates/weavon-lua/MODULES.md")

    def test_lua_inventory_rejects_malformed_and_duplicate_rows(self) -> None:
        """PR 45 defect 2a: malformed row without backticks or duplicate name fails."""
        self._mutate_file(
            "crates/weavon-lua/MODULES.md",
            lambda text: text.replace("| `FORMAT` | equal |", "| FORMAT | equal |", 1),
        )
        with self.assertRaisesRegex(ValueError, "backtick-wrapped"):
            D.parse_lua_modules(self.tmp_root / "crates/weavon-lua/MODULES.md")

    def test_highlight_inventory_rejects_duplicate_names(self) -> None:
        """PR 45 defect 2b: duplicate highlight language keeping length 194 fails."""
        def plant_duplicate(text: str) -> str:
            items = json.loads(text)
            self.assertEqual(len(items), 194)
            items[-1] = items[0]
            return json.dumps(items, indent=2) + "\n"

        self._mutate_file("spec/inventory/highlight-languages.json", plant_duplicate)
        with self.assertRaisesRegex(ValueError, "duplicate entry"):
            D.parse_distinct_json_list(self.tmp_root / "spec/inventory/highlight-languages.json", "highlight-languages")

    def test_server_record_follows_docs_server_and_fails_on_difference(self) -> None:
        """PR 45 defect 3: generator reads docs/SERVER.md and fails when counts drift."""
        self._mutate_file(
            "docs/SERVER.md",
            lambda text: text.replace("67,813 of 67,828", "67,812 of 67,828", 1),
        )
        with self.assertRaisesRegex(ValueError, "server deliberate unit count 16"):
            D.parse_server_record(self.tmp_root / "docs/SERVER.md")

    def test_missing_result_file_fails_facts_check(self) -> None:
        """Deleting any required result file makes load_repo_facts and CLI check fail."""
        target = self.tmp_root / "benchmarks/results/0.3.0-wall-macos-arm64.json"
        saved = target.read_text(encoding="utf-8")
        self.addCleanup(lambda: target.write_text(saved, encoding="utf-8"))
        target.unlink()
        with self.assertRaisesRegex(ValueError, "missing required result file"):
            D.load_repo_facts(self.tmp_root)
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("missing required result file", proc.stderr)

    def test_record_release_assets_script_and_headline_size(self) -> None:
        """Release asset script computes binary sizes and SHA-256; headline sizes match release row."""
        sys.path.insert(0, str(ROOT / "tools/release"))
        import record_release_assets  # noqa: E402

        record_release_assets.validate_record(ROOT / "benchmarks/results/0.3.0-release-assets.json")
        with tempfile.TemporaryDirectory(prefix="weavon-rel-assets-") as td:
            adir = Path(td)
            expected_sizes: dict[str, int] = {}
            expected_shas: dict[str, str] = {}
            for idx, (target, _, bin_name, ext) in enumerate(record_release_assets.TARGET_META):
                payload = b"W" * (1000 + idx * 17)
                expected_sizes[target] = len(payload)
                archive = adir / f"weavon-v9.9.9-{target}{ext}"
                if ext == ".tar.gz":
                    with tarfile.open(archive, "w:gz") as tf:
                        info = tarfile.TarInfo(name=f"weavon-v9.9.9-{target}/{bin_name}")
                        info.size = len(payload)
                        tf.addfile(info, io.BytesIO(payload))
                else:
                    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                        zf.writestr(f"weavon-v9.9.9-{target}/{bin_name}", payload)
                expected_shas[target] = hashlib.sha256(archive.read_bytes()).hexdigest()

            out_json = adir / "out.json"
            self.assertEqual(record_release_assets.main(["--dir", str(adir), "--version", "9.9.9", "--out", str(out_json)]), 0)
            doc = record_release_assets.validate_record(out_json)
            for asset in doc["assets"]:
                self.assertEqual(asset["binaryBytes"], expected_sizes[asset["target"]])
                self.assertEqual(asset["archiveSha256"], expected_shas[asset["target"]])

        release_doc = json.loads((ROOT / "benchmarks/results/0.3.0-release-assets.json").read_text(encoding="utf-8"))
        headline_bytes = next(a["binaryBytes"] for a in release_doc["assets"] if a["target"] == "aarch64-apple-darwin")
        self.assertEqual(headline_bytes, 8979200)
        self.assertIn("8.98 MB", (ROOT / "README.md").read_text(encoding="utf-8").splitlines()[10])
        self.assertIn("8.98 MB", (ROOT / "site/assets/og-card.svg").read_text(encoding="utf-8"))
        self.assertIn("8.98 MB", (ROOT / "site/manifest.webmanifest").read_text(encoding="utf-8"))

    # -------------------------------------------------------------------------
    # Point 5: Release-gate unrecorded check & bench/result-files schema v2
    # -------------------------------------------------------------------------

    def test_point5_release_gate_rejects_unrecorded_and_accepts_bench_suite_v2(self) -> None:
        """Point 5: release gate fails on unrecorded result files, CI does not, and site_data accepts bench/result-files schema v2."""
        release_yml = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        ci_yml = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        self.assertIn("build_site.py --check --require-recorded", release_yml)
        self.assertNotIn("--require-recorded", ci_yml)

        proc = self._run_cli("--check-facts", "--require-recorded", "--root", str(self.tmp_root))
        self.assertNotEqual(proc.returncode, 0, msg=proc.stdout + proc.stderr)
        self.assertIn("unrecorded run, replace", proc.stderr)
        for key in ("wall", "wasm", "conformance_summary", "server_summary"):
            self.assertIn(key, proc.stderr)

        dummy_sha = "a" * 64
        v2_doc = {
            "schema_version": 2,
            "kind": "weavon-benchmark-result",
            "measured_utc": "2026-12-08T12:00:00Z",
            "platform_id": "macos-arm64",
            "weavon": {
                "version": "0.3.0",
                "commit": "1234567890abcdef",
                "short_commit": "1234567",
                "dirty": False,
                "profile": "dist",
                "binary_bytes": 8950000,
                "binary_sha256": dummy_sha,
                "shared_libs": ["/usr/lib/libSystem.B.dylib"],
            },
            "machine": {"cpu": "Apple M1"},
            "tools": {"pandoc": {"version": "3.14", "binary_bytes": 196964448}},
            "settings": {
                "suites": ["cold-start", "conversion", "release-assets", "wasm"],
                "conversion_runs": 10,
                "conversion_warmup": 2,
                "command": "python3 tools/bench/suite.py --suites cold-start,conversion,release-assets,wasm",
            },
            "workloads": [
                {
                    "id": "cold-start",
                    "suite": "cold-start",
                    "label": "Cold start (--version)",
                    "tools": {
                        "weavon": {"median_ms": 4.90, "peak_memory_mib": 2.7},
                        "pandoc": {"median_ms": 34.10, "peak_memory_mib": 36.5},
                    },
                },
                {
                    "id": "md-html",
                    "suite": "conversion",
                    "label": "Markdown to HTML",
                    "tools": {
                        "weavon": {"median_ms": 22.50, "peak_memory_mib": 9.8},
                        "pandoc": {"median_ms": 620.0, "peak_memory_mib": 140.0},
                    },
                },
                {
                    "id": "wasm-instantiate",
                    "suite": "wasm",
                    "label": "WASM compile and instantiate",
                    "tools": {"weavon-wasm-dist": {"median_ms": 14.2}, "weavon-wasm-dist-wasm": {"median_ms": 16.5}},
                },
                {
                    "id": "wasm-md-html",
                    "suite": "wasm",
                    "label": "WASM Markdown to HTML (122 KB)",
                    "tools": {"weavon-wasm-dist": {"median_ms": 9.5}, "weavon-wasm-dist-wasm": {"median_ms": 12.1}},
                },
                {
                    "id": "wasm-cm-html",
                    "suite": "wasm",
                    "label": "WASM CommonMark to HTML (122 KB)",
                    "tools": {"weavon-wasm-dist": {"median_ms": 4.8}, "weavon-wasm-dist-wasm": {"median_ms": 6.2}},
                },
            ],
            "wasm_bundles": [
                {"id": "core-dist", "label": "Core (dist)", "profile": "dist", "features": ["core-bundle"], "raw_bytes": 5000000, "gzip_bytes": 1900000, "sha256": dummy_sha},
                {"id": "pdf-dist-wasm", "label": "PDF (dist-wasm)", "profile": "dist-wasm", "features": ["core-bundle", "pdf"], "raw_bytes": 6200000, "gzip_bytes": 2500000, "sha256": dummy_sha},
            ],
            "release_assets": {
                "tag": "v0.3.0",
                "repo": "weavon/weavon",
                "source": "local-dir",
                "checksums_sha256": dummy_sha,
                "targets": [
                    {
                        "platform": "macOS ARM64",
                        "target": "aarch64-apple-darwin",
                        "archive_name": "weavon-v0.3.0-aarch64-apple-darwin.tar.gz",
                        "archive_ext": ".tar.gz",
                        "archive_bytes": 5990000,
                        "archive_sha256": dummy_sha,
                        "binary_name": "weavon",
                        "binary_bytes": 8950000,
                        "binary_sha256": dummy_sha,
                    }
                ],
            },
        }
        self._mutate_file("benchmarks/results/0.3.0-macos-arm64.json", lambda _: json.dumps(v2_doc, indent=2) + "\n")
        for rel in ("spec/conformance-summary.json", "spec/server-summary.json"):
            self._mutate_file(
                rel,
                lambda text: json.dumps({**json.loads(text), "measured_by": "weavon-harness recorded run 2026-12-08"}, indent=2) + "\n",
            )

        loaded = D.load_repo_facts(self.tmp_root)
        self.assertEqual(loaded["wallRows"][0][1], 22.50)
        self.assertEqual(loaded["coldStart"]["weavonMs"], 4.90)
        self.assertEqual(loaded["wasmSpeed"]["mdMs"], 9.5)
        self.assertEqual(loaded["headlineBinaryBytes"], 8950000)
        self.assertEqual(D.unrecorded_result_sources(loaded), [])

    # -------------------------------------------------------------------------
    # Point 6: Live site verifier covers all site/ files
    # -------------------------------------------------------------------------

    def test_point6_live_site_verifier_checks_all_site_files(self) -> None:
        """Point 6: verify_live_site.py hashes every file in site/ with bounded parallelism and reports each differing path."""
        import verify_live_site  # noqa: E402

        pages = (ROOT / ".github/workflows/pages.yml").read_text(encoding="utf-8")
        self.assertIn("tools/site/verify_live_site.py", pages)
        self.assertIn("https://weavon.org", pages)
        self.assertLess(pages.index("actions/deploy-pages"), pages.index("verify_live_site.py"))

        real_site_files = verify_live_site.list_site_files(ROOT / "site")
        self.assertGreater(len(real_site_files), 50)
        self.assertIn("benchmarks.html", real_site_files)
        self.assertIn("install.html", real_site_files)
        self.assertIn("assets/og-card.svg", real_site_files)

        with tempfile.TemporaryDirectory(prefix="weavon-live-test-") as td:
            served = Path(td) / "served"
            built = Path(td) / "built"
            sample_files = (
                ("llms.txt", "Weavon 0.3.0 8.98 MB\n"),
                ("index.html", "<!doctype html><title>Weavon</title>\n"),
                ("data/latest.json", '{"weavonVersion":"0.3.0"}\n'),
                ("benchmarks.html", "<!doctype html><p>23.07 ms</p>\n"),
                ("install.html", "<!doctype html><p>8.98 MB</p>\n"),
                ("assets/og-card.svg", "<svg><text>8.98 MB</text></svg>\n"),
            )
            for rel, body in sample_files:
                for base in (served, built):
                    p = base / rel
                    p.parent.mkdir(parents=True, exist_ok=True)
                    p.write_text(body, encoding="utf-8")

            class QuietHandler(http.server.SimpleHTTPRequestHandler):
                def log_message(self, format: str, *args: object) -> None:
                    return

            handler = functools.partial(QuietHandler, directory=str(served))
            server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
            port = server.server_address[1]
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                base_url = f"http://127.0.0.1:{port}"
                buf = io.StringIO()
                with contextlib.redirect_stdout(buf):
                    rc = verify_live_site.main(
                        ["--base-url", base_url, "--site-dir", str(built), "--concurrency", "4", "--attempts", "1", "--delay", "0"]
                    )
                self.assertEqual(rc, 0)
                self.assertIn("6 files match", buf.getvalue())

                (served / "benchmarks.html").write_text("<!doctype html><p>stale 24.90 ms</p>\n", encoding="utf-8")
                (served / "assets/og-card.svg").write_text("<svg><text>stale 9.00 MB</text></svg>\n", encoding="utf-8")
                err = io.StringIO()
                with contextlib.redirect_stderr(err):
                    rc = verify_live_site.main(
                        ["--base-url", base_url, "--site-dir", str(built), "--concurrency", "4", "--attempts", "1", "--delay", "0"]
                    )
                self.assertEqual(rc, 1)
                self.assertIn("benchmarks.html", err.getvalue())
                self.assertIn("assets/og-card.svg", err.getvalue())
                self.assertNotIn("llms.txt", err.getvalue())
            finally:
                server.shutdown()
                server.server_close()

    def test_ci_pages_and_gate_wire_site_and_facts_checks(self) -> None:
        """PR 45 defect 4: PR CI, Pages trigger paths, and gate.sh cover generator inputs and outputs."""
        gate = (ROOT / "scripts/gate.sh").read_text(encoding="utf-8")
        self.assertIn("python3 -B tools/site/build_site.py --check", gate)

        ci = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        self.assertIn("pull_request:", ci)
        self.assertIn("python3 -B tools/site/build_site.py --check", ci)
        self.assertIn("python3 -B -m unittest tools/measure/test_facts.py", ci)
        self.assertIn("python3 -B -m unittest tools/measure/test_site_seo.py", ci)

        pages = (ROOT / ".github/workflows/pages.yml").read_text(encoding="utf-8")
        for required_path in (
            "site/**",
            "tools/site/**",
            "crates/weavon-lua/MODULES.md",
            "spec/inventory/**",
            "spec/facts-allowlist.json",
            "docs/SERVER.md",
            "Cargo.toml",
            "tools/measure/test_facts.py",
        ):
            self.assertIn(required_path, pages)


if __name__ == "__main__":
    unittest.main()
