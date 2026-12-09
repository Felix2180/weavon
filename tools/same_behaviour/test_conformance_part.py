import json
import tempfile
import unittest
from pathlib import Path

import part_conformance


def report(*units):
    return {"summary": {}, "units": [{"id": i, "status": s, "verdict": v} for i, s, v in units]}


class PartConformance(unittest.TestCase):
    def load(self, data):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "report.json"
            path.write_text(json.dumps(data), encoding="utf-8")
            return part_conformance.load_units(path)

    def test_equal_reports_give_no_difference(self):
        data = report(("a#read", "compared", "pass"), ("b#e2e:html", "compared", "pass"))
        self.assertEqual(part_conformance.compare(self.load(data), self.load(data)), [])

    def test_planted_verdict_change_is_a_difference(self):
        base = self.load(report(("a#read", "compared", "pass")))
        head = self.load(report(("a#read", "compared", "fail")))
        self.assertEqual(len(part_conformance.compare(base, head)), 1)

    def test_planted_missing_unit_is_a_difference(self):
        base = self.load(report(("a#read", "compared", "pass")))
        self.assertIn("base only", part_conformance.compare(base, {})[0])


if __name__ == "__main__":
    unittest.main()
