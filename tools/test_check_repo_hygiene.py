#!/usr/bin/env python3
"""Planted-fault unit tests for tools/check_repo_hygiene.py."""

from __future__ import annotations

import shutil
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_repo_hygiene as hygiene  # noqa: E402


def make_clean_repo(base: Path) -> Path:
    """Create a minimal synthetic repository where all 7 hygiene checks pass."""
    (base / "docs").mkdir(parents=True)
    (base / "crates/weavon-demo/src").mkdir(parents=True)
    (base / "third_party/licences").mkdir(parents=True)

    (base / "Cargo.toml").write_text(
        '[workspace]\nmembers = ["crates/weavon-demo"]\n\n'
        '[workspace.package]\nversion = "0.3.0"\n',
        encoding="utf-8",
    )
    (base / "Cargo.lock").write_text(
        'version = 4\n\n[[package]]\nname = "dep-ok"\nversion = "1.0.0"\n',
        encoding="utf-8",
    )
    (base / "README.md").write_text(
        "# Weavon\n\nTargets Pandoc 3.14. See `docs/GUIDE.md`.\n",
        encoding="utf-8",
    )
    (base / "CHANGELOG.md").write_text(
        "# Changelog\n\n"
        "## [0.3.0] - 2026-12-07\n\n"
        "- Targets Pandoc 3.14 (`--compat=pandoc-3.13` stays as an alias).\n\n"
        "## [0.1.0] - 2026-11-30\n\n"
        "- Compatible with Pandoc 3.13. Project renamed from Randoc.\n",
        encoding="utf-8",
    )
    (base / "docs/GUIDE.md").write_text(
        "# Guide\n\nSee `crates/weavon-demo/src/lib.rs`.\n",
        encoding="utf-8",
    )
    (base / "docs/ISSUES.md").write_text(
        "# Issues\n\n"
        "## Open divergences\n\n"
        "| ID | Area | Difference | State |\n"
        "| --- | --- | --- | --- |\n"
        "| I-DEMO-01 | Demo | Open item | Open. |\n\n"
        "## Closed rows\n\n"
        "| ID | Area | Difference | State |\n"
        "| --- | --- | --- | --- |\n"
        "| I-DEMO-02 | Demo | Fixed item | Closed by PR 1. |\n",
        encoding="utf-8",
    )
    (base / "third_party/licences/dep-ok.txt").write_text("MIT License\n", encoding="utf-8")
    (base / "THIRD_PARTY_NOTICES.md").write_text(
        "# Third-party notices\n\n"
        "| Material | Source | Licence | Where | Licence text |\n"
        "| --- | --- | --- | --- | --- |\n"
        "| Helper (dependency) | `dep-ok` 1.0.0 | MIT | `crates/weavon-demo` | [`dep-ok`](third_party/licences/dep-ok.txt) |\n",
        encoding="utf-8",
    )
    (base / "crates/weavon-demo/Cargo.toml").write_text(
        '[package]\nname = "weavon-demo"\nversion = "0.3.0"\nreadme = "README.md"\n',
        encoding="utf-8",
    )
    (base / "crates/weavon-demo/README.md").write_text(
        "# weavon-demo\n\nSee [repo](https://github.com/weavon/weavon) and [src](src/lib.rs).\n",
        encoding="utf-8",
    )
    (base / "crates/weavon-demo/src/lib.rs").write_text(
        "//! Demo crate targeting Pandoc 3.14.\npub fn ok() {}\n",
        encoding="utf-8",
    )
    return base


class RepoHygieneTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="weavon-hygiene-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def test_clean_repo_passes_all_checks(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "pyproject.toml").write_text(
            'classifiers = ["Programming Language :: Python :: 3.13"]\n',
            encoding="utf-8",
        )
        results = hygiene.run_checks(root)
        for name, findings in results.items():
            self.assertEqual(findings, [], f"{name}: {findings}")

    def test_planted_pandoc_3_13_in_doc_and_crate_comment_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/GUIDE.md").write_text("# Guide\n\nTargets Pandoc 3.13.\n", encoding="utf-8")
        (root / "crates/weavon-demo/src/lib.rs").write_text(
            "//! Demo crate for Pandoc 3.13.\npub fn ok() {}\n",
            encoding="utf-8",
        )
        findings = hygiene.check_pandoc_version(root)
        self.assertTrue(any("docs/GUIDE.md:3:" in f for f in findings), findings)
        self.assertTrue(any("crates/weavon-demo/src/lib.rs:1:" in f for f in findings), findings)

    def test_other_tool_versions_3_13_pass(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / ".github").mkdir()
        (root / ".github/bench.yml").write_text(
            '      - uses: actions/setup-python@v5\n        with:\n          python-version: "3.13"\n',
            encoding="utf-8",
        )
        (root / "docs/result.json").write_text(
            '{\n  "pandoc": "3.14",\n  "python": "3.13.18",\n  "tool": "pandoc"\n}\n',
            encoding="utf-8",
        )
        (root / "docs/GUIDE.md").write_text(
            "# Guide\n\nThe Pandoc 3.14 oracle runs under Python < 3.13 and Node.js 3.13.\n\n"
            "Upgrade libfoo to 3.13 first.\n",
            encoding="utf-8",
        )
        self.assertEqual(hygiene.check_pandoc_version(root), [])

    def test_planted_true_pandoc_3_13_references_fail(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/GUIDE.md").write_text(
            "# Guide\n\n"
            "Targets Pandoc 3.13.\n"
            "Run `env/oracle/pandoc-3.13-arm64/bin/pandoc` as the oracle.\n"
            "Python 3.13 runs Pandoc 3.13 here.\n",
            encoding="utf-8",
        )
        (root / "crates/weavon-demo/src/lib.rs").write_text(
            "//! Matches the output that Pandoc\n//! 3.13 gave for this input.\npub fn ok() {}\n",
            encoding="utf-8",
        )
        findings = hygiene.check_pandoc_version(root)
        for where in ("docs/GUIDE.md:3:", "docs/GUIDE.md:4:", "docs/GUIDE.md:5:", "crates/weavon-demo/src/lib.rs:2:"):
            self.assertTrue(any(where in f for f in findings), (where, findings))

    def test_facts_history_block_permits_lines_inside_and_flags_lines_after(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/GUIDE.md").write_text(
            "# Guide\n\n"
            "<!-- facts:history-start -->Measured with Pandoc 3.13 on 2026-12-05.<!-- facts:history-end -->\n"
            "# facts:history-start\n"
            "Recorded in Pandoc 3.13 compat mode by randoc.\n"
            "# facts:history-end\n"
            "\n"
            "Targets Pandoc 3.13 and randoc.\n",
            encoding="utf-8",
        )
        pandoc = hygiene.check_pandoc_version(root)
        old = hygiene.check_old_name(root)
        self.assertEqual([f.split(" ", 1)[0] for f in pandoc], ["docs/GUIDE.md:8:"], pandoc)
        self.assertEqual([f.split(" ", 1)[0] for f in old], ["docs/GUIDE.md:8:"], old)

    def test_facts_check_files_that_quote_other_lines_are_not_counted(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "spec").mkdir()
        (root / "spec/facts-allowlist.json").write_text(
            '{"entries": [{"path": "x.py", "text": "Source env/env.sh for the Pandoc 3.13 oracle."}]}\n',
            encoding="utf-8",
        )
        (root / "spec/other.json").write_text('{"oracle": "Pandoc 3.13"}\n', encoding="utf-8")
        self.assertEqual(
            [f.split(" ", 1)[0] for f in hygiene.check_pandoc_version(root)], ["spec/other.json:1:"]
        )
        self.assertEqual(hygiene.check_local_paths(root), [])

    def test_planted_old_name_fails_outside_history(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/GUIDE.md").write_text(
            "# Guide\n\nRun randoc or vertir on inputs.\n",
            encoding="utf-8",
        )
        findings = hygiene.check_old_name(root)
        self.assertTrue(any("docs/GUIDE.md:3:" in f for f in findings), findings)

    def test_planted_local_path_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/GUIDE.md").write_text(
            "# Guide\n\nSource env/env.sh or inspect /Volumes/Disk/x and /Users/alice/y.\n",
            encoding="utf-8",
        )
        findings = hygiene.check_local_paths(root)
        self.assertTrue(any("docs/GUIDE.md:3:" in f for f in findings), findings)

    def test_users_prefix_literal_passes_and_real_user_path_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "tools").mkdir()
        (root / "tools/verify.py").write_text(
            'def leaked(arg):\n    return "/Users/" in arg or \'/Users/\' in arg\n',
            encoding="utf-8",
        )
        (root / "tools/test_verify.py").write_text(
            'PLANTED = "/Users/NAME/weavon"\nLEAK = "/Users/alice/weavon"\nWINDOWS = "C:/Users/runner/x"\n',
            encoding="utf-8",
        )
        findings = hygiene.check_local_paths(root)
        self.assertEqual(findings, ["tools/test_verify.py:2: local machine path '/Users/'"], findings)

    def test_planted_missing_doc_path_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/GUIDE.md").write_text(
            "# Guide\n\nSee `crates/weavon-demo/src/missing.rs`.\n",
            encoding="utf-8",
        )
        (root / "crates/weavon-demo/src/lib.rs").write_text(
            "//! Delegates to `gone.rs`.\npub fn ok() {}\n",
            encoding="utf-8",
        )
        findings = hygiene.check_doc_paths(root)
        self.assertTrue(any("docs/GUIDE.md:3:" in f and "missing.rs" in f for f in findings), findings)
        self.assertTrue(any("crates/weavon-demo/src/lib.rs:1:" in f and "gone.rs" in f for f in findings), findings)

    def test_planted_stale_notice_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "third_party/licences/stale.txt").write_text("MIT\n", encoding="utf-8")
        findings = hygiene.check_notices_wrapper(root)
        self.assertTrue(any("third_party/licences/stale.txt:1:" in f for f in findings), findings)

    def test_planted_closed_by_in_open_issues_table_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/ISSUES.md").write_text(
            "# Issues\n\n"
            "## Open divergences\n\n"
            "| ID | Area | Difference | State |\n"
            "| --- | --- | --- | --- |\n"
            "| I-DEMO-01 | Demo | Stale item | Open. Closed by PR 9. |\n\n"
            "## Closed rows\n\n"
            "| ID | Area | Difference | State |\n"
            "| --- | --- | --- | --- |\n"
            "| I-DEMO-02 | Demo | Fixed item | Closed by PR 1. |\n",
            encoding="utf-8",
        )
        findings = hygiene.check_issues_table(root)
        self.assertTrue(any("docs/ISSUES.md:7:" in f and "I-DEMO-01" in f for f in findings), findings)

    def test_planted_broken_crate_readme_relative_link_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "crates/weavon-demo/README.md").write_text(
            "# weavon-demo\n\nSee [guide](docs/GUIDE.md) and [missing](PROGRESS.md).\n",
            encoding="utf-8",
        )
        findings = hygiene.check_crate_readme_links(root)
        self.assertTrue(
            any("crates/weavon-demo/README.md:3:" in f and "docs/GUIDE.md" in f for f in findings),
            findings,
        )
        self.assertTrue(
            any("crates/weavon-demo/README.md:3:" in f and "PROGRESS.md" in f for f in findings),
            findings,
        )

    def test_history_marker_permits_marked_line_and_flags_unmarked_line(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "docs/GUIDE.md").write_text(
            "# Guide\n\n"
            "Copied from Pandoc 3.13 originally. <!-- history -->\n"
            "Current target is Pandoc 3.13.\n",
            encoding="utf-8",
        )
        findings = hygiene.check_pandoc_version(root)
        self.assertEqual(len(findings), 1, findings)
        self.assertIn("docs/GUIDE.md:4:", findings[0])

    def test_ratchet_passes_when_counts_match_baseline_exactly(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "site").mkdir()
        (root / "site/page.html").write_text("<p>Pandoc 3.13</p>\n<p>Pandoc 3.13</p>\n", encoding="utf-8")
        baseline = {
            "checks": {
                "pandoc-version": {
                    "site/": {"count": 2, "owner": "fix/single-source-facts"},
                }
            }
        }
        results = hygiene.run_checks(root, only=["pandoc-version"])
        errors = hygiene.evaluate_with_baseline(results, baseline)
        self.assertEqual(errors, [])

    def test_planted_ratchet_increase_above_baseline_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "site").mkdir()
        (root / "site/page.html").write_text(
            "<p>Pandoc 3.13</p>\n<p>Pandoc 3.13</p>\n<p>Pandoc 3.13</p>\n",
            encoding="utf-8",
        )
        baseline = {
            "checks": {
                "pandoc-version": {
                    "site/": {"count": 2, "owner": "fix/single-source-facts"},
                }
            }
        }
        results = hygiene.run_checks(root, only=["pandoc-version"])
        errors = hygiene.evaluate_with_baseline(results, baseline)
        self.assertTrue(any("baseline exceeded for 'site/'" in e for e in errors), errors)
        self.assertTrue(any("site/page.html:3:" in e for e in errors), errors)

    def test_planted_ratchet_decrease_below_baseline_without_lowering_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "site").mkdir()
        (root / "site/page.html").write_text("<p>Pandoc 3.13</p>\n", encoding="utf-8")
        baseline = {
            "checks": {
                "pandoc-version": {
                    "site/": {"count": 2, "owner": "fix/single-source-facts"},
                }
            }
        }
        results = hygiene.run_checks(root, only=["pandoc-version"])
        errors = hygiene.evaluate_with_baseline(results, baseline)
        self.assertTrue(any("baseline stale for 'site/'" in e and "found 1, baseline is 2" in e for e in errors), errors)

    def test_out_dir_env_inside_include_macros_passes(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "crates/weavon-demo/src/lib.rs").write_text(
            '//! Demo crate targeting Pandoc 3.14.\n'
            'include!(concat!(env!("OUT_DIR"), "/table.rs"));\n'
            'static BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/blob.bin"));\n'
            'static TEXT: &str = include_str!(\n'
            '    concat!(\n'
            '        env!("OUT_DIR"),\n'
            '        "/text.txt",\n'
            '    )\n'
            ');\n',
            encoding="utf-8",
        )
        findings = hygiene.check_out_dir_env(root)
        self.assertEqual(findings, [])

    def test_planted_out_dir_env_as_value_fails(self) -> None:
        root = make_clean_repo(self.tmp)
        (root / "crates/weavon-demo/src/lib.rs").write_text(
            '//! Demo crate targeting Pandoc 3.14.\n'
            'pub fn bad_direct() -> &\'static str { env!("OUT_DIR") }\n'
            'const BAD_CONCAT: &str = concat!(env!("OUT_DIR"), "/x");\n',
            encoding="utf-8",
        )
        findings = hygiene.check_out_dir_env(root)
        self.assertEqual(len(findings), 2, findings)
        self.assertTrue(
            any("crates/weavon-demo/src/lib.rs:2:" in f and "embed the generated data" in f for f in findings),
            findings,
        )
        self.assertTrue(
            any("crates/weavon-demo/src/lib.rs:3:" in f and "embed the generated data" in f for f in findings),
            findings,
        )


if __name__ == "__main__":
    unittest.main()
