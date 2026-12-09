"""Part `tests` checks that each test target gives the same counts and failing tests on both sides."""

import re
from typing import NamedTuple

from sides import tail

NAME = "tests"

RUNNING = re.compile(r"^\s+Running (?P<label>.+?) \((?P<path>[^)]+)\)\s*$")
DOCTEST = re.compile(r"^\s+Doc-tests (?P<crate>\S+)\s*$")
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;")
FAILED = re.compile(r"^test (\S+) \.\.\. FAILED")
HASH = re.compile(r"-[0-9a-f]{16}(\.exe)?$")


class Counts(NamedTuple):
    passed: int
    failed: int
    ignored: int
    failures: tuple


def parse(text):
    results = {}
    target = None
    failures = []
    for line in text.splitlines():
        running = RUNNING.match(line)
        doctest = DOCTEST.match(line)
        if running:
            binary = HASH.sub("", running["path"].rsplit("/", 1)[-1])
            target, failures = f"{binary} {running['label']}", []
        elif doctest:
            target, failures = f"doc-tests {doctest['crate']}", []
        elif FAILED.match(line):
            failures.append(FAILED.match(line)[1])
        elif target and (done := RESULT.match(line)):
            passed, failed, ignored = map(int, done.groups())
            results[target] = Counts(passed, failed, ignored, tuple(sorted(failures)))
            target = None
    return results


def compare(base, head):
    differences = []
    for target in sorted(set(base) | set(head)):
        if target not in head:
            differences.append(f"tests: target {target} runs on base only")
        elif target not in base:
            differences.append(f"tests: target {target} runs on head only")
        elif base[target][:3] != head[target][:3]:
            was, now = base[target], head[target]
            differences.append(
                f"tests: {target}: passed/failed/ignored {was.passed}/{was.failed}/{was.ignored} on base, "
                f"{now.passed}/{now.failed}/{now.ignored} on head"
            )
        elif base[target].failures != head[target].failures:
            differences.append(
                f"tests: {target}: failing tests differ: {base[target].failures} and {head[target].failures}"
            )
    return differences


def run_side(side, crates):
    selection = [arg for name in crates for arg in ("-p", name)] if crates else ["--workspace"]
    done = side.cargo(["test", "--no-fail-fast", *selection], check=False)
    results = parse(done.stdout)
    if not results:
        return None, f"tests: cargo test gives no result on {side.role}:\n{tail(done.stdout)}"
    return results, None


def run(sides, crates):
    base, problem = run_side(sides.base, crates)
    head, head_problem = (base, problem) if sides.head is sides.base else run_side(sides.head, crates)
    problems = [text for text in (problem, head_problem) if text]
    return problems if problems else compare(base, head)
