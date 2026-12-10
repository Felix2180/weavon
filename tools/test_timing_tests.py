#!/usr/bin/env python3
"""Unit tests for tools/timing_tests.py that need no cargo run."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import timing_tests  # noqa: E402

GUARD = 'if std::env::var_os("WEAVON_TIMING").is_some() {'
SOURCE = f"""
fn assert_within(start: std::time::Instant) {{
    {GUARD}
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }}
}}

#[test]
fn uses_the_helper() {{
    assert_within(std::time::Instant::now());
}}

#[test]
fn direct() {{
    let start = std::time::Instant::now();
    {GUARD}
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
    }}
}}

#[test]
fn unrelated() {{
    assert_eq!(1, 1);
}}
"""


class GuardedTestsTest(unittest.TestCase):
    def test_a_test_that_calls_a_guarded_helper_is_a_guarded_test(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "crates/demo/src").mkdir(parents=True)
            (root / "crates/demo/Cargo.toml").write_text('[package]\nname = "weavon-demo"\n', encoding="utf-8")
            (root / "crates/demo/src/lib.rs").write_text(SOURCE, encoding="utf-8")
            packages = timing_tests.guarded_tests(root)
        self.assertEqual(list(packages), ["weavon-demo"])
        self.assertEqual(packages["weavon-demo"].tests, {"uses_the_helper", "direct"})


if __name__ == "__main__":
    unittest.main()
