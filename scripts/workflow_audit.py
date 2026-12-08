"""The structural audit of the GitHub workflows for the unified gate.

The audit reads each workflow with `workflow_yaml` and checks its structure:

- each required gate call (for example `--profile ci` in ci.yml) is a step that
  runs only `python -B scripts/gate.py ...`;
- no gate step and no job of a required gate step has `if:` or
  `continue-on-error:`, so nothing can turn the gate off;
- a workflow with a pull_request trigger has the exact concurrency setting
  below, so a push to main never shares a group with a different push.
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from pathlib import Path

import workflow_yaml

# One plain gate call: arguments and "$VARIABLE" values, no shell operator that
# could change the exit code (`|| true`, `;`, `&`, a pipe, a redirect, `$(...)`).
GATE_CALL = re.compile(r"""^python3? -B scripts/gate\.py(?:\s+(?:[\w./=:+-]+|"\$\{?\w+\}?"))*$""")

# Each push gets its own group (its commit), so GitHub never drops a pending
# run of main. A new push to a pull request cancels the older run of that pull request.
CONCURRENCY_GROUP = (
    "${{ github.workflow }}-${{ github.event_name == 'pull_request' "
    "&& format('pr-{0}', github.event.pull_request.number) || github.sha }}"
)
CONCURRENCY_CANCEL = "${{ github.event_name == 'pull_request' }}"


@dataclass(frozen=True)
class Step:
    workflow: str
    job: str
    index: int
    data: dict

    @property
    def label(self) -> str:
        name = self.data.get("name") or self.data.get("uses") or f"step {self.index + 1}"
        return f"{self.workflow} job {self.job!r} step {name!r}"


def run_commands(run: str) -> list[str]:
    """The command lines of a `run:` script: continuations joined, blank and comment lines removed."""
    joined = re.sub(r"\\\n\s*", " ", run)
    return [line.strip() for line in joined.splitlines() if line.strip() and not line.strip().startswith("#")]


def is_gate_step(step: Step) -> bool:
    run = step.data.get("run")
    return isinstance(run, str) and "scripts/gate.py" in run


def load(path: Path, rel: str, problems: list[str]) -> dict | None:
    try:
        data = workflow_yaml.loads(path.read_text(encoding="utf-8"))
    except (OSError, workflow_yaml.WorkflowYamlError) as error:
        problems.append(f"{rel}: cannot read the workflow: {error}")
        return None
    if not isinstance(data, dict) or not isinstance(data.get("jobs"), dict):
        problems.append(f"{rel}: the workflow has no jobs mapping")
        return None
    return data


def steps_of(rel: str, data: dict, problems: list[str]) -> list[Step]:
    steps: list[Step] = []
    for job_id, job in data["jobs"].items():
        if not isinstance(job, dict):
            problems.append(f"{rel}: job {job_id!r} is not a mapping")
            continue
        for index, step in enumerate(job.get("steps") or []):
            if not isinstance(step, dict):
                problems.append(f"{rel}: job {job_id!r} step {index + 1} is not a mapping")
                continue
            steps.append(Step(rel, job_id, index, step))
    return steps


def triggers(data: dict) -> set[str]:
    on = data.get("on")
    if isinstance(on, str):
        return {on}
    if isinstance(on, list):
        return {str(item) for item in on}
    if isinstance(on, dict):
        return set(on)
    return set()


def audit_concurrency(rel: str, data: dict, problems: list[str]) -> None:
    if not triggers(data) & {"pull_request", "pull_request_target"}:
        return
    concurrency = data.get("concurrency")
    if not isinstance(concurrency, dict):
        problems.append(f"{rel}: a pull_request workflow must define a concurrency mapping")
        return
    if concurrency.get("group") != CONCURRENCY_GROUP:
        problems.append(
            f"{rel}: the concurrency group must be exactly {CONCURRENCY_GROUP!r}, got {concurrency.get('group')!r}"
        )
    if concurrency.get("cancel-in-progress") != CONCURRENCY_CANCEL:
        problems.append(
            f"{rel}: cancel-in-progress must be exactly {CONCURRENCY_CANCEL!r}, got {concurrency.get('cancel-in-progress')!r}"
        )


def audit_gate_steps(
    rel: str,
    data: dict,
    steps: list[Step],
    required: tuple[str, ...],
    problems: list[str],
) -> None:
    found: set[str] = set()
    for step in steps:
        if not is_gate_step(step):
            continue
        commands = run_commands(step.data["run"])
        if len(commands) != 1 or not GATE_CALL.match(commands[0]):
            problems.append(f"{step.label}: a gate step must run only `python -B scripts/gate.py ...`, got {commands!r}")
            continue
        for key in ("if", "continue-on-error"):
            if key in step.data:
                problems.append(f"{step.label}: a gate step must not have `{key}:`")
        job = data["jobs"][step.job]
        if "continue-on-error" in job:
            problems.append(f"{step.label}: the job of a gate step must not have `continue-on-error:`")
        call = f" {commands[0]} "
        for token in required:
            if f" {token} " in call:
                found.add(token)
                if "if" in job:
                    problems.append(f"{step.label}: the job of the required gate call {token!r} must not have `if:`")
    for token in required:
        if token not in found:
            problems.append(f"{rel}: missing required gate call {token!r}")


def audit_workflow(root: Path, rel: str, required: tuple[str, ...]) -> list[str]:
    problems: list[str] = []
    data = load(root / rel, rel, problems)
    if data is None:
        return problems
    steps = steps_of(rel, data, problems)
    audit_concurrency(rel, data, problems)
    audit_gate_steps(rel, data, steps, required, problems)
    return problems
