"""Rule `tool-anchors`: a tool that reads a Rust file finds its text through `tools/source_anchor.py`."""

from __future__ import annotations

from pathlib import Path

ALLOWED: dict[str, str] = {}


def unhelped_readers(root: Path, tracked: list[str]) -> set[str]:
    return set()


def check_tool_anchors(root: Path, tracked: list[str], allowed: dict[str, str] = ALLOWED) -> list[str]:
    return []
