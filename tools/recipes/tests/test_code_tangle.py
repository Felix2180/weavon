from __future__ import annotations

import tempfile
import unittest
from pathlib import Path

from support import RECIPES, live, weavon

FILTER = str(RECIPES / "tangle.lua")
DOCUMENT = """# Tool

```{.python file="src/tool.py"}
import sys
```

The second block joins the first.

```{.python file="src/tool.py"}
print(sys.argv)
```

```{.sh file="run.sh"}
python3 src/tool.py
```

```python
print("no file attribute, not written")
```
"""


@live
class CodeTangleTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-tangle-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "README.md").write_text(DOCUMENT, encoding="utf-8")

    def tangle(self, *extra: str, check: bool = True):
        return weavon("README.md", "-L", FILTER, "-t", "plain", *extra, cwd=self.root, check=check)

    def test_writes_each_file_with_its_blocks_in_order(self) -> None:
        self.assertEqual(self.tangle().stdout.decode().split(), ["wrote", "src/tool.py", "wrote", "run.sh"])
        self.assertEqual((self.root / "src/tool.py").read_text(encoding="utf-8"), "import sys\n\nprint(sys.argv)\n")
        self.assertEqual((self.root / "run.sh").read_text(encoding="utf-8"), "python3 src/tool.py\n")
        self.assertEqual(sorted(p.name for p in self.root.rglob("*") if p.is_file()), ["README.md", "run.sh", "tool.py"])

    def test_check_passes_when_the_files_match(self) -> None:
        self.tangle()
        result = self.tangle("-M", "tangle-check")
        self.assertEqual(result.stdout.decode().split(), ["same", "src/tool.py", "same", "run.sh"])

    def test_check_fails_on_drift_and_writes_nothing(self) -> None:
        self.tangle()
        (self.root / "run.sh").write_text("edited by hand\n", encoding="utf-8")
        result = self.tangle("-M", "tangle-check", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"these files differ from the document: run.sh", result.stderr)
        self.assertEqual((self.root / "run.sh").read_text(encoding="utf-8"), "edited by hand\n")

    def test_check_fails_when_a_file_is_missing(self) -> None:
        result = self.tangle("-M", "tangle-check", check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"src/tool.py, run.sh", result.stderr)

    def test_a_path_out_of_the_folder_is_refused(self) -> None:
        for path in ("../escape.py", "/tmp/escape.py", "a/../../escape.py"):
            with self.subTest(path=path):
                (self.root / "README.md").write_text(f'```{{file="{path}"}}\nx\n```\n', encoding="utf-8")
                result = self.tangle(check=False)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(b"leaves the current folder", result.stderr)
        self.assertFalse((self.root.parent / "escape.py").exists())


if __name__ == "__main__":
    unittest.main()
