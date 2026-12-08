"""Unit tests for single-source facts checking, inventory validation, and CI wiring.

Run from the repository root:

    python3 -B -m unittest tools/measure/test_facts.py -v
"""

from __future__ import annotations

import json
import shutil
import subprocess
import sys
import tempfile
import unittest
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
    """Builds a minimal self-contained repo copy for fast planted-fault tests."""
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
        ".github/workflows/release.yml",
        ".github/workflows/ci.yml",
        ".github/workflows/pages.yml",
        ".github/workflows/docker.yml",
        "site/install.html",
        "site/faster-pandoc.html",
        "site/dashboard.html",
        "site/benchmarks.html",
        "site/feed.xml",
        "site/manifest.webmanifest",
        "site/assets/og-card.svg",
        "site/data/facts.json",
        "site/data/latest.json",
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
    for rel in static_files:
        _copy_file(ROOT, dst_root, rel)

    for rs in (ROOT / "crates/weavon-highlight/clean_defs").glob("*.rs"):
        if not rs.name.startswith("._"):
            _copy_file(ROOT, dst_root, rs.relative_to(ROOT).as_posix())

    for member in repo["workspaceMembers"]:
        _copy_file(ROOT, dst_root, f"crates/{member}/Cargo.toml")

    for unsafe_crate in repo["cratesUnsafeBoundary"]:
        src_dir = ROOT / "crates" / unsafe_crate / "src"
        for rs in src_dir.rglob("*.rs"):
            if rs.name.startswith("._"):
                continue
            text = rs.read_text(encoding="utf-8", errors="ignore")
            if "allow(unsafe_code)" in text or "deny(unsafe_code)" in text:
                _copy_file(ROOT, dst_root, rs.relative_to(ROOT).as_posix())
                break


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

    def test_clean_repo_passes_build_site_check(self) -> None:
        proc = self._run_cli("--check")
        self.assertEqual(proc.returncode, 0, msg=f"stdout:\n{proc.stdout}\nstderr:\n{proc.stderr}")

    def test_list_facts_reports_zero_stale_on_clean_repo(self) -> None:
        proc = self._run_cli("--list-facts")
        self.assertEqual(proc.returncode, 0, msg=proc.stderr)
        fact_lines = [line for line in proc.stdout.splitlines() if line.startswith("fact ")]
        self.assertGreaterEqual(len(fact_lines), 18)
        for line in fact_lines:
            self.assertIn("stale=0", line, msg=f"unexpected stale entry: {line}")
        self.assertIn("stale=0", proc.stdout.splitlines()[-1])

    def test_minimal_temp_copy_passes_clean(self) -> None:
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 0, msg=proc.stderr)

    def test_planted_stale_value_in_site_page_fails(self) -> None:
        self._mutate_file(
            "site/install.html",
            lambda text: text + "\n<p>Current release targets Pandoc 3.13 across 50 crates.</p>\n",
        )
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("site/install.html:", proc.stderr)
        self.assertIn("'3.13'", proc.stderr)
        self.assertIn("'50'", proc.stderr)
        self.assertIn("spec/inventory/oracle.json", proc.stderr)
        self.assertIn("Cargo.toml", proc.stderr)

    def test_planted_stale_value_in_unregistered_site_page_fails(self) -> None:
        self._mutate_file(
            "site/unregistered-guide.html",
            lambda _: (
                "<!doctype html><html><body>\n"
                "<p>Weavon 0.2.0 converts documents with 50 workspace crates.</p>\n"
                "</body></html>\n"
            ),
        )
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("site/unregistered-guide.html:2:", proc.stderr)
        self.assertIn("'0.2.0'", proc.stderr)
        self.assertIn("'50'", proc.stderr)

    def test_planted_stale_value_outside_site_fails(self) -> None:
        self._mutate_file(
            "bindings/python/pyproject.toml",
            lambda text: text.replace('version = "0.3.0"', 'version = "0.2.0"', 1),
        )
        self._mutate_file(
            "packaging/scoop/weavon.json",
            lambda text: text.replace('"version": "0.3.0"', '"version": "0.2.0"', 1),
        )
        self._mutate_file(
            "docs/INTEGRATIONS.md",
            lambda text: text + "\nDownload weavon-v0.2.0-x86_64-unknown-linux-gnu.tar.gz.\n",
        )
        self._mutate_file(
            "README.md",
            lambda text: text + "\nWeavon supports Pandoc 3.13 out of the box.\n",
        )
        _, findings = check_facts.check_repo(self.tmp_root)
        stale = [f for f in findings if f.status == "stale"]
        stale_paths = {f.path for f in stale}
        self.assertIn("bindings/python/pyproject.toml", stale_paths)
        self.assertIn("packaging/scoop/weavon.json", stale_paths)
        self.assertIn("docs/INTEGRATIONS.md", stale_paths)
        self.assertIn("README.md", stale_paths)
        for item in stale:
            self.assertGreater(item.line, 0)
            self.assertTrue(item.source)

    def test_planted_variant_wording_fails(self) -> None:
        self._mutate_file(
            "docs/INTEGRATIONS.md",
            lambda text: text
            + "\nWeavon is organized into sixty-two Rust crates.\n"
            + "Weavon compiles fifty-one crates with zero runtime dependencies.\n"
            + "Prebuilt archives ship for five release targets.\n",
        )
        _, findings = check_facts.check_repo(self.tmp_root)
        stale = [f for f in findings if f.status == "stale" and f.path == "docs/INTEGRATIONS.md"]
        found_values = [f.found for f in stale]
        self.assertIn("sixty-two", found_values)
        self.assertIn("fifty-one", found_values)
        self.assertIn("five", found_values)

    def test_lua_single_count_in_latest_and_facts_json(self) -> None:
        """PR 45 defect 1: latest.json and facts.json must share one validated Lua count."""
        def flip_one_lua_row(text: str) -> str:
            updated = text.replace("| `FORMAT` | equal |", "| `FORMAT` | absent |", 1)
            self.assertNotEqual(updated, text)
            updated = updated.replace(
                "Equal 468, different 0, absent 0.",
                "Equal 467, different 0, absent 1.",
                1,
            )
            return updated

        self._mutate_file("crates/weavon-lua/MODULES.md", flip_one_lua_row)

        with mock.patch.object(build_site, "ROOT", self.tmp_root), mock.patch.object(build_site, "_ACTIVE_REPO", None):
            latest = build_site.latest_json()
            facts = build_site.facts_json()

        self.assertEqual(latest["summary"]["lua"], {"equal": 467, "total": 468})
        self.assertEqual(facts["values"]["luaEqual"]["value"], 467)
        self.assertEqual(facts["values"]["luaTotal"]["value"], 468)
        lua_claims = [entry["claim"] for entry in facts["facts"] if entry["source"] == "crates/weavon-lua/MODULES.md"]
        self.assertEqual(lua_claims, ["467 of 468 Pandoc Lua API names match."])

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
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("invalid Lua state 'missing'", proc.stderr)

    def test_lua_inventory_parses_extra_spaced_unmatched_row(self) -> None:
        """PR 45 defect 2a: valid Markdown row with extra spaces and unmatched name is parsed, not ignored."""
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
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("disagrees with table rows", proc.stderr)

    def test_lua_inventory_rejects_malformed_row(self) -> None:
        """PR 45 defect 2a: malformed row without backticks fails parsing."""
        self._mutate_file(
            "crates/weavon-lua/MODULES.md",
            lambda text: text.replace("| `FORMAT` | equal |", "| FORMAT | equal |", 1),
        )
        with self.assertRaisesRegex(ValueError, "backtick-wrapped"):
            D.parse_lua_modules(self.tmp_root / "crates/weavon-lua/MODULES.md")

    def test_lua_inventory_rejects_duplicate_name(self) -> None:
        """PR 45 defect 2a: duplicate Lua name fails parsing."""
        self._mutate_file(
            "crates/weavon-lua/MODULES.md",
            lambda text: text.replace(
                "| `FORMAT` | equal |",
                "| `FORMAT` | equal |\n| `FORMAT` | equal |",
                1,
            ),
        )
        with self.assertRaisesRegex(ValueError, "duplicate Lua API name"):
            D.parse_lua_modules(self.tmp_root / "crates/weavon-lua/MODULES.md")

    def test_highlight_inventory_rejects_duplicate_names(self) -> None:
        """PR 45 defect 2b: duplicate highlight language keeping length 194 must fail."""
        def plant_duplicate(text: str) -> str:
            items = json.loads(text)
            self.assertEqual(len(items), 194)
            items[-1] = items[0]
            return json.dumps(items, indent=2) + "\n"

        self._mutate_file("spec/inventory/highlight-languages.json", plant_duplicate)
        with self.assertRaisesRegex(ValueError, "duplicate entry"):
            D.parse_distinct_json_list(self.tmp_root / "spec/inventory/highlight-languages.json", "highlight-languages")
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("duplicate entry", proc.stderr)

    def test_server_record_follows_docs_server_and_fails_on_difference(self) -> None:
        """PR 45 defect 3: generator reads docs/SERVER.md and fails when counts drift."""
        self._mutate_file(
            "docs/SERVER.md",
            lambda text: text.replace("67,813 of 67,828", "67,812 of 67,828", 1),
        )
        with self.assertRaisesRegex(ValueError, "server deliberate unit count 16"):
            D.parse_server_record(self.tmp_root / "docs/SERVER.md")
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("SERVER.md", proc.stderr)

        # When docs/SERVER.md and spec/server-summary.json agree on 67,812 (16 deliberate),
        # both latest_json() and facts_json() publish 67,812 from that one source.
        self._mutate_file(
            "docs/SERVER.md",
            lambda text: text.replace("the other 15 units", "the other 16 units", 1),
        )

        def expand_server_summary(text: str) -> str:
            doc = json.loads(text)
            doc["matrixEqual"] = 67812
            doc["deliberate"] = 16
            doc["deliberateGroups"].append({"id": "I-TEST-01", "units": 1, "reason": "Synthetic test delta."})
            return json.dumps(doc, indent=2) + "\n"

        self._mutate_file("spec/server-summary.json", expand_server_summary)
        with (
            mock.patch.object(build_site, "ROOT", self.tmp_root),
            mock.patch.object(build_site, "_ACTIVE_REPO", None),
        ):
            latest = build_site.latest_json()
            facts = build_site.facts_json()

        self.assertEqual(latest["summary"]["server"]["matrixEqual"], 67812)
        self.assertEqual(facts["values"]["serverMatrixEqual"]["value"], 67812)
        srv_claims = [entry["claim"] for entry in facts["facts"] if entry["source"] == "docs/SERVER.md"]
        self.assertTrue(any("67,812 of 67,828" in claim for claim in srv_claims), msg=srv_claims)

    def test_missing_result_file_fails_facts_check(self) -> None:
        """Item 6: deleting any required result file makes load_repo_facts and CLI check fail."""
        target = self.tmp_root / "benchmarks/results/0.3.0-wall-macos-arm64.json"
        saved = target.read_text(encoding="utf-8")
        self.addCleanup(lambda: target.write_text(saved, encoding="utf-8"))
        target.unlink()
        with self.assertRaisesRegex(ValueError, "missing required result file"):
            D.load_repo_facts(self.tmp_root)
        proc = self._run_cli("--check-facts", "--root", str(self.tmp_root))
        self.assertEqual(proc.returncode, 1)
        self.assertIn("missing required result file", proc.stderr)

    def test_list_facts_prints_unrecorded_run_state(self) -> None:
        """Item 6: --list-facts must visibly print 'unrecorded run, replace' for unrecorded facts."""
        proc = self._run_cli("--list-facts")
        self.assertEqual(proc.returncode, 0, msg=proc.stderr)
        self.assertIn('measured_by="unrecorded run, replace"', proc.stdout)
        self.assertIn("UNRECORDED_RUN_FACTS (unrecorded run, replace):", proc.stdout)

    def test_record_release_assets_script_and_headline_size(self) -> None:
        """Item 5: release asset script computes binary sizes and SHA-256; headline sizes match release row."""
        import hashlib
        import io
        import tarfile
        import zipfile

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
            rc = record_release_assets.main(["--dir", str(adir), "--version", "9.9.9", "--out", str(out_json)])
            self.assertEqual(rc, 0)
            doc = record_release_assets.validate_record(out_json)
            self.assertEqual(doc["version"], "9.9.9")
            for asset in doc["assets"]:
                self.assertEqual(asset["binaryBytes"], expected_sizes[asset["target"]])
                self.assertEqual(asset["archiveSha256"], expected_shas[asset["target"]])

        # Headline binary size across README, og-card, manifest, and facts.json comes from the release row.
        release_doc = json.loads((ROOT / "benchmarks/results/0.3.0-release-assets.json").read_text(encoding="utf-8"))
        headline_bytes = next(a["binaryBytes"] for a in release_doc["assets"] if a["target"] == "aarch64-apple-darwin")
        headline_mb = f"{headline_bytes / 1e6:.2f} MB"
        self.assertEqual(headline_bytes, 8979200)
        self.assertEqual(headline_mb, "8.98 MB")
        self.assertIn(headline_mb, (ROOT / "README.md").read_text(encoding="utf-8").splitlines()[10])
        self.assertIn(headline_mb, (ROOT / "site/assets/og-card.svg").read_text(encoding="utf-8"))
        self.assertIn(headline_mb, (ROOT / "site/manifest.webmanifest").read_text(encoding="utf-8"))
        facts_doc = json.loads((ROOT / "site/data/facts.json").read_text(encoding="utf-8"))
        self.assertEqual(facts_doc["values"]["binaryBytes"]["value"], headline_bytes)

    def test_item2_normalized_patterns_and_all_required_planted_values_fail(self) -> None:
        """Item 2: all 17 verifier planted patterns (separators, units, HTML, tables, Rust doc comments, site files) must fail."""
        doc_cases = [
            ("space_sep", "docs/INTEGRATIONS.md", "Weavon passes 66 073 conformance units.", "conformance_units"),
            ("dot_sep", "docs/INTEGRATIONS.md", "Weavon passes 66.073 conformance units.", "conformance_units"),
            ("no_sep", "docs/INTEGRATIONS.md", "Weavon passes 66073 conformance units.", "conformance_units"),
            ("mib_unit", "docs/INTEGRATIONS.md", "The stripped macOS ARM64 binary is 8.83 MiB.", "binary_size"),
            ("bytes_unit", "docs/INTEGRATIONS.md", "The macOS ARM64 binary is 9,256,784 bytes.", "binary_size"),
            ("about_mb", "docs/INTEGRATIONS.md", "Weavon ships in about 9.3 MB.", "binary_size"),
            ("html_tags", "site/dashboard.html", "<p>Weavon supports <b>55</b> formats.</p>", "format_counts"),
            ("table_cell", "docs/INTEGRATIONS.md", "| Input formats | 55 |", "format_counts"),
            ("rust_doc_comment", "crates/weavon/src/lib.rs", "//! Compatible with Pandoc 3.13.", "pandoc_version"),
            ("int_speed_span", "docs/INTEGRATIONS.md", "Weavon runs 22x to 110x faster than Pandoc.", "speed_vs_pandoc"),
            ("hl_languages", "docs/INTEGRATIONS.md", "Weavon highlights 190 languages.", "highlight_languages"),
            ("lua_pair", "docs/INTEGRATIONS.md", "Weavon matches 460 of 468.", "lua_names"),
            ("wrong_rel_date_prose", "docs/INTEGRATIONS.md", "Weavon v0.3.0 (released 2026-12-01).", "release_date"),
        ]
        for label, rel, planted, expected_fact in doc_cases:
            with self.subTest(case=label):
                path = self.tmp_root / rel
                original = path.read_text(encoding="utf-8")
                try:
                    path.write_text(original + "\n" + planted + "\n", encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == rel and f.fact == expected_fact]
                    self.assertTrue(stale, msg=f"{label}: expected stale {expected_fact} in {rel}; got {[f for f in findings if f.status == 'stale']}")
                finally:
                    path.write_text(original, encoding="utf-8")

        # Targeted in-place mutations required by Item 2
        inplace_cases = [
            ("og_card_76_out", "site/assets/og-card.svg", "77 out", "76 out", "format_counts"),
            ("readme_lua_277", "README.md", "468 of 468 equal", "460 of 468 equal", "lua_names"),
            ("readme_hl_453", "README.md", "194 languages", "190 languages", "highlight_languages"),
            ("manifest_926_mb", "site/manifest.webmanifest", "8.98 MB binary", "9.26 MB binary", "binary_size"),
            ("feed_wrong_date", "site/feed.xml", "2026-12-07T", "2026-12-01T", "release_date"),
        ]
        for label, rel, old, new, expected_fact in inplace_cases:
            with self.subTest(case=label):
                path = self.tmp_root / rel
                original = path.read_text(encoding="utf-8")
                self.assertIn(old, original, msg=f"{label}: {old!r} not in {rel}")
                try:
                    path.write_text(original.replace(old, new, 1), encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == rel and f.fact == expected_fact]
                    self.assertTrue(stale, msg=f"{label}: expected stale {expected_fact} in {rel}; got {[f for f in findings if f.status == 'stale']}")
                finally:
                    path.write_text(original, encoding="utf-8")

    def test_item3_changing_only_wall_rows_rebuild_site_fails_readme_and_docs(self) -> None:
        """Item 3 proof: changing only WALL_ROWS and rebuilding site/ fails on README.md and docs/BENCHMARKS.md."""
        def mutate_wall(text: str) -> str:
            doc = json.loads(text)
            for row in doc["wallRows"]:
                if row["slug"] == "md-html":
                    row["weavonMs"] = 19.50
                if row["slug"] == "json-latex-plain":
                    row["weavonRssMiB"] = 7.9
            return json.dumps(doc, indent=2) + "\n"

        self._mutate_file("benchmarks/results/0.3.0-wall-macos-arm64.json", mutate_wall)
        # Rebuild site JSON data files in tmp_root from the mutated WALL_ROWS, then run check_repo.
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
        readme_facts = {f.fact for f in stale if f.path == "README.md"}
        self.assertIn("wall_workloads", readme_facts, msg=stale)
        self.assertIn("v02_vs_v03_speed", readme_facts, msg=stale)

    def test_item3_benchmark_times_v02_delta_rss_wasm_and_release_dates_fail(self) -> None:
        """Item 3: planted stale benchmark times, v0.2 speedup, KB delta, RSS, WASM size/speed, and release dates must fail."""
        cases = [
            ("md_v03_time", "docs/INTEGRATIONS.md", "Markdown to HTML drops from 62.61 ms to 25.00 ms.", "wall_workloads"),
            ("md_v02_time", "docs/INTEGRATIONS.md", "Markdown to HTML drops from 60.00 ms to 23.07 ms.", "wall_workloads"),
            ("v02_speedup", "docs/INTEGRATIONS.md", "Weavon v0.3.0 is up to 2.50x faster than v0.2.", "v02_vs_v03_speed"),
            ("kb_delta_261", "docs/INTEGRATIONS.md", "The shipped macOS ARM64 binary is 261 KB smaller than v0.2.", "binary_delta"),
            ("workload_rss", "docs/INTEGRATIONS.md", "json-latex-plain uses 9.9 MiB peak RSS.", "wall_workloads"),
            ("wasm_size_mib", "docs/INTEGRATIONS.md", "The WebAssembly bundle with PDF is 2.99 MiB gzipped.", "wasm_sizes"),
            ("wasm_speed_ms", "docs/INTEGRATIONS.md", "The WebAssembly npm package converts 100 KB Markdown in 14.50 ms.", "wasm_speed"),
            ("old_release_date", "docs/INTEGRATIONS.md", "Weavon v0.2.0 (released 2026-12-01).", "release_date"),
        ]
        for label, rel, planted, expected_fact in cases:
            with self.subTest(case=label):
                path = self.tmp_root / rel
                original = path.read_text(encoding="utf-8")
                try:
                    path.write_text(original + "\n" + planted + "\n", encoding="utf-8")
                    _, findings = check_facts.check_repo(self.tmp_root)
                    stale = [f for f in findings if f.status == "stale" and f.path == rel and f.fact == expected_fact]
                    self.assertTrue(stale, msg=f"{label}: expected stale {expected_fact}; got {[f for f in findings if f.status == 'stale']}")
                finally:
                    path.write_text(original, encoding="utf-8")

        # Historical release date in site/feed.xml (#release-0.2.0) must also match CHANGELOG.md (2026-12-04).
        feed_path = self.tmp_root / "site/feed.xml"
        orig_feed = feed_path.read_text(encoding="utf-8")
        try:
            feed_path.write_text(orig_feed.replace("<updated>2026-12-04T00:00:00Z</updated>", "<updated>2026-12-01T00:00:00Z</updated>", 1), encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            stale = [f for f in findings if f.status == "stale" and f.path == "site/feed.xml" and f.fact == "release_date"]
            self.assertTrue(stale, msg=stale)
        finally:
            feed_path.write_text(orig_feed, encoding="utf-8")

    def test_item4_block_history_rejects_current_claims_in_formerly_exempt_places(self) -> None:
        """Item 4: current claims planted on benchmarks.html:125, ISSUES.md, CONTRIBUTING.md after 'alias:', ADR.md, and tools/ must fail."""
        claim = "Weavon 0.2.0 is the current release, compatible with Pandoc 3.13."

        # 1. Appended to line 125 of site/benchmarks.html (outside the compare-chart history block)
        bench_path = self.tmp_root / "site/benchmarks.html"
        orig_bench = bench_path.read_text(encoding="utf-8")
        try:
            blines = orig_bench.splitlines()
            self.assertIn("<!-- facts:history-end -->", blines[124])
            blines[124] = blines[124] + f" <p>{claim}</p>"
            bench_path.write_text("\n".join(blines) + "\n", encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            stale = [f for f in findings if f.status == "stale" and f.path == "site/benchmarks.html" and f.line == 125]
            facts_hit = {f.fact for f in stale}
            self.assertIn("weavon_version", facts_hit, msg=stale)
            self.assertIn("pandoc_version", facts_hit, msg=stale)
        finally:
            bench_path.write_text(orig_bench, encoding="utf-8")

        # 2. docs/ISSUES.md (open section, outside ## Closed rows)
        issues_path = self.tmp_root / "docs/ISSUES.md"
        orig_issues = issues_path.read_text(encoding="utf-8")
        try:
            issues_path.write_text(
                orig_issues.replace("## Open divergences", f"## Open divergences\n\n{claim}", 1),
                encoding="utf-8",
            )
            _, findings = check_facts.check_repo(self.tmp_root)
            stale = [f for f in findings if f.status == "stale" and f.path == "docs/ISSUES.md"]
            facts_hit = {f.fact for f in stale}
            self.assertIn("weavon_version", facts_hit, msg=stale)
            self.assertIn("pandoc_version", facts_hit, msg=stale)
        finally:
            issues_path.write_text(orig_issues, encoding="utf-8")

        # 3. docs/CONTRIBUTING.md after "Use the alias:" (word 'alias' must not exempt a line)
        contrib_path = self.tmp_root / "docs/CONTRIBUTING.md"
        orig_contrib = contrib_path.read_text(encoding="utf-8")
        try:
            contrib_path.write_text(orig_contrib + f"\nUse the alias: {claim}\n", encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            stale = [f for f in findings if f.status == "stale" and f.path == "docs/CONTRIBUTING.md"]
            facts_hit = {f.fact for f in stale}
            self.assertIn("weavon_version", facts_hit, msg=stale)
            self.assertIn("pandoc_version", facts_hit, msg=stale)
        finally:
            contrib_path.write_text(orig_contrib, encoding="utf-8")

        # 4. A file in tools/ (tools/* is no longer exempt as a whole)
        tool_path = self.tmp_root / "tools/bench/corpus_throughput.py"
        orig_tool = tool_path.read_text(encoding="utf-8")
        try:
            tool_path.write_text(orig_tool + f"\n# {claim}\n", encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            stale = [f for f in findings if f.status == "stale" and f.path == "tools/bench/corpus_throughput.py"]
            facts_hit = {f.fact for f in stale}
            self.assertIn("weavon_version", facts_hit, msg=stale)
            self.assertIn("pandoc_version", facts_hit, msg=stale)
        finally:
            tool_path.write_text(orig_tool, encoding="utf-8")

        # 5. docs/ADR.md under ADR 37 (no longer whole-file exempt)
        adr_path = self.tmp_root / "docs/ADR.md"
        orig_adr = adr_path.read_text(encoding="utf-8")
        try:
            adr_path.write_text(orig_adr + f"\n{claim}\n", encoding="utf-8")
            _, findings = check_facts.check_repo(self.tmp_root)
            stale = [f for f in findings if f.status == "stale" and f.path == "docs/ADR.md"]
            facts_hit = {f.fact for f in stale}
            self.assertIn("weavon_version", facts_hit, msg=stale)
            self.assertIn("pandoc_version", facts_hit, msg=stale)
        finally:
            adr_path.write_text(orig_adr, encoding="utf-8")

    def test_item7_live_site_verifier_and_pages_deploy_step(self) -> None:
        """Point 6: verify_live_site.py hashes every file in site/ with bounded parallelism and reports each differing path."""
        import contextlib
        import functools
        import http.server
        import io
        import threading

        import verify_live_site  # noqa: E402

        pages = (ROOT / ".github/workflows/pages.yml").read_text(encoding="utf-8")
        self.assertIn("tools/site/verify_live_site.py", pages)
        self.assertIn("https://weavon.org", pages)
        self.assertLess(pages.index("actions/deploy-pages"), pages.index("verify_live_site.py"))

        # Must discover all tracked files in the real site/ directory (not only 3 hardcoded paths).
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

                # Stale page that is NOT one of the original 3 files (benchmarks.html + assets/og-card.svg).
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
            "docs/SERVER.md",
            "Cargo.toml",
            "tools/measure/test_facts.py",
        ):
            self.assertIn(required_path, pages)

    def test_point5_release_gate_rejects_unrecorded_and_accepts_bench_suite_v2(self) -> None:
        """Point 5: release gate fails on unrecorded result files, CI does not, and site_data accepts bench/result-files schema v2."""
        release_yml = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        ci_yml = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        self.assertIn("build_site.py --check --require-recorded", release_yml)
        self.assertNotIn("--require-recorded", ci_yml)

        # Current repo still has 4 unrecorded result files -> --require-recorded must fail.
        proc = subprocess.run(
            [sys.executable, "-B", str(ROOT / "tools/site/build_site.py"), "--check-facts", "--require-recorded", "--root", str(self.tmp_root)],
            capture_output=True,
            text=True,
        )
        self.assertNotEqual(proc.returncode, 0, msg=proc.stdout + proc.stderr)
        self.assertIn("unrecorded run, replace", proc.stderr)
        for key in ("wall", "wasm", "conformance_summary", "server_summary"):
            self.assertIn(key, proc.stderr)

        # Build a synthetic schema_version=2 file matching origin/bench/result-files:tools/bench/suite.py.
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
                    "tools": {
                        "weavon-wasm-dist": {"median_ms": 14.2},
                        "weavon-wasm-dist-wasm": {"median_ms": 16.5},
                    },
                },
                {
                    "id": "wasm-md-html",
                    "suite": "wasm",
                    "label": "WASM Markdown to HTML (122 KB)",
                    "tools": {
                        "weavon-wasm-dist": {"median_ms": 9.5},
                        "weavon-wasm-dist-wasm": {"median_ms": 12.1},
                    },
                },
                {
                    "id": "wasm-cm-html",
                    "suite": "wasm",
                    "label": "WASM CommonMark to HTML (122 KB)",
                    "tools": {
                        "weavon-wasm-dist": {"median_ms": 4.8},
                        "weavon-wasm-dist-wasm": {"median_ms": 6.2},
                    },
                },
            ],
            "wasm_bundles": [
                {
                    "id": "core-dist",
                    "label": "Core (Markdown and HTML, dist)",
                    "profile": "dist",
                    "features": ["core-bundle"],
                    "raw_bytes": 5000000,
                    "gzip_bytes": 1900000,
                    "sha256": dummy_sha,
                },
                {
                    "id": "pdf-dist-wasm",
                    "label": "Core plus PDF (dist-wasm, --features pdf)",
                    "profile": "dist-wasm",
                    "features": ["core-bundle", "pdf"],
                    "raw_bytes": 6200000,
                    "gzip_bytes": 2500000,
                    "sha256": dummy_sha,
                },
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
        (self.tmp_root / "benchmarks/results/0.3.0-macos-arm64.json").write_text(
            json.dumps(v2_doc, indent=2) + "\n", encoding="utf-8"
        )
        # Also mark conformance and server summaries as recorded in tmp_root.
        for rel in ("spec/conformance-summary.json", "spec/server-summary.json"):
            p = self.tmp_root / rel
            d = json.loads(p.read_text(encoding="utf-8"))
            d["measured_by"] = "weavon-harness recorded run 2026-12-08"
            p.write_text(json.dumps(d, indent=2) + "\n", encoding="utf-8")

        loaded = D.load_repo_facts(self.tmp_root)
        self.assertEqual(loaded["wallRows"][0][1], 22.50)
        self.assertEqual(loaded["coldStart"]["weavonMs"], 4.90)
        self.assertEqual(loaded["wasmSpeed"]["mdMs"], 9.5)
        self.assertEqual(loaded["headlineBinaryBytes"], 8950000)
        self.assertEqual(D.unrecorded_result_sources(loaded), [])


if __name__ == "__main__":
    unittest.main()
