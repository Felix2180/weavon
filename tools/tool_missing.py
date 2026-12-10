"""One way for a check tool to say that a program it needs is missing.

A check tool exits with EXIT_TOOL_MISSING when a program is not on PATH. The tool does not
report a failure of its rule, because the rule did not run. `scripts/gate.py` reads this code as a skip.
"""

from __future__ import annotations

import subprocess
from typing import Callable, TypeVar

EXIT_TOOL_MISSING = 77

T = TypeVar("T")


class ToolMissing(Exception):
    """A program that a rule needs is not on PATH. The message is one line."""

    def __init__(self, detail: str, rule: str | None = None) -> None:
        self.detail = detail
        self.rule = rule
        super().__init__(f"rule {rule} did not run ({detail})" if rule else detail)

    def for_rule(self, rule: str) -> ToolMissing:
        return ToolMissing(self.detail, self.rule or rule)


def run(argv: list[str], **kwargs) -> subprocess.CompletedProcess:
    """`subprocess.run`, with a missing program raised as ToolMissing."""
    try:
        return subprocess.run(argv, **kwargs)
    except FileNotFoundError as error:
        if error.filename != argv[0]:
            raise
        raise ToolMissing(f"{argv[0]} is not on PATH") from error


def run_rule(rule: str, check: Callable[..., T], *args) -> T:
    """Call `check`. A ToolMissing that it raises names `rule`."""
    try:
        return check(*args)
    except ToolMissing as error:
        raise error.for_rule(rule) from None
