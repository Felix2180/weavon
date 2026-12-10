import os
import subprocess
import sys
import tempfile
import unittest
from array import array
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT / "tools/measure"), str(ROOT / "tools")]
import licence_scan
import paths

REFERENCE = " ".join(f"word{i}" for i in range(40))
TOOL = ROOT / "tools/measure/licence_scan.py"


def scan(cwd, *args, env=None):
    return subprocess.run([sys.executable, "-I", str(TOOL), "scan", *args], cwd=cwd, capture_output=True,
                          text=True, env=env)


def git(cwd, *args):
    subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", "-c", "core.hooksPath=/dev/null",
                    *args], cwd=cwd, check=True, capture_output=True)


class CommitHits(unittest.TestCase):
    def setUp(self):
        self.old_cwd = os.getcwd()
        self.dir = tempfile.TemporaryDirectory()
        self.repo = Path(self.dir.name)
        os.chdir(self.repo)
        git(self.repo, "init", "-q")
        self.index = {"ref": array("Q", sorted(licence_scan.shingle_hashes(REFERENCE)))}

    def tearDown(self):
        os.chdir(self.old_cwd)
        self.dir.cleanup()

    def commit(self, files, removed=()):
        for name in removed:
            git(self.repo, "rm", "-q", name)
        for name, text in files.items():
            path = self.repo / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
            git(self.repo, "add", name)
        git(self.repo, "commit", "-q", "-m", "c")
        return subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.repo, check=True,
                              capture_output=True, text=True).stdout.strip()

    def hits(self, sha):
        blobs = licence_scan.Blobs()
        try:
            return [hit.path for hit in licence_scan.commit_hits(blobs, [sha], self.index, set())]
        finally:
            blobs.close()

    def test_a_rename_adds_no_text(self):
        self.commit({"old/a.txt": f"randoc notes\n{REFERENCE}\nmore randoc text\n"})
        sha = self.commit({"new/a.txt": f"weavon notes\n{REFERENCE}\nmore weavon text\n"}, ["old/a.txt"])
        self.assertEqual(self.hits(sha), [])

    def test_a_rename_with_new_reference_text_is_a_hit(self):
        notes = " ".join(f"note{i}" for i in range(200))
        self.commit({"old/a.txt": notes})
        sha = self.commit({"new/a.txt": f"{notes} {REFERENCE}"}, ["old/a.txt"])
        self.assertIn(("new/a.txt", "old/a.txt"), licence_scan.changed_files(f"{sha}~1", sha))
        self.assertEqual(self.hits(sha), ["new/a.txt"])

    def test_a_new_file_is_a_hit(self):
        self.commit({"a.txt": "notes\n"})
        sha = self.commit({"b.txt": REFERENCE})
        self.assertEqual(self.hits(sha), ["b.txt"])

    def test_text_added_over_commits_under_the_limit_is_a_hit(self):
        self.commit({"a.txt": "notes\n"})
        git(self.repo, "update-ref", "refs/remotes/origin/main", "HEAD")
        words = REFERENCE.split()
        for end in (9, 11, 13):
            self.commit({"a.txt": "notes\n" + " ".join(words[:end]) + "\n"})
        index = Path(self.dir.name) / "licence-index"
        licence_scan.write_index(index, "ref", licence_scan.shingle_hashes(REFERENCE))
        result = scan(self.repo, "--index", str(index))
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertEqual([line.split("\t")[2] for line in result.stdout.splitlines() if line.startswith("HIT")],
                         ["a.txt"])


    def test_on_main_the_scan_reads_the_commit_that_landed(self):
        self.commit({"a.txt": "notes\n"})
        sha = self.commit({"b.txt": REFERENCE})
        git(self.repo, "update-ref", "refs/remotes/origin/main", sha)
        self.assertEqual(licence_scan.scan_commits(None, self.index, licence_scan.MIN_HITS), 1)

class IndexErrors(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.index = Path(self.dir.name) / "licence-index"
        self.repo = Path(self.dir.name) / "repo"
        self.repo.mkdir()
        git(self.repo, "init", "-q")
        git(self.repo, "commit", "-q", "--allow-empty", "-m", "c")
        git(self.repo, "update-ref", "refs/remotes/origin/main", "HEAD")

    def tearDown(self):
        self.dir.cleanup()

    def assertToolError(self):
        result = scan(self.repo, "--index", str(self.index))
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)

    def test_a_missing_index_is_a_tool_error(self):
        self.assertToolError()

    def test_an_index_folder_with_no_part_is_a_tool_error(self):
        self.index.mkdir()
        self.assertToolError()

    def test_an_empty_part_is_a_tool_error(self):
        licence_scan.write_index(self.index, "ref", licence_scan.shingle_hashes(REFERENCE))
        (self.index / "other.bin").write_bytes(b"")
        self.assertToolError()

    def test_a_truncated_part_is_a_tool_error(self):
        self.index.mkdir()
        (self.index / "ref.bin").write_bytes(b"\1" * 12)
        self.assertToolError()


class IndexLocation(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        top = Path(self.dir.name)
        self.env_dir = top / "workspace/env"
        main = top / "workspace/weavon"
        main.mkdir(parents=True)
        git(main, "init", "-q")
        git(main, "commit", "-q", "--allow-empty", "-m", "c")
        git(main, "update-ref", "refs/remotes/origin/main", "HEAD")
        self.worktree = top / "worktrees/name/weavon"
        git(main, "worktree", "add", "-q", "-b", "topic", str(self.worktree))
        (self.worktree / "tools/measure").mkdir(parents=True)
        (self.worktree / "tools/measure/licence_scan.py").write_text(TOOL.read_text(encoding="utf-8"))
        (self.worktree / "tools/paths.py").write_text((TOOL.parents[1] / "paths.py").read_text(encoding="utf-8"))
        (self.worktree / "copied.txt").write_text(REFERENCE)
        git(self.worktree, "add", "copied.txt")
        git(self.worktree, "commit", "-q", "-m", "c")
        self.env = {k: v for k, v in os.environ.items() if k != "WEAVON_ENV"}

    def tearDown(self):
        self.dir.cleanup()

    def scan(self):
        return subprocess.run([sys.executable, "-I", "tools/measure/licence_scan.py", "scan"], cwd=self.worktree,
                              capture_output=True, text=True, env=self.env)

    def test_the_index_next_to_the_main_clone_is_found(self):
        licence_scan.write_index(self.env_dir / "licence-index", "ref", licence_scan.shingle_hashes(REFERENCE))
        result = self.scan()
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("HIT\t", result.stdout)

    def test_a_lone_copy_of_the_file_runs(self):
        licence_scan.write_index(self.env_dir / "licence-index", "ref", licence_scan.shingle_hashes(REFERENCE))
        lone = Path(self.dir.name) / "lone"
        lone.mkdir()
        (lone / "licence_scan.py").write_text(TOOL.read_text(encoding="utf-8"))
        result = subprocess.run([sys.executable, "-I", str(lone / "licence_scan.py"), "scan"], cwd=self.worktree,
                                capture_output=True, text=True, env=self.env)
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("HIT\t", result.stdout)

    def test_the_lone_lookup_finds_the_folder_of_tools_paths(self):
        self.env_dir.mkdir(parents=True)
        with mock.patch.dict(os.environ, self.env, clear=True):
            self.assertEqual(licence_scan.env_dir(self.worktree), paths.env_dir(self.worktree))

    def test_no_index_names_the_variable(self):
        result = self.scan()
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn("WEAVON_ENV", result.stderr)


if __name__ == "__main__":
    unittest.main()
