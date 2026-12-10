"""The exit code, the error and the process runner for a check that needs a program that is missing."""

from __future__ import annotations

import subprocess
from typing import Callable, TypeVar

EXIT_TOOL_MISSING = 77

T = TypeVar("T")


class ToolMissing(Exception):
    def __init__(self, detail: str, rule: str | None = None) -> None:
        detail = " ".join(detail.split())
        self.detail = detail
        self.rule = rule
        super().__init__(f"rule {rule} did not run ({detail})" if rule else detail)

    def for_rule(self, rule: str) -> ToolMissing:
        return ToolMissing(self.detail, self.rule or rule)


def run(argv: list[str], **kwargs) -> subprocess.CompletedProcess:
    try:
        return subprocess.run(argv, **kwargs)
    except FileNotFoundError as error:
        if error.filename != argv[0]:
            raise
        raise ToolMissing(f"{argv[0]} is not on PATH") from error


def run_rule(rule: str, check: Callable[..., T], *args) -> T:
    try:
        return check(*args)
    except ToolMissing as error:
        raise error.for_rule(rule) from None
