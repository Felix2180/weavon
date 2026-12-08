"""Unit and planted-fault tests for the unified gate (`scripts/gate.py`).

Run:
    python3 -B -m unittest scripts/test_gate.py -v
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gate  # noqa: E402


class GateTestCase(unittest.TestCase):
    def assertPasses(self, result: gate.Result) -> None:
        self.assertIs(result.status, gate.Status.PASS, result.reason)

    def assertFails(self, result: gate.Result) -> str:
        self.assertIs(result.status, gate.Status.FAIL, f"expected FAIL, got {result}")
        return result.reason

    def assertSkips(self, result: gate.Result) -> str:
        self.assertIs(result.status, gate.Status.SKIP, f"expected SKIP, got {result}")
        self.assertTrue(result.reason)
        return result.reason


class SkipIsNotPassTests(GateTestCase):
    """A check that did not run never prints PASS, and fails a strict run."""

    def _run_main(self, argv: list[str], result: gate.Result, env: dict[str, str]) -> tuple[int, str, str]:
        import contextlib
        import io

        fake = gate.Check("fake-check", lambda ctx: result, ("local", "ci", "release", "publish"), "fake")
        out, err = io.StringIO(), io.StringIO()
        with mock.patch.object(gate, "CHECKS", [fake]), \
                mock.patch.dict(gate.CHECKS_BY_NAME, {"fake-check": fake}, clear=True), \
                mock.patch.dict(gate.os.environ, env), \
                contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = gate.main(argv)
        return code, out.getvalue(), err.getvalue()

    def test_local_run_prints_skip_with_the_reason_and_never_pass(self) -> None:
        code, out, _ = self._run_main(["--profile", "local"], gate.skipped("tool X is missing"), {"CI": ""})
        self.assertEqual(code, 0)
        self.assertIn("SKIP fake-check (tool X is missing)", out)
        self.assertNotIn("PASS fake-check", out)
        self.assertIn("0 checks passed and 1 did not run (fake-check)", out)

    def test_skip_fails_in_ci_in_strict_profiles_and_with_require_tools(self) -> None:
        cases = [
            (["--profile", "local"], {"CI": "true"}),
            (["--profile", "ci"], {"CI": ""}),
            (["--profile", "release"], {"CI": ""}),
            (["--profile", "publish"], {"CI": ""}),
            (["--profile", "local", "--require-tools"], {"CI": ""}),
            (["--check", "fake-check"], {"CI": ""}),
        ]
        for argv, env in cases:
            with self.subTest(argv=argv, env=env):
                code, out, err = self._run_main(argv, gate.skipped("tool X is missing"), env)
                self.assertEqual(code, 1)
                self.assertIn("FAIL at fake-check", err)
                self.assertIn("did not run: tool X is missing", err)
                self.assertNotIn("PASS", out)

    def test_every_check_that_returned_none_on_a_skip_now_returns_a_skip(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-skip-") as tmp:
            root = Path(tmp)
            with mock.patch.dict(gate.os.environ, {"WEAVON_ENV": tmp, "RELEASE_TAG": ""}), \
                    mock.patch.object(shutil, "which", return_value=None):
                self.assertSkips(gate.check_licence_scan(gate.GateContext(root=root, profile="local")))
                self.assertSkips(gate.check_facts(gate.GateContext(root=root, profile="local")))
                self.assertSkips(gate.check_cargo_deny(gate.GateContext(root=root, profile="local")))
                self.assertSkips(gate.check_cargo_audit(gate.GateContext(root=root, profile="local")))
                self.assertSkips(gate.check_release_notes(gate.GateContext(root=root, profile="local")))


class WorkflowAuditTests(GateTestCase):
    def _seed_workflows(self, root: Path) -> None:
        for rel in [*gate.GATE_SCRIPTS, *gate.GATE_WORKFLOWS]:
            src = gate.ROOT / rel
            dst = root / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            dst.write_text(src.read_text(encoding="utf-8"), encoding="utf-8")

    def test_repo_workflows_all_call_unified_gate(self) -> None:
        ctx = gate.GateContext(root=gate.ROOT, profile="ci")
        self.assertPasses(gate.check_workflow_gate_audit(ctx))

    def test_planted_fault_missing_gate_call_in_each_workflow_fails(self) -> None:
        for rel in gate.GATE_WORKFLOWS:
            with self.subTest(workflow=rel):
                with tempfile.TemporaryDirectory(prefix="weavon-wf-") as tmp:
                    root = Path(tmp)
                    self._seed_workflows(root)
                    (root / rel).write_text("# does not call unified gate\n", encoding="utf-8")
                    reason = gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci"))
                    reason = self.assertFails(reason)
                    self.assertIn(rel, reason)

    def _audit_with(self, rel: str, edit) -> str:
        with tempfile.TemporaryDirectory(prefix="weavon-wf-struct-") as tmp:
            root = Path(tmp)
            self._seed_workflows(root)
            path = root / rel
            text = path.read_text(encoding="utf-8")
            changed = edit(text)
            self.assertNotEqual(changed, text, "the planted fault did not change the workflow")
            path.write_text(changed, encoding="utf-8")
            return self.assertFails(gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci")))

    def test_planted_fault_gate_step_turned_off_by_if_fails(self) -> None:
        step = "      - name: Run the unified pages gate\n"
        reason = self._audit_with(".github/workflows/pages.yml", lambda t: t.replace(step, step + "        if: false\n"))
        self.assertIn("must not have `if:`", reason)

    def test_planted_fault_gate_step_with_continue_on_error_fails(self) -> None:
        step = "      - name: Run the unified pages gate\n"
        reason = self._audit_with(
            ".github/workflows/pages.yml", lambda t: t.replace(step, step + "        continue-on-error: true\n")
        )
        self.assertIn("must not have `continue-on-error:`", reason)

    def test_planted_fault_gate_step_in_a_job_turned_off_by_if_fails(self) -> None:
        job = "  build:\n    runs-on: ubuntu-latest\n"
        reason = self._audit_with(".github/workflows/pages.yml", lambda t: t.replace(job, "  build:\n    if: false\n    runs-on: ubuntu-latest\n"))
        self.assertIn("the job of the required gate call '--profile pages' must not have `if:`", reason)
        reason = self._audit_with(
            ".github/workflows/pages.yml",
            lambda t: t.replace(job, "  build:\n    continue-on-error: true\n    runs-on: ubuntu-latest\n"),
        )
        self.assertIn("the job of a gate step must not have `continue-on-error:`", reason)

    def test_planted_fault_gate_call_hidden_in_a_longer_script_fails(self) -> None:
        call = "        run: python3 -B scripts/gate.py --profile pages\n"
        reason = self._audit_with(
            ".github/workflows/pages.yml",
            lambda t: t.replace(call, "        run: |\n          python3 -B scripts/gate.py --profile pages || true\n"),
        )
        self.assertIn("a gate step must run only", reason)

    def test_planted_fault_gate_call_in_a_comment_does_not_count(self) -> None:
        call = "        run: python3 -B scripts/gate.py --profile pages\n"
        reason = self._audit_with(
            ".github/workflows/pages.yml",
            lambda t: t.replace(call, "        # python3 -B scripts/gate.py --profile pages\n        run: echo skipped\n"),
        )
        self.assertIn("missing required gate call '--profile pages'", reason)

    def test_planted_fault_check_in_a_plain_run_step_fails(self) -> None:
        anchor = "      - name: Run the unified CI gate\n"
        reason = self._audit_with(
            ".github/workflows/ci.yml",
            lambda t: t.replace(anchor, "      - name: Test something outside the gate\n        run: cargo test -p weavon\n" + anchor),
        )
        self.assertIn("'Test something outside the gate': a run step that is not a gate call", reason)
        reason = self._audit_with(
            ".github/workflows/ci.yml", lambda t: t.replace(anchor, "      - run: cargo test -p weavon\n" + anchor)
        )
        self.assertIn("a run step needs a name", reason)

    def test_planted_fault_stale_non_check_step_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-wf-stale-") as tmp:
            root = Path(tmp)
            self._seed_workflows(root)
            ci = root / ".github/workflows/ci.yml"
            ci.write_text(ci.read_text(encoding="utf-8").replace("Install LuaJIT for the Neovim plugin tests", "Install LuaJIT"), encoding="utf-8")
            stale = gate.workflow_audit.stale_non_check_steps(root)
            self.assertEqual(len(stale), 1, stale)
            self.assertIn("'Install LuaJIT for the Neovim plugin tests': NON_CHECK_STEPS names a step that does not exist", stale[0])
            self.assertFails(gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci")))

    def test_each_non_check_step_has_a_reason(self) -> None:
        for key, reason in gate.workflow_audit.NON_CHECK_STEPS.items():
            with self.subTest(step=key):
                self.assertRegex(reason, r"^(setup|build|package|publish): \S")

    def test_planted_fault_release_gate_without_the_annotated_tag_fetch_fails(self) -> None:
        for rel in (".github/workflows/release.yml", ".github/workflows/publish.yml"):
            with self.subTest(workflow=rel):
                reason = self._audit_with(rel, lambda t: t.replace("Fetch the annotated release tag", "Fetch the tag"))
                self.assertIn("must run the step 'Fetch the annotated release tag' before the gate step", reason)

    def test_planted_fault_unreadable_yaml_fails(self) -> None:
        reason = self._audit_with(".github/workflows/pages.yml", lambda t: t.replace("jobs:\n", "jobs: &anchor\n", 1))
        self.assertIn("cannot read the workflow", reason)

    def test_planted_fault_unchecked_generate_notes_in_release_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-wf-notes-") as tmp:
            root = Path(tmp)
            self._seed_workflows(root)
            rel = root / ".github/workflows/release.yml"
            rel.write_text(rel.read_text(encoding="utf-8") + "\n# --generate-notes\n", encoding="utf-8")
            reason = gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="release"))
            reason = self.assertFails(reason)
            self.assertIn("--generate-notes", reason)

    def test_planted_fault_missing_or_unsafe_pr_concurrency_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-wf-conc-") as tmp:
            root = Path(tmp)
            self._seed_workflows(root)
            ci = root / ".github/workflows/ci.yml"
            original = ci.read_text(encoding="utf-8")

            # Removing concurrency from a pull_request workflow must fail.
            no_conc = "\n".join(
                line for line in original.splitlines()
                if not line.startswith("concurrency:") and not line.startswith("  group:") and not line.startswith("  cancel-in-progress:")
            ) + "\n"
            ci.write_text(no_conc, encoding="utf-8")
            reason = gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("concurrency", reason)

            # Unconditional cancel-in-progress: true would cancel main/tag pushes and must fail.
            unsafe = original.replace(
                "cancel-in-progress: ${{ github.event_name == 'pull_request' }}",
                "cancel-in-progress: true",
            )
            ci.write_text(unsafe, encoding="utf-8")
            reason = gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("cancel-in-progress", reason)

            # A condition that is not the exact pull_request condition must fail.
            for wrong in (
                "${{ github.event_name != 'pull_request' }}",
                "${{ github.event_name == 'pull_request' || true }}",
                "false",
            ):
                with self.subTest(cancel=wrong):
                    ci.write_text(
                        original.replace("cancel-in-progress: ${{ github.event_name == 'pull_request' }}", f"cancel-in-progress: {wrong}"),
                        encoding="utf-8",
                    )
                    reason = self.assertFails(gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci")))
                    self.assertIn("cancel-in-progress must be exactly", reason)

            # A group that puts each push to main into one group must fail.
            for wrong in (
                "${{ github.workflow }}-${{ github.event.pull_request.number || github.ref }}",
                "${{ github.workflow }}-${{ github.ref }}",
            ):
                with self.subTest(group=wrong):
                    ci.write_text(original.replace(gate.workflow_audit.CONCURRENCY_GROUP, wrong), encoding="utf-8")
                    reason = self.assertFails(gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci")))
                    self.assertIn("concurrency group must be exactly", reason)

            # Any additional pull_request workflow lacking concurrency must also fail.
            ci.write_text(original, encoding="utf-8")
            (root / ".github/workflows/extra.yml").write_text(
                "name: Extra\non:\n  pull_request:\njobs:\n  noop:\n    runs-on: ubuntu-latest\n    steps:\n      - run: true\n",
                encoding="utf-8",
            )
            reason = gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("extra.yml", reason)


class MsrvMetadataTests(GateTestCase):
    def _seed_msrv_repo(self, root: Path, msrv: str = "1.88") -> None:
        (root / "Cargo.toml").write_text(
            f'[workspace]\nmembers = ["crates/a"]\n[workspace.package]\nrust-version = "{msrv}"\n',
            encoding="utf-8",
        )
        (root / "crates/a").mkdir(parents=True)
        (root / "crates/a/Cargo.toml").write_text(
            '[package]\nname = "a"\nversion = "0.3.0"\nrust-version.workspace = true\n',
            encoding="utf-8",
        )
        for binding in ("bindings/python/native", "bindings/node/native"):
            (root / binding).mkdir(parents=True)
            (root / binding / "Cargo.toml").write_text(
                f'[package]\nname = "b"\nversion = "0.3.0"\nrust-version = "{msrv}"\n',
                encoding="utf-8",
            )
        (root / "README.md").write_text(
            f"A source build needs Rust {msrv} or later and a C compiler.\n",
            encoding="utf-8",
        )

    def test_repo_msrv_metadata_passes(self) -> None:
        self.assertPasses(gate.check_msrv_metadata(gate.GateContext(root=gate.ROOT, profile="ci")))

    def test_planted_fault_crate_msrv_mismatch_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-msrv-") as tmp:
            root = Path(tmp)
            self._seed_msrv_repo(root)
            (root / "crates/a/Cargo.toml").write_text(
                '[package]\nname = "a"\nversion = "0.3.0"\nrust-version = "1.99"\n',
                encoding="utf-8",
            )
            reason = gate.check_msrv_metadata(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("1.99", reason)

    def test_planted_fault_binding_msrv_mismatch_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-msrv-bind-") as tmp:
            root = Path(tmp)
            self._seed_msrv_repo(root)
            (root / "bindings/python/native/Cargo.toml").write_text(
                '[package]\nname = "b"\nversion = "0.3.0"\nrust-version = "1.99"\n',
                encoding="utf-8",
            )
            reason = gate.check_msrv_metadata(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("bindings/python/native/Cargo.toml", reason)

    def test_planted_fault_readme_msrv_mismatch_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-msrv-readme-") as tmp:
            root = Path(tmp)
            self._seed_msrv_repo(root)
            (root / "README.md").write_text(
                "A source build needs Rust 1.99 or later.\n",
                encoding="utf-8",
            )
            reason = gate.check_msrv_metadata(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("README.md", reason)


class ReleaseManifestsTests(GateTestCase):
    def _seed_manifests(self, root: Path, version: str = "0.3.0") -> None:
        (root / "Cargo.toml").write_text(
            f'[workspace]\n[workspace.package]\nversion = "{version}"\n'
            f'[workspace.dependencies]\nweavon-core = {{ path = "crates/weavon-core", version = "={version}" }}\n',
            encoding="utf-8",
        )
        (root / "bindings/python/weavon").mkdir(parents=True)
        (root / "bindings/python/pyproject.toml").write_text(
            f'[project]\nversion = "{version}"\n',
            encoding="utf-8",
        )
        (root / "bindings/python/weavon/__init__.py").write_text(
            f'__version__ = "{version}"\n',
            encoding="utf-8",
        )
        (root / "bindings/python/native").mkdir(parents=True)
        (root / "bindings/python/native/Cargo.toml").write_text(
            f'[package]\nversion = "{version}"\n',
            encoding="utf-8",
        )
        (root / "bindings/node/native").mkdir(parents=True)
        (root / "bindings/node/package.json").write_text(
            json.dumps({"version": version}),
            encoding="utf-8",
        )
        (root / "bindings/node/native/Cargo.toml").write_text(
            f'[package]\nversion = "{version}"\n',
            encoding="utf-8",
        )
        (root / "plugins/vscode").mkdir(parents=True)
        (root / "plugins/vscode/package.json").write_text(
            json.dumps({"version": version}),
            encoding="utf-8",
        )

    def test_repo_manifests_agree(self) -> None:
        self.assertPasses(gate.check_release_manifests(gate.GateContext(root=gate.ROOT, profile="ci")))

    def test_planted_fault_tag_mismatch_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-rel-") as tmp:
            root = Path(tmp)
            self._seed_manifests(root, "0.3.0")
            reason = gate.check_release_manifests(
                gate.GateContext(root=root, profile="release", tag="v0.3.1")
            )
            reason = self.assertFails(reason)
            self.assertIn("Version mismatch".lower(), reason.lower())

    def test_planted_fault_workspace_dep_pin_mismatch_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-dep-") as tmp:
            root = Path(tmp)
            self._seed_manifests(root, "0.3.0")
            (root / "Cargo.toml").write_text(
                '[workspace]\n[workspace.package]\nversion = "0.3.0"\n'
                '[workspace.dependencies]\nweavon-core = { path = "crates/weavon-core", version = "=0.2.0" }\n',
                encoding="utf-8",
            )
            reason = gate.check_release_manifests(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("weavon-core", reason)

    def test_planted_fault_prerelease_tag_rejected_for_stable_publish(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-pre-") as tmp:
            root = Path(tmp)
            self._seed_manifests(root, "0.3.1-rc.1")
            reason = gate.check_release_manifests(
                gate.GateContext(root=root, profile="publish", tag="v0.3.1-rc.1")
            )
            reason = self.assertFails(reason)
            self.assertIn("prerelease", reason)
            # The release profile accepts a prerelease (the Release workflow marks it).
            self.assertPasses(
                gate.check_release_manifests(gate.GateContext(root=root, profile="release", tag="v0.3.1-rc.1"))
            )

    def test_publish_dry_run_gives_the_verdict_of_the_real_publish(self) -> None:
        # The gate has no dry-run mode: the publish workflow passes the same arguments
        # for a dry run and for a real run, and only its upload steps differ.
        with self.assertRaises(SystemExit):
            with mock.patch("sys.stderr"):
                gate.main(["--profile", "publish", "--dry-run"])
        workflow = (gate.ROOT / ".github/workflows/publish.yml").read_text(encoding="utf-8")
        gate_calls = [line for line in workflow.splitlines() if "scripts/gate.py" in line]
        self.assertTrue(gate_calls)
        for line in gate_calls:
            self.assertNotIn("--dry-run", line)
        with tempfile.TemporaryDirectory(prefix="weavon-pre-dry-") as tmp:
            root = Path(tmp)
            self._seed_manifests(root, "0.3.1")
            reason = self.assertFails(
                gate.check_release_manifests(gate.GateContext(root=root, profile="publish", tag="v0.3.1-rc.1"))
            )
            self.assertIn("prerelease", reason)
            reason = self.assertFails(gate.check_release_manifests(gate.GateContext(root=root, profile="publish")))
            self.assertIn("release tag is required", reason)
            calls: list[list[str]] = []
            (root / "tools").mkdir()
            (root / "tools/verify_versions.py").write_text("", encoding="utf-8")
            with mock.patch.object(gate, "run_cmd", side_effect=lambda argv, *a, **k: calls.append(argv) or (0, "")):
                self.assertPasses(
                    gate.check_release_manifests(gate.GateContext(root=root, profile="publish", tag="v0.3.1"))
                )
            self.assertNotIn("--allow-prerelease", calls[0])


class ReleaseNotesTests(GateTestCase):
    def test_clean_notes_pass_and_write_output(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-notes-") as tmp:
            root = Path(tmp)
            (root / "CHANGELOG.md").write_text(
                "# Changelog\n\n## [0.3.1] - 2026-12-08\n\n- Fix Windows line endings.\n",
                encoding="utf-8",
            )
            notes = root / "notes.md"
            notes.write_text(
                "## Weavon 0.3.1\n\n"
                "- Write CRLF line endings for `--eol=native` on Windows.\n"
                "- Code example `assert!(ok)` stays allowed.\n",
                encoding="utf-8",
            )
            out = root / "verified.md"
            ctx = gate.GateContext(
                root=root,
                profile="release",
                tag="v0.3.1",
                notes_file=notes,
                write_notes=out,
            )
            self.assertPasses(gate.check_release_notes(ctx))
            self.assertEqual(out.read_text(encoding="utf-8"), notes.read_text(encoding="utf-8"))

    def test_planted_faults_in_release_notes_fail(self) -> None:
        bad_cases = [
            ("empty", "   \n"),
            ("marketing word", "- Blazing fast PDF conversion.\n"),
            ("internal term hardened", "- Hardened parser boundaries.\n"),
            ("internal term fidelity", "- Improved DOCX fidelity.\n"),
            ("internal term ergonomics", "- Better CLI ergonomics.\n"),
            ("internal term print-grade", "- Print-grade PDF output.\n"),
            ("stale name", "- Migrated from Randoc.\n"),
            ("exclamation mark", "- Faster conversions!\n"),
            ("em dash", "- One gate \u2014 all workflows.\n"),
            ("curly quote", "- \u201cSmart\u201d quotes.\n"),
            ("unproved claim", "- 100% parity with Pandoc.\n"),
        ]
        for label, text in bad_cases:
            with self.subTest(case=label):
                errors = gate.validate_release_notes_text(text)
                self.assertTrue(errors, f"expected failure for {label}: {text!r}")

    def test_planted_fault_lightweight_git_tag_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-tag-") as tmp:
            root = Path(tmp)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            subprocess.run(["git", "config", "user.email", "test@example.com"], cwd=root, check=True)
            subprocess.run(["git", "config", "user.name", "Test"], cwd=root, check=True)
            (root / "CHANGELOG.md").write_text("## [0.3.1]\n\n- Fix bug.\n", encoding="utf-8")
            subprocess.run(["git", "add", "CHANGELOG.md"], cwd=root, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=root, check=True)
            subprocess.run(["git", "tag", "v0.3.1"], cwd=root, check=True)
            reason = gate.check_release_notes(gate.GateContext(root=root, profile="release", tag="v0.3.1"))
            reason = self.assertFails(reason)
            self.assertIn("lightweight tag", reason)

            subprocess.run(["git", "tag", "-d", "v0.3.1"], cwd=root, check=True, stdout=subprocess.DEVNULL)
            subprocess.run(
                ["git", "tag", "-a", "v0.3.1", "-m", "- Fix Windows line endings."],
                cwd=root,
                check=True,
            )
            self.assertPasses(
                gate.check_release_notes(gate.GateContext(root=root, profile="release", tag="v0.3.1"))
            )

    def test_planted_fault_missing_changelog_section_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-cl-") as tmp:
            root = Path(tmp)
            (root / "CHANGELOG.md").write_text("## [0.3.0]\n\n- Old release.\n", encoding="utf-8")
            notes = root / "notes.md"
            notes.write_text("- Fix Windows line endings.\n", encoding="utf-8")
            reason = gate.check_release_notes(
                gate.GateContext(root=root, profile="release", tag="v0.3.1", notes_file=notes)
            )
            reason = self.assertFails(reason)
            self.assertIn("CHANGELOG.md", reason)


class FactsAndOracleStampsTests(GateTestCase):
    def test_facts_check_fails_when_missing_in_release_profile(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-facts-missing-") as tmp:
            root = Path(tmp)
            check = gate.CHECKS_BY_NAME["facts-check"]
            with mock.patch.dict(gate.os.environ, {"CI": ""}):
                for profile in ("release", "publish"):
                    reason = self.assertFails(gate.evaluate(check, gate.GateContext(root=root, profile=profile)))
                    self.assertIn("did not run: tools/site/check_facts.py is missing", reason)
                reason = self.assertSkips(gate.evaluate(check, gate.GateContext(root=root, profile="local")))
                self.assertIn("check_facts.py", reason)

    def test_facts_check_fails_when_seeded_script_exits_nonzero(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-facts-fail-") as tmp:
            root = Path(tmp)
            script = root / "tools/site/check_facts.py"
            script.parent.mkdir(parents=True)
            script.write_text("import sys; sys.exit(1)\n", encoding="utf-8")
            reason = gate.check_facts(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("failed", reason)

    def test_oracle_stamps_fails_when_test_missing_or_failing(self) -> None:
        ctx = gate.GateContext(root=gate.ROOT, profile="release")
        with mock.patch.object(gate, "run_cmd", return_value=(0, "test result: ok. 0 passed; 0 failed\n")):
            reason = gate.check_oracle_stamps(ctx)
            reason = self.assertFails(reason)
            self.assertIn("did not run", reason)
        with mock.patch.object(gate, "run_cmd", return_value=(101, "FAILED\n")):
            reason = gate.check_oracle_stamps(ctx)
            reason = self.assertFails(reason)
            self.assertIn("failed", reason)
        with mock.patch.object(
            gate,
            "run_cmd",
            side_effect=[
                (0, "test result: ok. 1 passed; 0 failed\n"),
                (101, "These records name an oracle other than the declared pandoc 3.14\n"),
            ],
        ):
            reason = gate.check_oracle_stamps(ctx)
            reason = self.assertFails(reason)
            self.assertIn("every_stored_record_names_the_declared_oracle", reason)
        with mock.patch.object(
            gate,
            "run_cmd",
            side_effect=[
                (0, "test result: ok. 1 passed; 0 failed\n"),
                (0, "test result: ok. 1 passed; 0 failed\n"),
                (101, "stored result files were recorded by an oracle other than the declared pandoc 3.14\n"),
            ],
        ):
            reason = gate.check_oracle_stamps(ctx)
            reason = self.assertFails(reason)
            self.assertIn("conformance", reason)
        with mock.patch.object(
            gate,
            "run_cmd",
            side_effect=[
                (0, "test result: ok. 1 passed; 0 failed\n"),
                (0, "test result: ok. 1 passed; 0 failed\n"),
                (0, "test result: ok. 1 passed; 0 failed\n"),
            ],
        ):
            self.assertPasses(gate.check_oracle_stamps(ctx))


class CargoDenyAndAuditTests(GateTestCase):
    def test_deny_toml_forbids_copyleft_and_checks_all_sections(self) -> None:
        data = tomllib.loads((gate.ROOT / "deny.toml").read_text(encoding="utf-8"))
        for section in ("advisories", "licenses", "bans", "sources"):
            self.assertIn(section, data)
        allowed = set(data["licenses"]["allow"])
        for copyleft in ("GPL-2.0-only", "GPL-3.0-only", "LGPL-2.1-only", "AGPL-3.0-only", "MPL-2.0"):
            self.assertNotIn(copyleft, allowed)
        self.assertEqual(data["sources"]["unknown-registry"], "deny")
        self.assertEqual(data["sources"]["unknown-git"], "deny")
        self.assertEqual(data["bans"]["wildcards"], "deny")

    def test_missing_cargo_deny_or_audit_fails_in_ci_and_release(self) -> None:
        for name in ("cargo-deny", "cargo-audit"):
            check = gate.CHECKS_BY_NAME[name]
            with mock.patch.object(shutil, "which", return_value=None), mock.patch.dict(gate.os.environ, {"CI": ""}):
                for profile in ("ci", "release", "publish", "security"):
                    with self.subTest(check=name, profile=profile):
                        reason = self.assertFails(gate.evaluate(check, gate.GateContext(root=gate.ROOT, profile=profile)))
                        self.assertIn("did not run", reason)
                with self.subTest(check=name, profile="local"):
                    self.assertSkips(gate.evaluate(check, gate.GateContext(root=gate.ROOT, profile="local")))

    def test_planted_fault_unpinned_or_other_tool_version_fails(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-pin-") as tmp:
            root = Path(tmp)
            WorkflowAuditTests._seed_workflows(self, root)
            ci = root / ".github/workflows/ci.yml"
            text = ci.read_text(encoding="utf-8")
            for wrong in ("cargo-deny,cargo-audit", "cargo-deny@latest,cargo-audit", "cargo-deny@0.22.1,cargo-audit@0.22.0"):
                with self.subTest(tool=wrong):
                    ci.write_text(text.replace(f"tool: {gate.PINNED_TOOL_INPUT}", f"tool: {wrong}"), encoding="utf-8")
                    reason = self.assertFails(gate.check_workflow_gate_audit(gate.GateContext(root=root, profile="ci")))
                    self.assertIn("tool must be exactly", reason)

    def test_installed_tool_with_another_version_does_not_pass(self) -> None:
        for name in gate.PINNED_TOOLS:
            with self.subTest(tool=name), mock.patch.object(shutil, "which", return_value="/bin/tool"), \
                    mock.patch.object(gate, "run_cmd", return_value=(0, f"{name} 0.1.0\n")) as run, \
                    mock.patch.dict(gate.os.environ, {"CI": ""}):
                check = gate.CHECKS_BY_NAME[name]
                reason = self.assertSkips(gate.evaluate(check, gate.GateContext(root=gate.ROOT, profile="local")))
                self.assertIn(f"{name} 0.1.0 is installed, the gate pins {gate.PINNED_TOOLS[name]}", reason)
                self.assertEqual(run.call_count, 1)
                reason = self.assertFails(gate.evaluate(check, gate.GateContext(root=gate.ROOT, profile="ci")))
                self.assertIn("did not run", reason)

    def test_cargo_deny_rejects_seeded_copyleft_licence(self) -> None:
        if shutil.which("cargo-deny") is None:
            self.skipTest("cargo-deny is not installed locally; runs in CI")
        with tempfile.TemporaryDirectory(prefix="weavon-deny-seed-") as tmp:
            root = Path(tmp)
            (root / "src").mkdir()
            (root / "src/lib.rs").write_text("pub fn x() {}\n", encoding="utf-8")
            (root / "Cargo.toml").write_text(
                '[package]\nname = "seeded-gpl"\nversion = "0.1.0"\nedition = "2021"\nlicense = "GPL-3.0-only"\n',
                encoding="utf-8",
            )
            shutil.copy2(gate.ROOT / "deny.toml", root / "deny.toml")
            proc = subprocess.run(
                [
                    "cargo",
                    "deny",
                    "--offline",
                    "--manifest-path",
                    str(root / "Cargo.toml"),
                    "check",
                    "licenses",
                ],
                cwd=root,
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(proc.returncode, 0, f"expected GPL-3.0-only to fail cargo-deny: {proc.stdout}\n{proc.stderr}")


class SiteAssetsAndSizeLedgerTests(GateTestCase):
    def test_site_assets_rejects_bad_cname_and_bad_wasm(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-site-") as tmp:
            root = Path(tmp)
            (root / "site/wasm").mkdir(parents=True)
            (root / "site/CNAME").write_text("wrong.example\n", encoding="utf-8")
            reason = gate.check_site_assets(gate.GateContext(root=root, profile="pages"))
            reason = self.assertFails(reason)
            self.assertIn("CNAME", reason)

            (root / "site/CNAME").write_text("weavon.org\n", encoding="utf-8")
            (root / "site/install.sh").write_text("#!/bin/sh\n# https://weavon.org\n", encoding="utf-8")
            (root / "site/install.ps1").write_text("# https://weavon.org\n", encoding="utf-8")
            (root / "site/wasm/weavon_wasm.wasm").write_bytes(b"NOPE")
            reason = gate.check_site_wasm(gate.GateContext(root=root, profile="pages"))
            reason = self.assertFails(reason)
            self.assertIn("WebAssembly", reason)

    def test_size_ledger_fails_on_seeded_oversize_binary(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-size-") as tmp:
            fake_bin = Path(tmp) / "weavon"
            fake_bin.write_bytes(b"0" * 4096)
            fail = subprocess.run(
                [sys.executable, "-B", str(gate.ROOT / "tools/measure/size_ledger.py"), str(fake_bin), "--gate", "1024"],
                capture_output=True,
                text=True,
            )
            self.assertEqual(fail.returncode, 1)
            ok = subprocess.run(
                [sys.executable, "-B", str(gate.ROOT / "tools/measure/size_ledger.py"), str(fake_bin), "--gate", "8192"],
                capture_output=True,
                text=True,
            )
            self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)

    def test_issues_tidy_fails_on_seeded_unmoved_closed_row(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-issues-") as tmp:
            issues = Path(tmp) / "ISSUES.md"
            issues.write_text(
                "# Issues\n\n## Open divergences\n\n"
                "| ID | Area | Summary | State |\n"
                "| --- | --- | --- | --- |\n"
                "| I-TEST-01 | Test | Demo | Closed. |\n",
                encoding="utf-8",
            )
            proc = subprocess.run(
                [sys.executable, "-B", str(gate.ROOT / "tools/issues_tidy.py"), "--check", str(issues)],
                capture_output=True,
                text=True,
            )
            self.assertEqual(proc.returncode, 1)

    def test_cargo_features_fails_on_missing_feature_or_server_lua_leak(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-feat-") as tmp:
            root = Path(tmp)
            manifest = root / "crates/weavon/Cargo.toml"
            manifest.parent.mkdir(parents=True)
            manifest.write_text('[package]\nname = "weavon"\n[features]\nformat-markdown = []\n', encoding="utf-8")
            reason = gate.check_cargo_features(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("missing expected features", reason)

        with mock.patch.object(
            gate,
            "run_cmd",
            side_effect=[(0, "")] * (len(gate.EXPECTED_WEAVON_FEATURES) + 2)
            + [(0, "weavon-cli v0.3.0\n└── weavon-lua v0.3.0\n")],
        ):
            reason = gate.check_cargo_features(gate.GateContext(root=gate.ROOT, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("weavon-lua", reason)

    def test_docs_fmt_fails_on_unformatted_canonical_doc(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-docfmt-") as tmp:
            root = Path(tmp)
            (root / "SECURITY.md").write_text("# Security\n", encoding="utf-8")
            fake_bin = root / "weavon"
            fake_bin.write_bytes(b"")
            with mock.patch.object(gate, "run_cmd", return_value=(1, "SECURITY.md needs formatting\n")):
                reason = gate.check_docs_fmt(gate.GateContext(root=root, profile="ci", binary=fake_bin))
                reason = self.assertFails(reason)
                self.assertIn("weavon fmt --check failed", reason)

    def test_site_build_fails_on_stale_generated_file(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-site-stale-") as tmp:
            root = Path(tmp)
            script = root / "tools/site/build_site.py"
            script.parent.mkdir(parents=True)
            script.write_text("import sys\nprint('stale: site/index.html')\nsys.exit(1)\n", encoding="utf-8")
            check = gate.CHECKS_BY_NAME["site-build"]
            reason = check.run(gate.GateContext(root=root, profile="ci"))
            reason = self.assertFails(reason)
            self.assertIn("exit code 1", reason)

    def test_bindings_native_fails_when_build_fails(self) -> None:
        with mock.patch.object(gate, "run_cmd", return_value=(101, "compile error\n")):
            reason = gate.check_bindings_native(gate.GateContext(root=gate.ROOT, profile="bindings"))
            reason = self.assertFails(reason)
            self.assertIn("PyO3 native build failed", reason)

    def test_bindings_native_looks_for_the_library_in_the_cargo_target_dir(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-bind-") as tmp:
            for env_value, expected in (
                ("", gate.ROOT / "bindings/python/native/target/debug"),
                ("rel-target", gate.ROOT / "rel-target/debug"),
                (tmp, Path(tmp) / "debug"),
            ):
                with self.subTest(CARGO_TARGET_DIR=env_value):
                    with mock.patch.dict(gate.os.environ, {"CARGO_TARGET_DIR": env_value}), \
                            mock.patch.object(gate, "run_cmd", return_value=(0, "")), \
                            mock.patch.object(gate.Path, "is_file", return_value=False):
                        reason = gate.check_bindings_native(gate.GateContext(root=gate.ROOT, profile="bindings"))
                    reason = self.assertFails(reason)
                    self.assertIn("built PyO3 library missing at", reason)
                    self.assertIn(str(expected), reason)

    def test_licence_scan_fails_when_index_missing_in_strict_profile(self) -> None:
        with tempfile.TemporaryDirectory(prefix="weavon-lic-") as tmp:
            with mock.patch.dict(gate.os.environ, {"WEAVON_ENV": tmp}):
                reason = gate.check_licence_scan(gate.GateContext(root=gate.ROOT, profile="maintainer"))
                reason = self.assertFails(reason)
                self.assertIn("licence scan index missing", reason)


if __name__ == "__main__":
    unittest.main()
