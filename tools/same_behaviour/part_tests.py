"""Part `tests` checks that each test target gives the same counts and failing tests on both sides."""

import queue
import re
import subprocess
import threading
import time
from typing import NamedTuple

from sides import COMMAND_SECONDS, KitError, start_in_own_group, stop, tail

NAME = "tests"
TEST_BINARY_SECONDS = 1800

RUNNING = re.compile(r"^\s+Running (?P<label>.+?) \((?P<path>[^)]+)\)\s*$")
DOCTEST = re.compile(r"^\s+Doc-tests (?P<crate>\S+)\s*$")
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored;")
FAILED = re.compile(r"^test (\S+) \.\.\. FAILED")
FINISHED = re.compile(r"^test (\S+) \.\.\. ")
SLOW = re.compile(r"^test (\S+) has been running for over \d+ seconds")
HASH = re.compile(r"-[0-9a-f]{16}(\.exe)?$")


class Counts(NamedTuple):
    passed: int
    failed: int
    ignored: int
    failures: tuple


def target_of(line):
    if running := RUNNING.match(line):
        return f"{HASH.sub('', running['path'].rsplit('/', 1)[-1])} {running['label']}"
    if doctest := DOCTEST.match(line):
        return f"doc-tests {doctest['crate']}"
    return None


def parse(text):
    results = {}
    target = None
    failures = []
    for line in text.splitlines():
        if started := target_of(line):
            target, failures = started, []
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


def cargo_test(side, selection, binary_seconds):
    process = start_in_own_group(
        ["cargo", "test", "--no-fail-fast", *selection],
        cwd=side.root, env=side.env(), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        text=True, errors="replace",
    )
    lines = queue.Queue()

    def read():
        for line in process.stdout:
            lines.put(line)
        lines.put(None)

    reader = threading.Thread(target=read, daemon=True)
    reader.start()
    output, binary, slow = [], "cargo before the first test binary", set()
    limit = COMMAND_SECONDS
    deadline = time.monotonic() + limit
    try:
        while True:
            try:
                line = lines.get(timeout=1)
            except queue.Empty:
                if time.monotonic() > deadline:
                    raise KitError(
                        f"tests: {binary} ran longer than {limit} s on {side.role}, and the kit stopped it. "
                        f"Tests still running: {', '.join(sorted(slow)) or 'none reported'}.\n{tail(''.join(output))}"
                    ) from None
                continue
            if line is None:
                break
            output.append(line)
            if started := target_of(line):
                binary, slow, limit = started, set(), binary_seconds
                deadline = time.monotonic() + limit
            elif reported := SLOW.match(line):
                slow.add(reported[1])
            elif finished := FINISHED.match(line):
                slow.discard(finished[1])
    finally:
        stop(process)
        reader.join()
        process.stdout.close()
    return "".join(output)


def run_side(side, crates, binary_seconds=TEST_BINARY_SECONDS):
    selection = [arg for name in crates for arg in ("-p", name)] if crates else ["--workspace"]
    text = cargo_test(side, selection, binary_seconds)
    results = parse(text)
    if not results:
        return None, f"tests: cargo test gives no result on {side.role}:\n{tail(text)}"
    return results, None


def run(sides, crates):
    base, problem = run_side(sides.base, crates)
    head, head_problem = (base, problem) if sides.head is sides.base else run_side(sides.head, crates)
    problems = [text for text in (problem, head_problem) if text]
    return problems if problems else compare(base, head)
