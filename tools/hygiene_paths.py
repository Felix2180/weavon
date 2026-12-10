"""Find tools that spell a path that `tools/paths.py` owns.

Rule `target-paths` finds a literal `target/<profile>` program path. The
Cargo build folder is not part of the checkout. `CARGO_TARGET_DIR` can move
it, and Windows adds `.exe`. A Python tool gets the path from `cargo_binary()`
in `tools/paths.py`. A shell tool starts the path with
`${CARGO_TARGET_DIR:-target}`.

Rule `data-folder` finds a read of `WEAVON_ENV`, `WEAVON_DATA_DIR` or
`WEAVON_CACHE`, and a literal `env` folder beside the checkout. A Python tool
gets the data pack, the cache and the `env` folder from `datapack_dir()`,
`cache_dir()` and `env_dir()` in `tools/paths.py`. A copy of the lookup fails
in a linked worktree, where the `env` folder is not beside the checkout.

In Python, only `tools/paths.py` may spell these paths, and `licence_scan.py` for
the `data-folder` rule, because a copy of it runs alone. The tests of the helper and
of these rules spell them as expected values and planted hits.

Comments and Python docstrings do not count, because they only tell a
reader how to build the program or set a variable.
"""

from __future__ import annotations

import ast
import re
from pathlib import Path

ALLOWED = frozenset({"tools/paths.py", "tools/test_paths.py", "tools/test_hygiene_paths.py"})

# A copy of `tools/measure/licence_scan.py` runs alone outside the repository, so it
# keeps its own `WEAVON_ENV` lookup. A test keeps it equal to `paths.env_dir()`.
DATA_FOLDER_ALLOWED = ALLOWED | {"tools/measure/licence_scan.py"}

# A quoted Python literal that spells target/<profile>/<program>, as one
# string or as path parts, or a read of CARGO_TARGET_DIR outside the helper.
PYTHON_PATH_RE = re.compile(
    r"""(?x)
    (?:"|')target/(?:debug|release|dist)/(?:weavon|weavon-harness|examples/[a-zA-Z0-9_-]+)(?:"|')
    | (?:"|')target(?:"|')\s*[/,]\s*(?:"|')(?:debug|release|dist)(?:"|')\s*[/,]\s*(?:"|')(?:weavon|weavon-harness|examples)(?:"|')
    | os\.environ\.get\(\s*(?:"|')CARGO_TARGET_DIR(?:"|')
    """
)

DATA_FOLDER_RE = re.compile(
    r"""(?x)
    os\.(?:environ(?:\.get)?|getenv)\s*[(\[]\s*(?:"|')WEAVON_(?:ENV|CACHE|DATA_DIR)(?:"|')
    | \.(?:parent|parents\[\d+\])\s*/\s*(?:"|')env(?:"|')
    """
)

# A shell word that starts with target/<profile>/, not after `}` or `/`
# (so `${CARGO_TARGET_DIR:-target}/debug/x` and `a/target/debug` pass).
SHELL_PATH_RE = re.compile(r"(?:^|[\s=\"'(])target/(?:debug|release|dist)/")


def docstring_lines(source: str) -> set[int]:
    """Returns the line numbers of the module, class and function docstrings."""
    lines: set[int] = set()
    try:
        tree = ast.parse(source)
    except SyntaxError:
        return lines
    for node in ast.walk(tree):
        if not isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)):
            continue
        body = node.body
        if body and isinstance(body[0], ast.Expr) and isinstance(body[0].value, ast.Constant):
            if isinstance(body[0].value.value, str):
                start = body[0].lineno
                lines.update(range(start, (body[0].end_lineno or start) + 1))
    return lines


def python_hits(source: str, pattern: re.Pattern[str] = PYTHON_PATH_RE) -> list[tuple[int, str]]:
    skip = docstring_lines(source)
    hits = []
    for lineno, line in enumerate(source.splitlines(), 1):
        stripped = line.strip()
        if lineno in skip or stripped.startswith("#"):
            continue
        if pattern.search(line):
            hits.append((lineno, stripped))
    return hits


def shell_hits(source: str) -> list[tuple[int, str]]:
    hits = []
    for lineno, line in enumerate(source.splitlines(), 1):
        stripped = line.strip()
        if stripped.startswith("#"):
            continue
        if SHELL_PATH_RE.search(line):
            hits.append((lineno, stripped))
    return hits


def check_target_paths(root: Path, tracked: list[str]) -> list[str]:
    """Returns one finding for each literal program path in a tracked tool."""
    findings: list[str] = []
    for rel in tracked:
        if rel in ALLOWED or Path(rel).name.startswith("._"):
            continue
        if rel.endswith(".py"):
            scan = python_hits
            hint = "use cargo_binary() from tools/paths.py"
        elif rel.endswith(".sh"):
            scan = shell_hits
            hint = "start the path with ${CARGO_TARGET_DIR:-target}"
        else:
            continue
        try:
            source = (root / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        for lineno, line in scan(source):
            findings.append(f"{rel}:{lineno}: literal program path, {hint}: {line}")
    return findings


def check_data_folder(root: Path, tracked: list[str]) -> list[str]:
    """Returns one finding for each line of a tracked Python tool that reads a data folder variable or spells an `env` folder."""
    findings: list[str] = []
    for rel in tracked:
        if rel in DATA_FOLDER_ALLOWED or not rel.endswith(".py") or Path(rel).name.startswith("._"):
            continue
        try:
            source = (root / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        for lineno, line in python_hits(source, DATA_FOLDER_RE):
            findings.append(
                f"{rel}:{lineno}: data folder lookup, use datapack_dir(), cache_dir() or env_dir() from tools/paths.py: {line}"
            )
    return findings
