"""Unit tests for the strict workflow YAML reader (`scripts/workflow_yaml.py`)."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import workflow_yaml  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent


class WorkflowYamlTests(unittest.TestCase):
    def test_reads_mappings_sequences_scalars_and_block_scalars(self) -> None:
        text = (
            "name: CI\n"
            "on:\n"
            "  push:\n"
            "    branches: [main, 'release/*']\n"
            "  pull_request:\n"
            "env:\n"
            "  A: \"x: y\"  # a comment\n"
            "jobs:\n"
            "  check:\n"
            "    if: >-\n"
            "      a ||\n"
            "      b\n"
            "    steps:\n"
            "      - uses: actions/checkout@v4\n"
            "        with:\n"
            "          fetch-depth: 0\n"
            "      - name: Run\n"
            "        run: |\n"
            "          echo one  # kept\n"
            "\n"
            "            indented\n"
            "      - plain item\n"
        )
        data = workflow_yaml.loads(text)
        self.assertEqual(data["on"], {"push": {"branches": ["main", "release/*"]}, "pull_request": None})
        self.assertEqual(data["env"], {"A": "x: y"})
        job = data["jobs"]["check"]
        self.assertEqual(job["if"], "a || b")
        self.assertEqual(job["steps"][0], {"uses": "actions/checkout@v4", "with": {"fetch-depth": "0"}})
        self.assertEqual(job["steps"][1]["run"], "echo one  # kept\n\n  indented\n")
        self.assertEqual(job["steps"][2], "plain item")

    def test_sequence_at_the_indentation_of_its_key(self) -> None:
        self.assertEqual(workflow_yaml.loads("a:\n- 1\n- 2\nb: c\n"), {"a": ["1", "2"], "b": "c"})

    def test_refuses_each_unsupported_form(self) -> None:
        for text in (
            "a: &x 1\n",
            "a: *x\n",
            "a: !tag 1\n",
            "a: {b: 1}\n",
            "a: [b, [c]]\n",
            "a: 'open\n",
            "a: 1\na: 2\n",
            "a: b: c\n",
            "a:\n\t- b\n",
            "a: 1\n---\nb: 2\n",
            "  a: 1\n",
        ):
            with self.subTest(text=text):
                with self.assertRaises(workflow_yaml.WorkflowYamlError):
                    workflow_yaml.loads(text)

    def test_reads_each_workflow_of_the_repository(self) -> None:
        for path in sorted((ROOT / ".github/workflows").glob("*.yml")):
            if path.name.startswith("._"):
                continue
            with self.subTest(workflow=path.name):
                data = workflow_yaml.loads(path.read_text(encoding="utf-8"))
                self.assertIn("jobs", data)


if __name__ == "__main__":
    unittest.main()
