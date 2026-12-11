from __future__ import annotations

import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from collections import Counter
from pathlib import Path

from support import RECIPES, live, weavon_bin, write_launcher

HOT_FOLDER = RECIPES / "hot_folder.py"
FILES = 100
KILL_AT = 50

STUB = """
import os, sys, time
args = sys.argv[1:]
source, output = args[0], args[args.index("-o") + 1]
text = open(source, encoding="utf-8").read()
with open(os.environ["STUB_LOG"], "a", encoding="utf-8") as log:
    log.write(text.splitlines()[0] + "\\n")
if "PLANTED-FAILURE" in text:
    sys.exit("stub: planted failure")
if "PLANTED-BYTES" in text:
    sys.stderr.buffer.write(b"stub: \\xff\\xfe is not UTF-8\\n")
    sys.exit(1)
if "PLANTED-SLOW" in text and os.environ.get("STUB_SLOW"):
    time.sleep(30)
with open(output, "w", encoding="utf-8") as out:
    out.write("converted\\n")
    out.flush()
    time.sleep(0.02)
    out.write(text)
"""


def document(index: int) -> str:
    return f"# Document {index:03d}\n\n" + "Some text of the body.\n" * 40 + f"\nEND-{index:03d}\n"


def write_slowly(path: Path, text: str) -> None:
    third = len(text) // 3
    with path.open("w", encoding="utf-8") as handle:
        for part in (text[:third], text[third : 2 * third], text[2 * third :]):
            handle.write(part)
            handle.flush()
            time.sleep(0.02)


def journal(outbox: Path) -> list[dict]:
    path = outbox / ".hot-folder" / "journal.jsonl"
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines()]


def kill(proc: subprocess.Popen) -> None:
    if os.name == "nt":
        proc.kill()
    else:
        os.killpg(proc.pid, signal.SIGKILL)
    proc.wait()


class HotFolderCase(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-hot-folder-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.inbox = self.root / "inbox"
        self.outbox = self.root / "outbox"
        self.inbox.mkdir()
        self.log = self.root / "stub.log"
        self.stub = write_launcher(self.root, "stub-weavon", STUB)
        self.env = {**os.environ, "STUB_LOG": str(self.log)}

    def argv(self, weavon: str, to: str, *extra: str) -> list[str]:
        return [
            sys.executable, "-B", str(HOT_FOLDER), str(self.inbox), str(self.outbox),
            "--to", to, "--weavon", weavon, "--settle", "0.3", "--poll", "0.05", *extra,
        ]

    def once(self, weavon: str | None = None, to: str = "txt", *extra: str, env: dict | None = None) -> subprocess.CompletedProcess:
        return subprocess.run(
            self.argv(weavon or str(self.stub), to, "--once", *extra),
            env=env or self.env, capture_output=True, text=True, timeout=600, stdin=subprocess.DEVNULL,
        )

    def drop_last_journal_line(self) -> None:
        path = self.outbox / ".hot-folder" / "journal.jsonl"
        lines = path.read_text(encoding="utf-8").splitlines()
        path.write_text("\n".join(lines[:-1]) + "\n", encoding="utf-8")

    def stub_runs(self) -> Counter:
        return Counter(self.log.read_text(encoding="utf-8").splitlines()) if self.log.exists() else Counter()

    def kill_at_50_and_restart(self, weavon: str, to: str, check_output) -> dict:
        texts = {f"doc{i:03d}.md": document(i) for i in range(FILES)}
        writer = threading.Thread(target=lambda: [write_slowly(self.inbox / n, t) for n, t in texts.items()])
        daemon = subprocess.Popen(
            self.argv(weavon, to), env=self.env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
            stdin=subprocess.DEVNULL, start_new_session=os.name != "nt",
        )
        writer.start()
        outputs = lambda: sorted(self.outbox.glob(f"*.{to}")) if self.outbox.is_dir() else []
        deadline = time.monotonic() + 300
        while len(outputs()) < KILL_AT and daemon.poll() is None and time.monotonic() < deadline:
            time.sleep(0.005)
        if daemon.poll() is not None:
            self.fail(f"the hot folder stopped: {daemon.stderr.read().decode(errors='replace')}")
        kill(daemon)
        daemon.stderr.close()
        at_kill = len(outputs())
        writer.join()
        restart = self.once(weavon, to)
        self.assertEqual(restart.returncode, 0, restart.stderr)

        records = journal(self.outbox)
        done = Counter(r["key"] for r in records if r["state"] == "done")
        starts = Counter(r["key"] for r in records if r["state"] == "start")
        self.assertGreaterEqual(at_kill, KILL_AT)
        self.assertLess(at_kill, FILES)
        self.assertEqual(len(done), FILES)
        self.assertEqual([k for k, n in done.items() if n > 1], [], "a job finished twice")
        self.assertLessEqual(sum(n - 1 for n in starts.values()), 1, "more than the open job started again")
        self.assertEqual(sorted(p.name for p in outputs()), sorted(n.replace(".md", f".{to}") for n in texts))
        for name, text in texts.items():
            check_output(self.outbox / name.replace(".md", f".{to}"), text)
        return {"outputs at kill": at_kill, "jobs started again": sum(n - 1 for n in starts.values())}

    def test_kill_at_file_50_and_restart_converts_each_file_once(self) -> None:
        def complete(path: Path, text: str) -> None:
            self.assertEqual(path.read_text(encoding="utf-8"), "converted\n" + text)

        result = self.kill_at_50_and_restart(str(self.stub), "txt", complete)
        runs = self.stub_runs()
        self.assertEqual(len(runs), FILES)
        self.assertLessEqual(sum(n - 1 for n in runs.values()), result["jobs started again"])

    @live
    def test_live_kill_at_file_50_and_restart_converts_each_file_once(self) -> None:
        def complete(path: Path, text: str) -> None:
            html = path.read_text(encoding="utf-8")
            self.assertIn(text.splitlines()[0][2:], html)
            self.assertIn(text.strip().splitlines()[-1], html)

        result = self.kill_at_50_and_restart(weavon_bin(), "html", complete)
        print(f"\nlive hot folder: {result}", file=sys.stderr)

    def test_planted_failure_is_journaled_and_not_retried(self) -> None:
        (self.inbox / "good.md").write_text("# Good\n", encoding="utf-8")
        (self.inbox / "bad.md").write_text("# Bad\n\nPLANTED-FAILURE\n", encoding="utf-8")
        first = self.once()
        self.assertEqual(first.returncode, 1)
        self.assertIn("failed bad.md", first.stderr)
        self.assertTrue((self.outbox / "good.txt").is_file())
        self.assertFalse((self.outbox / "bad.txt").exists())
        states = {r["input"]: r["state"] for r in journal(self.outbox)}
        self.assertEqual(states, {"good.md": "done", "bad.md": "failed"})
        lines = len(journal(self.outbox))
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual(len(journal(self.outbox)), lines)

    def test_changed_content_is_a_new_job_and_same_content_is_not(self) -> None:
        source = self.inbox / "a.md"
        source.write_text("# One\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual(self.once().returncode, 0)
        source.write_text("# Two\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual(self.stub_runs(), Counter({"# One": 1, "# Two": 1}))
        self.assertEqual((self.outbox / "a.txt").read_text(encoding="utf-8"), "converted\n# Two\n")

    def test_open_job_with_a_published_output_runs_again(self) -> None:
        (self.inbox / "a.md").write_text("# A\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        self.drop_last_journal_line()
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual(self.stub_runs(), Counter({"# A": 2}))
        self.assertEqual(journal(self.outbox)[-1]["state"], "done")
        self.assertEqual((self.outbox / "a.txt").read_text(encoding="utf-8"), "converted\n# A\n")

    def test_open_job_with_no_output_runs_again(self) -> None:
        (self.inbox / "a.md").write_text("# A\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        self.drop_last_journal_line()
        (self.outbox / "a.txt").unlink()
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual(self.stub_runs(), Counter({"# A": 2}))
        self.assertEqual((self.outbox / "a.txt").read_text(encoding="utf-8"), "converted\n# A\n")

    def test_open_job_is_not_closed_when_an_older_output_was_deleted(self) -> None:
        source = self.inbox / "a.md"
        source.write_text("# One\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        source.write_text("# Two\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        self.drop_last_journal_line()
        (self.outbox / "a.txt").unlink()
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual((self.outbox / "a.txt").read_text(encoding="utf-8"), "converted\n# Two\n")

    def test_unreadable_input_fails_its_job_and_the_others_convert(self) -> None:
        bad = self.inbox / "bad.md"
        bad.write_text("# Bad\n", encoding="utf-8")
        bad.chmod(0)
        self.addCleanup(bad.chmod, 0o644)
        self.assertFalse(os.access(bad, os.R_OK), "this test needs a file that the user cannot read")
        (self.inbox / "good.md").write_text("# Good\n", encoding="utf-8")
        result = self.once()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        self.assertIn("failed bad.md", result.stderr)
        self.assertTrue((self.outbox / "good.txt").is_file())
        self.assertEqual({r["input"]: r["state"] for r in journal(self.outbox) if r["state"] != "start"}, {"bad.md": "retry", "good.md": "done"})

    def test_output_path_that_is_a_folder_fails_its_job_and_the_others_convert(self) -> None:
        (self.inbox / "a.md").write_text("# A\n", encoding="utf-8")
        (self.inbox / "b.md").write_text("# B\n", encoding="utf-8")
        (self.outbox / "a.txt").mkdir(parents=True)
        result = self.once()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        self.assertIn("failed a.md", result.stderr)
        self.assertEqual((self.outbox / "b.txt").read_text(encoding="utf-8"), "converted\n# B\n")
        (self.outbox / "a.txt").rmdir()
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual((self.outbox / "a.txt").read_text(encoding="utf-8"), "converted\n# A\n")

    def test_stderr_that_is_not_utf8_is_journaled(self) -> None:
        (self.inbox / "a.md").write_text("# A\n\nPLANTED-BYTES\n", encoding="utf-8")
        (self.inbox / "b.md").write_text("# B\n", encoding="utf-8")
        result = self.once()
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertNotIn("Traceback", result.stderr)
        failed = [r for r in journal(self.outbox) if r["state"] == "failed"]
        self.assertEqual([r["input"] for r in failed], ["a.md"])
        self.assertIn("\ufffd", failed[0]["error"])
        self.assertTrue((self.outbox / "b.txt").is_file())

    def test_missing_program_is_refused_before_any_job(self) -> None:
        (self.inbox / "a.md").write_text("# A\n", encoding="utf-8")
        result = self.once(str(self.root / "no-such-weavon"))
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn("no-such-weavon", result.stderr)
        self.assertFalse((self.outbox / ".hot-folder" / "journal.jsonl").exists())

    def test_timeout_is_tried_again_at_the_next_start(self) -> None:
        (self.inbox / "a.md").write_text("# A\n\nPLANTED-SLOW\n", encoding="utf-8")
        slow = self.once(None, "txt", "--timeout", "0.5", env={**self.env, "STUB_SLOW": "1"})
        self.assertEqual(slow.returncode, 1, slow.stderr)
        self.assertEqual(journal(self.outbox)[-1]["state"], "retry")
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual((self.outbox / "a.txt").read_text(encoding="utf-8"), "converted\n# A\n\nPLANTED-SLOW\n")

    def test_torn_last_journal_line_is_dropped(self) -> None:
        (self.inbox / "a.md").write_text("# A\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        with (self.outbox / ".hot-folder" / "journal.jsonl").open("a", encoding="utf-8") as handle:
            handle.write('{"key": "torn')
        (self.inbox / "b.md").write_text("# B\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual(sorted(r["input"] for r in journal(self.outbox) if r["state"] == "done"), ["a.md", "b.md"])

    def test_temporary_and_hidden_names_are_not_taken(self) -> None:
        for name in (".a.md", "b.md.part", "c.md.tmp", "d.md~"):
            (self.inbox / name).write_text("# Hidden\n", encoding="utf-8")
        self.assertEqual(self.once().returncode, 0)
        self.assertEqual(self.stub_runs(), Counter())

    def test_a_second_process_on_the_same_outbox_is_refused(self) -> None:
        daemon = subprocess.Popen(self.argv(str(self.stub), "txt"), env=self.env, stdin=subprocess.DEVNULL)
        self.addCleanup(lambda: (daemon.kill(), daemon.wait()))
        deadline = time.monotonic() + 30
        while not (self.outbox / ".hot-folder" / "journal.jsonl").exists() and time.monotonic() < deadline:
            time.sleep(0.02)
        second = self.once()
        self.assertEqual(second.returncode, 2)
        self.assertIn("holds the lock", second.stderr)


if __name__ == "__main__":
    unittest.main()
