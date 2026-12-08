"""Tests of tools/wallclock_tests.py: each form of a time assertion is found."""

from __future__ import annotations

import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import wallclock_tests  # noqa: E402


def findings(source: str) -> list[str]:
    with tempfile.TemporaryDirectory(prefix="weavon-wallclock-") as tmp:
        root = Path(tmp)
        src = root / "crates/demo/src"
        src.mkdir(parents=True)
        (src / "lib.rs").write_text(source, encoding="utf-8")
        return [finding.name for finding in wallclock_tests.scan(root)]


class WallclockScanTests(unittest.TestCase):
    def test_direct_elapsed_assertion(self) -> None:
        self.assertEqual(findings(
            "#[test]\nfn a() {\n    let s = Instant::now();\n    assert!(s.elapsed() < Duration::from_secs(1));\n}\n"
        ), ["a"])

    def test_bound_time_variable(self) -> None:
        self.assertEqual(findings(
            "#[test]\nfn a() {\n    let s = Instant::now();\n    let took = s.elapsed();\n    assert!(took.as_millis() < 500, \"{took:?}\");\n}\n"
        ), ["a"])

    def test_helper_with_a_duration_parameter(self) -> None:
        self.assertEqual(findings(
            "fn within(d: Duration) {\n    assert!(d < Duration::from_secs(1));\n}\n"
            "#[test]\nfn a() {\n    let s = Instant::now();\n    within(s.elapsed());\n}\n"
        ), ["a"])

    def test_function_that_returns_a_measured_time(self) -> None:
        self.assertEqual(findings(
            "fn time() -> Duration {\n    let s = Instant::now();\n    s.elapsed()\n}\n"
            "#[test]\nfn a() {\n    let t = time();\n    assert!(t < Duration::from_secs(1));\n}\n"
        ), ["a"])

    def test_panic_in_an_if_on_a_time(self) -> None:
        self.assertEqual(findings(
            "#[test]\nfn a() {\n    let s = Instant::now();\n    if s.elapsed() > Duration::from_secs(30) {\n        panic!(\"slow\");\n    }\n}\n"
        ), ["a"])

    def test_guarded_limit_is_accepted(self) -> None:
        self.assertEqual(findings(
            "#[test]\nfn a() {\n    let s = Instant::now();\n"
            "    if std::env::var_os(\"WEAVON_TIMING\").is_some() {\n        assert!(s.elapsed() < Duration::from_secs(1));\n    }\n"
            "    if std::env::var_os(\"WEAVON_TIMING\").is_some() && s.elapsed() > Duration::from_secs(9) {\n        panic!(\"slow\");\n    }\n}\n"
        ), [])

    def test_other_environment_variable_is_not_a_guard(self) -> None:
        self.assertEqual(findings(
            "#[test]\nfn a() {\n    let s = Instant::now();\n"
            "    if std::env::var_os(\"CI\").is_some() {\n        assert!(s.elapsed() < Duration::from_secs(1));\n    }\n}\n"
        ), ["a"])

    def test_lower_bound_after_a_wait_is_accepted(self) -> None:
        self.assertEqual(findings(
            "#[test]\nfn a() {\n    let s = Instant::now();\n    wait();\n    assert!(s.elapsed() >= Duration::from_millis(900));\n}\n"
        ), [])

    def test_comments_strings_and_constants_are_not_measured_times(self) -> None:
        self.assertEqual(findings(
            "#[test]\nfn a() {\n    // assert!(s.elapsed() < limit);\n"
            "    let text = \"assert!(Instant::now().elapsed() < x)\";\n"
            "    assert_eq!(config.timeout, Duration::from_secs(30), \"{text}\");\n}\n"
        ), [])

    def test_function_that_is_not_a_test_is_not_a_finding(self) -> None:
        self.assertEqual(findings(
            "fn bench() {\n    let s = Instant::now();\n    assert!(s.elapsed() < Duration::from_secs(1));\n}\n"
        ), [])

    def test_repository_has_no_finding(self) -> None:
        self.assertEqual(wallclock_tests.scan(wallclock_tests.ROOT), [])


if __name__ == "__main__":
    unittest.main()
