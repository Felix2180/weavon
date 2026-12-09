import unittest

import part_tests

OUTPUT = """\
     Running unittests src/lib.rs (target/debug/deps/weavon_core-0123456789abcdef)

running 3 tests
test a ... ok
test b ... ok
test c ... ignored

test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/cli.rs (target/debug/deps/cli-fedcba9876543210)

running 1 test
test d ... {state}

test result: {verdict}. {passed} passed; {failed} failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Doc-tests weavon_core

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
"""


def sample(passed=1, failed=0):
    return OUTPUT.format(
        state="ok" if passed else "FAILED", verdict="ok" if passed else "FAILED", passed=passed, failed=failed
    )


class PartTests(unittest.TestCase):
    def test_parse_keys_each_target_without_the_build_hash(self):
        results = part_tests.parse(sample())
        self.assertEqual(
            sorted(results),
            ["cli tests/cli.rs", "doc-tests weavon_core", "weavon_core unittests src/lib.rs"],
        )
        self.assertEqual(results["weavon_core unittests src/lib.rs"][:3], (2, 0, 1))

    def test_equal_output_gives_no_difference(self):
        self.assertEqual(part_tests.compare(part_tests.parse(sample()), part_tests.parse(sample())), [])

    def test_planted_failing_test_is_a_difference(self):
        found = part_tests.compare(part_tests.parse(sample()), part_tests.parse(sample(passed=0, failed=1)))
        self.assertEqual(len(found), 1)
        self.assertIn("cli tests/cli.rs", found[0])

    def test_planted_missing_target_is_a_difference(self):
        head = part_tests.parse(sample())
        del head["cli tests/cli.rs"]
        self.assertIn("base only", part_tests.compare(part_tests.parse(sample()), head)[0])


if __name__ == "__main__":
    unittest.main()
