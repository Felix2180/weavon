"""Tests for scripts/ci_retry.py with the job and annotation shapes of real CI runs."""

from __future__ import annotations

import contextlib
import io
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import ci_retry  # noqa: E402

REPO = "owner/weavon"
NOT_ACQUIRED = {
    "annotation_level": "failure",
    "message": "The job was not acquired by Runner of type hosted even after multiple attempts",
}
QUEUE_NOTICE = {
    "annotation_level": "notice",
    "message": "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.",
}
TEST_FAILURE = {"annotation_level": "failure", "message": "Process completed with exit code 1."}


def run(run_id=10, attempt=1, created="2026-12-08T08:31:00Z", branch="fix-quotes", repository="fork/weavon"):
    return {
        "id": run_id,
        "run_attempt": attempt,
        "workflow_id": 7,
        "head_branch": branch,
        "event": "pull_request",
        "head_repository": {"full_name": repository},
        "created_at": created,
    }


def job(job_id, name, conclusion):
    return {"id": job_id, "name": name, "conclusion": conclusion}


JOBS = [
    job(1, "check", "success"),
    job(2, "platform (ubuntu-22.04)", "success"),
    job(3, "platform (macos-15)", "cancelled"),
]


class FakeGitHub:
    def __init__(self, this_run, jobs, annotations, branch_runs=None):
        self.run = this_run
        self.paths = {
            f"repos/{REPO}/actions/runs/{this_run['id']}": this_run,
            f"repos/{REPO}/actions/runs/{this_run['id']}/attempts/{this_run['run_attempt']}/jobs?per_page=100": {"jobs": jobs},
        }
        for job_id, items in annotations.items():
            self.paths[f"repos/{REPO}/check-runs/{job_id}/annotations"] = items
        self.branch_runs = branch_runs if branch_runs is not None else [this_run]
        self.reruns = []

    def api(self, path):
        if path.startswith(f"repos/{REPO}/actions/workflows/7/runs?"):
            return {"workflow_runs": self.branch_runs}
        return self.paths[path]

    def main(self):
        with contextlib.redirect_stdout(io.StringIO()) as out:
            code = ci_retry.main(["--repo", REPO, "--run", str(self.run["id"])], self.api, self.reruns.append)
        self.out = out.getvalue()
        return code


class RetryTests(unittest.TestCase):
    def test_a_job_that_no_runner_took_is_run_again(self):
        github = FakeGitHub(run(), JOBS, {3: [NOT_ACQUIRED, QUEUE_NOTICE]})
        self.assertEqual(github.main(), 0)
        self.assertEqual(github.reruns, [["gh", "run", "rerun", "10", "--failed", "--repo", REPO]])
        self.assertIn("no hosted runner took platform (macos-15)", github.out)

    def test_a_cancelled_job_without_the_annotation_is_not_run_again(self):
        # A newer push or a person cancelled the run: the job has no annotation.
        github = FakeGitHub(run(), JOBS, {3: []})
        github.main()
        self.assertEqual(github.reruns, [])

    def test_a_real_failure_next_to_a_lost_runner_is_not_run_again(self):
        jobs = [*JOBS[:2], job(3, "platform (macos-15)", "cancelled"), job(4, "dist-check", "failure")]
        github = FakeGitHub(run(), jobs, {3: [NOT_ACQUIRED], 4: [TEST_FAILURE]})
        github.main()
        self.assertEqual(github.reruns, [])

    def test_the_third_attempt_is_the_last(self):
        github = FakeGitHub(run(attempt=3), JOBS, {3: [NOT_ACQUIRED]})
        github.main()
        self.assertEqual(github.reruns, [])
        github = FakeGitHub(run(attempt=2), JOBS, {3: [NOT_ACQUIRED]})
        github.main()
        self.assertEqual(len(github.reruns), 1)

    def test_a_run_of_an_older_push_is_not_run_again(self):
        newer = run(run_id=11, created="2026-12-08T09:00:00Z")
        github = FakeGitHub(run(), JOBS, {3: [NOT_ACQUIRED]}, branch_runs=[newer, run()])
        github.main()
        self.assertEqual(github.reruns, [])

    def test_a_newer_run_of_another_fork_with_the_same_branch_name_does_not_count(self):
        other_fork = run(run_id=11, created="2026-12-08T09:00:00Z", repository="other/weavon")
        github = FakeGitHub(run(), JOBS, {3: [NOT_ACQUIRED]}, branch_runs=[other_fork, run()])
        github.main()
        self.assertEqual(len(github.reruns), 1)

    def test_a_run_that_passed_is_not_run_again(self):
        jobs = [job(1, "check", "success"), job(2, "platform (macos-15)", "success")]
        github = FakeGitHub(run(), jobs, {})
        github.main()
        self.assertEqual(github.reruns, [])


if __name__ == "__main__":
    unittest.main()
