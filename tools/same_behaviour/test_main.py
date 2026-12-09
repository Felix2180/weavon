import contextlib
import io
import os
import subprocess
import tempfile
import threading
import time
import types
import unittest
from pathlib import Path
from unittest import mock

import same_behaviour
from sides import KitError, checkouts, disk_usage, entries, exclusive


def part(name, found=(), action=None):
    def run(sides, crates):
        if action:
            action(sides)
        return list(found)

    return types.SimpleNamespace(NAME=name, run=run)


class Repository(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.addCleanup(self.folder.cleanup)
        self.repo = Path(self.folder.name) / "repo"
        self.kit = Path(self.folder.name) / "kit"
        self.target = Path(self.folder.name) / "target"
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)
        for message in ("one", "two"):
            (self.repo / "file").write_text(message, encoding="utf-8")
            self.git("add", "file")
            self.git("-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", message)

    def git(self, *args):
        subprocess.run(["git", "-C", str(self.repo), *args], check=True, capture_output=True)

    def main(self, parts, *args, **options):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = same_behaviour.main(["HEAD~1", "HEAD", *args], parts, self.repo, self.kit, self.target, **options)
        return code, out.getvalue().splitlines(), err.getvalue()

    def run_folders(self):
        return sorted(self.kit.glob("run-*"))


class Comparison(Repository):
    def test_checkouts_hold_both_commits(self):
        with checkouts("HEAD~1", "HEAD", self.repo, self.kit, self.target) as sides:
            self.assertEqual((sides.base.root / "file").read_text(), "one")
            self.assertEqual((sides.head.root / "file").read_text(), "two")

    def test_the_same_commit_is_one_side(self):
        with checkouts("HEAD", "HEAD", self.repo, self.kit, self.target) as sides:
            self.assertIs(sides.base, sides.head)

    def test_no_difference_prints_the_last_line_and_exits_0(self):
        code, lines, _ = self.main({"a": part("a"), "b": part("b")})
        self.assertEqual((code, lines), (0, ["same-behaviour: 0 differences"]))

    def test_differences_are_listed_and_exit_1(self):
        code, lines, _ = self.main({"a": part("a", ["a: x"]), "b": part("b", ["b: y"])})
        self.assertEqual((code, lines), (1, ["a: x", "b: y", "same-behaviour: 2 differences"]))

    def test_parts_option_runs_only_the_named_parts(self):
        code, lines, _ = self.main({"a": part("a", ["a: x"]), "b": part("b")}, "--parts", "b")
        self.assertEqual((code, lines), (0, ["same-behaviour: 0 differences"]))

    def test_unknown_part_is_refused(self):
        with self.assertRaises(SystemExit) as stop, contextlib.redirect_stderr(io.StringIO()):
            self.main({"a": part("a")}, "--parts", "z")
        self.assertEqual(stop.exception.code, 2)


class KitFolder(Repository):
    def leave_files(self, sides):
        (sides.run_dir / "report.json").write_text("{}", encoding="utf-8")
        tempfile.mkdtemp()
        self.seen = sides

    def test_run_folder_is_deleted_after_a_run_and_the_worktrees_stay(self):
        code, _, _ = self.main({"a": part("a", action=self.leave_files)})
        self.assertEqual(code, 0)
        self.assertFalse(self.seen.run_dir.exists())
        self.assertEqual(self.run_folders(), [])
        self.assertTrue((self.kit / "base" / "file").is_file())
        self.assertEqual(list(self.seen.run_dir.parent.glob("run-*")), [])

    def test_run_folder_is_deleted_after_a_part_cannot_run(self):
        def fail(sides):
            self.leave_files(sides)
            raise KitError("no tool")

        code, lines, _ = self.main({"a": part("a", action=fail)})
        self.assertEqual((code, lines), (2, []))
        self.assertEqual(self.run_folders(), [])

    def test_run_folder_is_deleted_after_a_crash(self):
        def crash(sides):
            self.leave_files(sides)
            raise RuntimeError("crash")

        with self.assertRaises(RuntimeError):
            self.main({"a": part("a", action=crash)})
        self.assertEqual(self.run_folders(), [])

    def test_the_next_run_uses_the_same_folders_and_removes_a_run_left_by_a_killed_run(self):
        self.main({"a": part("a", action=lambda sides: setattr(self, "first", sides.base.root))})
        (self.kit / "run-killed").mkdir()
        (self.kit / "run-killed" / "big").write_text("x", encoding="utf-8")
        self.main({"a": part("a", action=lambda sides: setattr(self, "second", sides.base.root))})
        self.assertEqual(self.first, self.second)
        self.assertEqual(self.run_folders(), [])
        kept = sorted(path.name for path in self.kit.iterdir() if not path.name.startswith("."))
        self.assertEqual(kept, ["base", "head", "lock"])

    def test_temporary_files_go_to_the_run_folder_and_the_setting_returns(self):
        before = os.environ.get("TMPDIR"), tempfile.gettempdir()
        inside = []
        self.main({"a": part("a", action=lambda sides: inside.append((os.environ["TMPDIR"], tempfile.gettempdir(), sides.run_dir)))})
        self.assertEqual(inside[0][0], str(inside[0][2]))
        self.assertEqual(inside[0][1], str(inside[0][2]))
        self.assertEqual((os.environ.get("TMPDIR"), tempfile.gettempdir()), before)

    def test_the_run_prints_the_space_of_the_kit_folder(self):
        _, _, err = self.main({"a": part("a")})
        self.assertIn("The run folder is deleted.", err)
        self.assertIn(str(self.target), err)
        self.assertGreater(disk_usage(self.kit), 0)

    def test_clean_deletes_the_worktrees_and_the_target_and_keeps_the_lock(self):
        self.main({"a": part("a")})
        (self.kit / "._base").write_bytes(b"companion")
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            self.assertEqual(same_behaviour.main(["--clean"], {}, self.repo, self.kit, self.target), 0)
        self.assertEqual(sorted(path.name for path in self.kit.iterdir()), ["lock"])
        self.assertFalse(self.target.exists())
        self.assertIn("--clean deleted", err.getvalue())


class Entries(unittest.TestCase):
    def test_a_folder_listing_has_no_hidden_file_and_no_companion_file_of_macos(self):
        with tempfile.TemporaryDirectory() as folder:
            for name in ("b", "a", "._a", ".hidden", "run-1", "._run-1"):
                (Path(folder) / name).write_bytes(b"x")
            self.assertEqual([path.name for path in entries(folder)], ["a", "b", "run-1"])
            self.assertEqual([path.name for path in entries(folder, "run-*")], ["run-1"])


class TargetLimit(Repository):
    MEBIBYTE = 2**20

    def fill_target(self, mebibytes):
        self.target.mkdir(parents=True)
        (self.target / "old-output").write_bytes(b"x" * mebibytes * self.MEBIBYTE)

    def test_a_target_above_the_limit_is_deleted_at_the_start_and_the_run_ends_right(self):
        self.fill_target(3)
        seen = []
        code, lines, err = self.main(
            {"a": part("a", action=lambda sides: seen.append((self.target / "old-output").exists()))},
            target_limit=self.MEBIBYTE,
        )
        self.assertEqual((code, lines), (0, ["same-behaviour: 0 differences"]))
        self.assertEqual(seen, [False])
        self.assertIn("above the limit", err)

    def test_a_target_that_the_kit_cannot_delete_stops_the_run_with_a_message(self):
        self.fill_target(3)
        with mock.patch("sides.shutil.rmtree", side_effect=OSError("permission denied")):
            code, lines, err = self.main({"a": part("a")}, target_limit=self.MEBIBYTE)
        self.assertEqual((code, lines), (2, []))
        self.assertIn("cannot delete it: permission denied", err)

    def test_a_target_inside_the_limit_stays(self):
        self.fill_target(1)
        code, _, err = self.main({"a": part("a")}, target_limit=4 * self.MEBIBYTE)
        self.assertEqual(code, 0)
        self.assertTrue((self.target / "old-output").exists())
        self.assertNotIn("above the limit", err)

    def test_a_run_that_waits_for_the_lock_deletes_nothing_until_it_has_the_lock(self):
        self.fill_target(3)
        self.kit.mkdir(parents=True)
        waiting = threading.Thread(target=self.enter_and_leave)
        with exclusive(self.kit / "lock"):
            waiting.start()
            time.sleep(1)
            self.assertTrue((self.target / "old-output").exists())
        waiting.join(30)
        self.assertFalse(waiting.is_alive())
        self.assertFalse((self.target / "old-output").exists())

    def enter_and_leave(self):
        with checkouts("HEAD~1", "HEAD", self.repo, self.kit, self.target, target_limit=self.MEBIBYTE):
            pass


if __name__ == "__main__":
    unittest.main()
