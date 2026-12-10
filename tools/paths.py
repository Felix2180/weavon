"""Shared Cargo target directory and executable path helpers for repository tools.

Every Python script and tool in this repository that locates a built Weavon
binary or Cargo example should call `cargo_binary()` / `cargo_target_dir()`
instead of hardcoding `target/<profile>/weavon` without `.exe` or ignoring
`CARGO_TARGET_DIR`.

Every Python tool that reads the `env` folder, the data pack or the cache calls
`env_dir()`, `datapack_dir()` or `cache_dir()`. No other Python tool reads
`WEAVON_ENV`, `WEAVON_DATA_DIR` or `WEAVON_CACHE`.
"""

from __future__ import annotations

import functools
import os
import subprocess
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


@functools.cache
def _default_env_dir(root: Path) -> Path:
    """Returns the `env` folder beside the main clone, the same one for each linked worktree.

    A linked worktree shares the Git folder of the main clone, so the common
    Git folder names the main clone. Without a clone, the folder beside `root`
    is the answer. A missing folder prints one line that names `WEAVON_ENV`.
    """
    try:
        common = subprocess.run(
            ["git", "rev-parse", "--path-format=absolute", "--git-common-dir"],
            cwd=root, capture_output=True, text=True, check=False,
        ).stdout.strip()
    except OSError:
        common = ""
    clone = Path(common).parent if common and Path(common).name == ".git" else root
    folder = clone.parent / "env"
    if not folder.is_dir():
        print(
            f"{folder} does not exist. Set WEAVON_ENV to the folder that holds the data pack and the cache, "
            "for example in the file that WEAVON_ENV_FILE names or in .local/env.sh.",
            file=sys.stderr,
        )
    return folder


def env_dir(root: Path = ROOT) -> Path:
    """Returns `WEAVON_ENV`, or the `env` folder beside the main clone. An empty value acts as unset."""
    return Path(os.environ["WEAVON_ENV"]) if os.environ.get("WEAVON_ENV") else _default_env_dir(root)


def datapack_dir(root: Path = ROOT) -> Path:
    """Returns `WEAVON_DATA_DIR`, or the `datapack` folder of `env_dir()`."""
    return Path(os.environ["WEAVON_DATA_DIR"]) if os.environ.get("WEAVON_DATA_DIR") else env_dir(root) / "datapack"


def cache_dir(root: Path = ROOT) -> Path:
    """Returns `WEAVON_CACHE`, or the `cache` folder of `env_dir()`."""
    return Path(os.environ["WEAVON_CACHE"]) if os.environ.get("WEAVON_CACHE") else env_dir(root) / "cache"
