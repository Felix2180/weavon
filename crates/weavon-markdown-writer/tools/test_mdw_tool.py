#!/usr/bin/env python3
"""Unit tests for the random-tree generator and delta reducer in mdw_tool.py."""

import json
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import mdw_tool


class TestMdwTool(unittest.TestCase):
    def test_rich_generator_covers_all_node_and_meta_types(self):
        seen = set()
        for ident in range(250):
            tree = json.loads(mdw_tool.make_tree("test-cov", ident))
            mdw_tool.node_types(tree, seen)
        expected = set(mdw_tool.BLOCK_TYPES + mdw_tool.INLINE_TYPES + mdw_tool.META_TYPES)
        missing = sorted(expected - seen)
        self.assertEqual(missing, [], f"missing node types: {missing}")

    def test_generator_is_deterministic(self):
        a = mdw_tool.make_tree("42", 7)
        b = mdw_tool.make_tree("42", 7)
        self.assertEqual(a, b)
        la = mdw_tool.make_tree("7", 0, legacy=True)
        lb = mdw_tool.make_tree("7", 0, legacy=True)
        self.assertEqual(la, lb)

    def test_reducer_shrinks_tree_and_options_to_minimal_trigger(self):
        tree = json.loads(mdw_tool.make_tree("99", 3))
        tree["blocks"].append(mdw_tool.Para(mdw_tool.Strong(mdw_tool.Str("TRIGGER"))))
        opts = {"columns": 40, "wrap": "preserve", "ascii": True, "standalone": True}

        def differs(tr, op):
            return op.get("ascii") is True and "TRIGGER" in json.dumps(tr)

        self.assertTrue(differs(tree, opts))
        reduced = mdw_tool.reduce_tree(tree, differs, opts)
        self.assertEqual(opts, {"ascii": True})
        self.assertEqual(reduced["meta"], {})
        self.assertEqual(reduced["blocks"], [mdw_tool.Para(mdw_tool.Str("TRIGGER"))])

    def test_reducer_shrinks_metadata_only_failure(self):
        tree = json.loads(mdw_tool.make_tree("99", 5))
        tree["meta"]["bad_key"] = {"t": "MetaString", "c": " :"}

        def differs(tr):
            return "bad_key" in tr.get("meta", {})

        reduced = mdw_tool.reduce_tree(tree, differs)
        self.assertEqual(reduced["blocks"], [])
        self.assertEqual(list(reduced["meta"].keys()), ["bad_key"])

    def test_opts_to_cli_formats_all_options(self):
        cli = mdw_tool.opts_to_cli({
            "standalone": True,
            "wrap": "none",
            "columns": 40,
            "tab_stop": 2,
            "toc_depth": 2,
            "dpi": 72,
            "refloc": "section",
            "ascii": True,
            "toc": True,
            "reference_links": True,
            "setext": True,
            "number_sections": True,
            "list_tables": True,
            "id_prefix": "p-",
            "top_level_division": "chapter",
        })
        self.assertIn("-s", cli)
        self.assertIn("--wrap=none", cli)
        self.assertIn("--columns=40", cli)
        self.assertIn("--top-level-division=chapter", cli)


if __name__ == "__main__":
    unittest.main()
