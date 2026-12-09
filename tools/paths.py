"""Shared Cargo target directory and executable path helpers for repository tools.

Every Python script and tool in this repository that locates a built Weavon
binary or Cargo example should call `cargo_binary()` / `cargo_target_dir()`
instead of hardcoding `target/<profile>/weavon` without `.exe` or ignoring
`CARGO_TARGET_DIR`.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def exe_suffix(platform: str | None = None) -> str:
    """Returns '.exe' on Windows platforms and '' elsewhere."""
    plat = sys.platform if platform is None else platform
    return ".exe" if plat in {"win32", "cygwin", "msys"} else ""


def cargo_target_dir(
    root: Path = ROOT,
    env_value: str | None = None,
    *,
    cwd: Path | None = None,
) -> Path:
    """Returns the target directory of a `cargo` call.

    `root` is the folder of the Cargo workspace (its `target/` is the default).
    `cwd` is the working directory of the `cargo` call, and defaults to `root`.
    Cargo resolves a relative `CARGO_TARGET_DIR` against `cwd`, not against
    `root`. An empty `CARGO_TARGET_DIR` acts as unset.
    """
    raw = os.environ.get("CARGO_TARGET_DIR") if env_value is None else env_value
    if raw:
        path = Path(raw)
        return path if path.is_absolute() else (root if cwd is None else cwd) / path
    return root / "target"


def cargo_binary(
    name: str = "weavon",
    profile: str = "debug",
    *,
    example: bool = False,
    root: Path = ROOT,
    env_value: str | None = None,
    platform: str | None = None,
    cwd: Path | None = None,
) -> Path:
    """Returns the Cargo binary or example path with the platform executable suffix."""
    base = cargo_target_dir(root=root, env_value=env_value, cwd=cwd) / profile
    if example:
        base = base / "examples"
    return base / f"{name}{exe_suffix(platform)}"
