from __future__ import annotations

import json
import unittest
from pathlib import Path

MANIFEST = Path(__file__).resolve().parents[1] / "open_fonts.json"
MEASURED_ONLY_PROJECTS = {
    "https://github.com/osolmaz/compatifont",
    "https://github.com/muglug/intos",
    "https://github.com/open-metric-fonts/open-metric-fonts",
}


class OpenFontsManifestTest(unittest.TestCase):
    def setUp(self) -> None:
        self.fonts = json.loads(MANIFEST.read_text(encoding="utf-8"))["open_fonts"]

    def test_no_font_of_the_2026_projects_is_usable(self) -> None:
        names = [name for name, font in self.fonts.items() if font["home"] in MEASURED_ONLY_PROJECTS]
        self.assertGreaterEqual(len(names), 22)
        self.assertEqual([name for name in names if self.fonts[name]["usable"]], [])

    def test_each_font_that_is_not_usable_states_the_reason(self) -> None:
        for name, font in self.fonts.items():
            with self.subTest(name):
                self.assertEqual(bool(font.get("not_usable")), not font["usable"])


if __name__ == "__main__":
    unittest.main()
