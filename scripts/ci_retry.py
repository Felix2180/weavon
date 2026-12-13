"""Re-runs a CI run that failed only because no hosted runner took a job.

GitHub cancels a job when no hosted runner takes it, with the annotation
"The job was not acquired by Runner of type hosted even after multiple
attempts". The author of a pull request from a fork cannot re-run
the job. The workflow `.github/workflows/ci-retry.yml` runs this script after
each CI run that did not pass. The script re-runs the failed jobs when:

- each job that failed or was cancelled has that annotation,
- the run is the newest CI run of its branch, so a re-run does not cancel the
  run of a newer push, and
- the run has had fewer than MAX_ATTEMPTS attempts.

A job that failed for another reason, or that a person or a newer push
cancelled, has no such annotation, so the script does nothing.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
import urllib.parse
from collections.abc import Callable

RUNNER_NOT_ACQUIRED = "The job was not acquired by Runner of type hosted"
MAX_ATTEMPTS = 3
NOT_PASSED = {"failure", "cancelled", "timed_out", "startup_failure"}


def runner_lost(annotations: list[dict]) -> bool:
    return any(RUNNER_NOT_ACQUIRED in str(annotation.get("message", "")) for annotation in annotations)


def is_newest(run: dict, runs: list[dict]) -> bool:
    """True when no other run of the same workflow, branch, event and head repository started later."""

    def key(item: dict) -> tuple:
        repository = (item.get("head_repository") or {}).get("full_name")
        return item.get("workflow_id"), item.get("head_branch"), item.get("event"), repository

    return not any(
        other["id"] != run["id"] and key(other) == key(run) and other["created_at"] > run["created_at"] for other in runs
    )


def retry_reason(run: dict, runs: list[dict], jobs: list[dict], annotations: dict[int, list[dict]]) -> str | None:
    """Why to re-run the failed jobs of `run`, or None."""
    if run.get("run_attempt", 1) >= MAX_ATTEMPTS:
        return None
    failed = [job for job in jobs if job.get("conclusion") in NOT_PASSED]
    if not failed or not all(runner_lost(annotations.get(job["id"], [])) for job in failed):
        return None
    if not is_newest(run, runs):
        return None
    names = ", ".join(job["name"] for job in failed)
    return f"no hosted runner took {names}"


def gh_api(path: str) -> dict | list:
    out = subprocess.run(["gh", "api", path], check=True, capture_output=True, text=True).stdout
    return json.loads(out)


def gh_rerun(argv: list[str]) -> None:
    subprocess.run(argv, check=True)


def main(
    argv: list[str] | None = None,
    api: Callable[[str], dict | list] = gh_api,
    rerun: Callable[[list[str]], None] = gh_rerun,
) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--repo", required=True, help="owner/name")
    parser.add_argument("--run", required=True, type=int, help="the id of the CI run")
    args = parser.parse_args(argv)
    run = api(f"repos/{args.repo}/actions/runs/{args.run}")
    attempt = run.get("run_attempt", 1)
    jobs = api(f"repos/{args.repo}/actions/runs/{args.run}/attempts/{attempt}/jobs?per_page=100")["jobs"]
    annotations = {
        job["id"]: api(f"repos/{args.repo}/check-runs/{job['id']}/annotations")
        for job in jobs
        if job.get("conclusion") in NOT_PASSED
    }
    branch_runs = api(
        f"repos/{args.repo}/actions/workflows/{run['workflow_id']}/runs"
        f"?branch={urllib.parse.quote(run['head_branch'], safe='')}&event={run['event']}&per_page=100"
    )["workflow_runs"]
    reason = retry_reason(run, branch_runs, jobs, annotations)
    if reason is None:
        print(f"ci-retry: run {args.run} attempt {attempt}: no re-run")
        return 0
    print(f"ci-retry: run {args.run} attempt {attempt}: re-run the failed jobs ({reason})")
    rerun(["gh", "run", "rerun", str(args.run), "--failed", "--repo", args.repo])
    return 0


if __name__ == "__main__":
    sys.exit(main())
