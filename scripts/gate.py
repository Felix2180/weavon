#!/usr/bin/env python3
"""Single unified verification gate for Weavon.

All local runs (`scripts/gate.sh`), measurement runs (`tools/measure/gate.py`),
and GitHub Actions workflows (`ci.yml`, `release.yml`, `publish.yml`, `pages.yml`)
call this module.

Adding a new check is one entry in `CHECKS`.

Usage:
    python3 -B scripts/gate.py [--profile NAME] [--check NAME ...] [--list]
    scripts/gate.sh [--update-spec] [gate.py options...]
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from dataclasses import dataclass, field
from enum import Enum
from pathlib import Path
from typing import Callable

ROOT = Path(__file__).resolve().parent.parent
if str(ROOT / "tools") not in sys.path:
    sys.path.insert(0, str(ROOT / "tools"))
import paths as repo_paths  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
import workflow_audit  # noqa: E402
PYTHON = sys.executable

ORACLE_REFERENCE = re.compile(
    r'WEAVON_ORACLE_PANDOC|pandoc-3\.1[34]-arm64|'
    r'Command\s*::\s*new\s*\(\s*(?:b?r#*|b)?"(?:[^"\n]*/)?pandoc"'
)
RUST_STRING_OR_COMMENT = re.compile(
    r'''\br(?P<hashes>#{0,255})"[\s\S]*?"(?P=hashes)|"(?:\\[\s\S]|[^"\\])*"|'''
    r'''\bbr(?P<byte_hashes>#{0,255})"[\s\S]*?"(?P=byte_hashes)|'(?:\\.|[^'\\\n])'|//[^\n]*|/\*'''
)
BLOCK_DELIMITER = re.compile(r"/\*|\*/")

EXPECTED_WEAVON_FEATURES = (
    "format-markdown",
    "format-html",
    "format-latex",
    "format-office",
    "format-epub",
    "format-xml",
    "format-academic",
    "format-wiki",
    "format-markup",
    "citeproc",
    "reader-pdf",
)

# Docs verified with `weavon fmt --check` (exact canonical bytes).
CANONICAL_FMT_DOCS = (
    "SECURITY.md",
    ".github/PULL_REQUEST_TEMPLATE.md",
)

# Tracked docs verified for round-trip AST preservation (`weavon fmt`).
# CODE_OF_CONDUCT.md is external Contributor Covenant text; docs/csl/author-date-behaviour.md
# is a generated probe report.
AST_FMT_SKIP = {
    "CODE_OF_CONDUCT.md",
    "docs/csl/author-date-behaviour.md",
}

RELEASE_BANNED_TERMS = re.compile(
    r"\b("
    r"print[- ]grade|hardened|hardening|ergonomics?|fidelity|"
    r"seamless(ly)?|revolutionary|revolutioni[sz]e|elevate[sd]?|blazing(ly)?|"
    r"game[- ]chang(ing|er)|cutting[- ]edge|unleash|supercharge|effortless(ly)?|"
    r"world[- ]class|best[- ]in[- ]class|next[- ]gen(eration)?|delve|turbocharge|"
    r"lightning[- ]fast|mind[- ]blowing|groundbreaking|reimagined|"
    r"workstream|coordinator|randoc|vertir|wave\s+(?:\d+|[a-z])"
    r")\b",
    re.IGNORECASE,
)
RELEASE_UNPROVED_CLAIMS = re.compile(
    r"\b(zero\s+bugs|bug[- ]free|100%\s+(?:compatible|parity)|"
    r"every\s+remaining\s+unit\s+is\s+an?\s+intentional)\b",
    re.IGNORECASE,
)
RELEASE_FORBIDDEN_CHARS = {
    "!": "exclamation mark",
    "\u2014": "em dash",
    "\u2013": "en dash",
    "\u2018": "curly quote",
    "\u2019": "curly quote",
    "\u201c": "curly quote",
    "\u201d": "curly quote",
}

# The callers of this gate. Each YAML workflow must hold each listed gate call as
# an unconditional step (scripts/workflow_audit.py checks the structure).
GATE_WORKFLOWS = {
    "scripts/gate.sh": ("scripts/gate.py",),
    "tools/measure/gate.py": ("scripts/gate.py", "unified_gate"),
    ".github/workflows/ci.yml": (
        "--profile ci",
        "--profile platform",
        "--profile dist",
        "--profile msrv",
        "--profile bindings",
    ),
    ".github/workflows/release.yml": ("--profile release",),
    ".github/workflows/publish.yml": ("--profile publish",),
    ".github/workflows/pages.yml": ("--profile pages",),
}

# In these profiles, in CI (the CI environment variable) and with --require-tools,
# a check that did not run fails the gate.
STRICT_PROFILES = {"ci", "release", "publish", "security"}


class Status(Enum):
    PASS = "PASS"
    FAIL = "FAIL"
    SKIP = "SKIP"


@dataclass(frozen=True)
class Result:
    """The verdict of one check. A skip always has the reason why the check did not run."""

    status: Status
    reason: str = ""


PASSED = Result(Status.PASS)


def failed(reason: str) -> Result:
    return Result(Status.FAIL, reason)


def skipped(reason: str) -> Result:
    return Result(Status.SKIP, reason)


@dataclass
class GateContext:
    root: Path = ROOT
    profile: str = "local"
    explicit_checks: set[str] = field(default_factory=set)
    update_spec: bool = False
    base: str | None = None
    tag: str | None = None
    notes_file: Path | None = None
    write_notes: Path | None = None
    binary: Path | None = None
    target: str | None = None
    require_tools: bool = False
    require_licence_index: bool = False
    log_path: Path | None = None

    def skip_fails(self, name: str) -> bool:
        """A skip of the check `name` is a failure: strict run or an explicit --check."""
        return (
            self.require_tools
            or self.profile in STRICT_PROFILES
            or bool(os.environ.get("CI"))
            or name in self.explicit_checks
        )

    def publishes(self) -> bool:
        """The publish profile. A dry run of the publish workflow gets the same verdict."""
        return self.profile == "publish"


ALL_HOSTS = ("linux", "macos", "windows")


def host_os() -> str:
    """The operating system of this machine: linux, macos or windows."""
    system = platform.system().lower()
    return {"darwin": "macos"}.get(system, system)


@dataclass(frozen=True)
class Check:
    name: str
    run: Callable[[GateContext], Result]
    profiles: tuple[str, ...]
    summary: str
    # The operating systems where the check runs. A profile on a different
    # system does not select the check, and the gate prints that it is not for this host.
    hosts: tuple[str, ...] = ALL_HOSTS


def evaluate(check: Check, ctx: GateContext) -> Result:
    """Runs `check`. In a strict run a skip becomes a failure."""
    result = check.run(ctx)
    if result.status is Status.SKIP and ctx.skip_fails(check.name):
        return failed(f"did not run: {result.reason}")
    return result


def run_cmd(
    argv: list[str],
    ctx: GateContext,
    *,
    cwd: Path | None = None,
    env: dict[str, str] | None = None,
    capture: bool = False,
) -> tuple[int, str]:
    merged_env = {**os.environ, **(env or {})}
    work_dir = cwd or ctx.root
    if ctx.log_path is not None:
        with open(ctx.log_path, "a", encoding="utf-8") as stream:
            stream.write(f"$ {' '.join(argv)}\n")
            stream.flush()
            if capture:
                proc = subprocess.run(
                    argv,
                    cwd=work_dir,
                    env=merged_env,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT,
                    text=True,
                )
                stream.write(proc.stdout)
                return proc.returncode, proc.stdout
            proc = subprocess.run(
                argv,
                cwd=work_dir,
                env=merged_env,
                stdout=stream,
                stderr=subprocess.STDOUT,
            )
            return proc.returncode, ""
    if capture:
        proc = subprocess.run(
            argv,
            cwd=work_dir,
            env=merged_env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
        )
        return proc.returncode, proc.stdout
    proc = subprocess.run(argv, cwd=work_dir, env=merged_env)
    return proc.returncode, ""


def cmd_check(
    argv: list[str],
    *,
    env: dict[str, str] | None = None,
) -> Callable[[GateContext], Result]:
    def _run(ctx: GateContext) -> Result:
        code, _ = run_cmd(argv, ctx, env=env)
        return PASSED if code == 0 else failed(f"exit code {code} of {' '.join(argv)[:160]}")

    return _run


def note(ctx: GateContext, message: str) -> None:
    if ctx.log_path is not None:
        with open(ctx.log_path, "a", encoding="utf-8") as stream:
            stream.write(f"{message}\n")
    else:
        print(f"gate: {message}", flush=True)


def target_dir(ctx: GateContext) -> Path:
    return repo_paths.cargo_target_dir(root=ctx.root)


def weavon_binary(ctx: GateContext) -> Path:
    if ctx.binary is not None:
        return ctx.binary
    env_bin = os.environ.get("WEAVON_BIN")
    if env_bin:
        return Path(env_bin)
    return repo_paths.cargo_binary("weavon", "debug", root=ctx.root)


def ensure_weavon_binary(ctx: GateContext) -> tuple[Path | None, str | None]:
    binary = weavon_binary(ctx)
    if binary.is_file():
        return binary, None
    code, _ = run_cmd(
        ["cargo", "build", "--locked", "--quiet", "-p", "weavon-cli", "--bin", "weavon"],
        ctx,
    )
    if code != 0 or not binary.is_file():
        return None, f"failed to build weavon binary at {binary}"
    return binary, None


def without_rust_comments(source: str) -> str:
    parts = []
    start = 0
    while token := RUST_STRING_OR_COMMENT.search(source, start):
        parts.append(source[start:token.start()])
        text = token.group()
        end = token.end()
        if text == "/*":
            depth = 1
            for delimiter in BLOCK_DELIMITER.finditer(source, end):
                depth += 1 if delimiter.group() == "/*" else -1
                if depth == 0:
                    end = delimiter.end()
                    break
            else:
                end = len(source)
        if text.startswith("/"):
            parts.append(" " + "\n" * source.count("\n", token.start(), end))
        else:
            parts.append(text)
        start = end
    parts.append(source[start:])
    return "".join(parts)


def check_no_oracle_call(ctx: GateContext) -> Result:
    root = ctx.root
    tracked: list[str] = []
    deleted: set[str] = set()
    untracked: list[str] = []
    if (root / ".git").exists():
        proc = subprocess.run(
            ["git", "ls-files", "-z", "--", "crates"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if proc.returncode == 0:
            tracked = [entry for entry in proc.stdout.split("\0") if entry]
        proc_del = subprocess.run(
            ["git", "ls-files", "--deleted", "-z", "--", "crates"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if proc_del.returncode == 0:
            deleted = {entry for entry in proc_del.stdout.split("\0") if entry}
        proc_untracked = subprocess.run(
            ["git", "ls-files", "--others", "--exclude-standard", "-z", "--", "crates"],
            cwd=root,
            capture_output=True,
            text=True,
        )
        if proc_untracked.returncode == 0:
            untracked = [entry for entry in proc_untracked.stdout.split("\0") if entry]
    else:
        crates_dir = root / "crates"
        if crates_dir.is_dir():
            tracked = [str(p.relative_to(root)) for p in sorted(crates_dir.rglob("*.rs"))]
    files = list(dict.fromkeys(tracked + untracked))
    matches = []
    for name in files:
        if not name:
            continue
        path = Path(name)
        if (
            path.suffix != ".rs"
            or path.name.startswith("._")
            or any(part in {"weavon-harness", "tests", "fuzz", "benches"} for part in path.parts)
        ):
            continue
        full_path = root / path
        if name in deleted and not full_path.is_file():
            continue
        try:
            source = full_path.read_text(encoding="utf-8")
        except (OSError, UnicodeError) as error:
            return failed(f"cannot read {name}: {error}")
        code = without_rust_comments(source)
        if match := ORACLE_REFERENCE.search(code):
            line = code.count("\n", 0, match.start()) + 1
            matches.append(f"{name}:{line}: {match.group()}")
    if ctx.log_path is not None:
        ctx.log_path.write_text("".join(f"{m}\n" for m in matches), encoding="utf-8")
    return failed(f"found an oracle reference in {matches[0]}") if matches else PASSED


def check_licence_scan(ctx: GateContext) -> Result:
    env_dir = Path(os.environ.get("WEAVON_ENV") or str(ctx.root.parent / "env"))
    index_dir = env_dir / "licence-index"
    has_index = index_dir.is_dir() and any(
        p.is_file() and not p.name.startswith("._") for p in index_dir.glob("*.bin")
    )
    if not has_index:
        if ctx.require_licence_index or ctx.profile in {"maintainer", "measure"}:
            return failed(f"licence scan index missing in {index_dir}")
        return skipped(f"no local licence index at {index_dir}")
    argv = [PYTHON, "-I", "tools/measure/licence_scan.py", "scan"]
    if ctx.base:
        argv += ["--base", ctx.base]
    code, _ = run_cmd(argv, ctx)
    return PASSED if code == 0 else failed(f"licence_scan failed with exit code {code}")


def check_workflow_gate_audit(ctx: GateContext) -> Result:
    missing: list[str] = []
    for rel_path, tokens in GATE_WORKFLOWS.items():
        path = ctx.root / rel_path
        if not path.is_file():
            missing.append(f"{rel_path}: file missing")
            continue
        if rel_path.endswith((".yml", ".yaml")):
            missing.extend(workflow_audit.audit_workflow(ctx.root, rel_path, tokens))
            continue
        text = path.read_text(encoding="utf-8")
        if not all(tok in text for tok in tokens):
            missing.append(f"{rel_path}: does not delegate to scripts/gate.py")
    release_path = ctx.root / ".github/workflows/release.yml"
    if release_path.is_file() and "--generate-notes" in release_path.read_text(encoding="utf-8"):
        missing.append(".github/workflows/release.yml: must not fall back to unchecked --generate-notes")
    wf_dir = ctx.root / ".github/workflows"
    if wf_dir.is_dir():
        for wf in sorted(wf_dir.iterdir()):
            rel = wf.relative_to(ctx.root).as_posix()
            if wf.name.startswith("._") or wf.suffix not in {".yml", ".yaml"} or rel in GATE_WORKFLOWS:
                continue
            missing.extend(workflow_audit.audit_workflow(ctx.root, rel, ()))
    if missing:
        for item in missing:
            note(ctx, f"FAIL {item}")
        return failed(f"workflow gate audit failed ({len(missing)} issues): {missing[0]}")
    return PASSED


def declared_msrv(root: Path) -> str:
    cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    return str(cargo["workspace"]["package"]["rust-version"])


def check_msrv_metadata(ctx: GateContext) -> Result:
    root = ctx.root
    try:
        msrv = declared_msrv(root)
    except (OSError, KeyError, tomllib.TOMLDecodeError) as error:
        return failed(f"cannot read workspace rust-version from Cargo.toml: {error}")
    if not re.fullmatch(r"\d+\.\d+(?:\.\d+)?", msrv):
        return failed(f"invalid workspace rust-version {msrv!r}")

    errors: list[str] = []
    cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    for member in cargo.get("workspace", {}).get("members", []):
        manifest = root / member / "Cargo.toml"
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
        rv = data.get("package", {}).get("rust-version")
        if rv != {"workspace": True} and rv != msrv:
            errors.append(f"{member}/Cargo.toml rust-version={rv!r} != {msrv!r}")

    for binding in ("bindings/python/native/Cargo.toml", "bindings/node/native/Cargo.toml"):
        manifest = root / binding
        if manifest.is_file():
            data = tomllib.loads(manifest.read_text(encoding="utf-8"))
            rv = data.get("package", {}).get("rust-version")
            if rv != msrv:
                errors.append(f"{binding} rust-version={rv!r} != {msrv!r}")

    readme = root / "README.md"
    if readme.is_file():
        text = readme.read_text(encoding="utf-8")
        match = re.search(r"A source build needs Rust (\d+\.\d+(?:\.\d+)?) or later", text)
        if not match:
            errors.append("README.md is missing the source build Rust version statement")
        elif match.group(1) != msrv:
            errors.append(f"README.md states Rust {match.group(1)}, expected {msrv}")

    if errors:
        for err in errors:
            note(ctx, f"FAIL {err}")
        return failed(f"MSRV metadata mismatch: {errors[0]}")
    return PASSED


def check_msrv_build(ctx: GateContext) -> Result:
    metadata = check_msrv_metadata(ctx)
    if metadata.status is not Status.PASS:
        return metadata
    msrv = declared_msrv(ctx.root)
    commands = [
        # rustup does nothing when the toolchain is already installed.
        ["rustup", "toolchain", "install", msrv, "--profile", "minimal"],
        ["cargo", f"+{msrv}", "check", "--workspace", "--all-targets", "--locked"],
        ["cargo", f"+{msrv}", "check", "--locked", "-p", "weavon", "--no-default-features"],
    ]
    for manifest in ("bindings/python/native/Cargo.toml", "bindings/node/native/Cargo.toml"):
        if (ctx.root / manifest).is_file():
            commands.append(["cargo", f"+{msrv}", "check", "--locked", "--manifest-path", manifest])
    for argv in commands:
        code, _ = run_cmd(argv, ctx)
        if code != 0:
            return failed(f"MSRV {msrv} check failed: {' '.join(argv)} (exit {code})")
    return PASSED


def check_cargo_deny(ctx: GateContext) -> Result:
    if shutil.which("cargo-deny") is None:
        return skipped("cargo-deny is not installed (run: cargo install cargo-deny --locked)")
    targets = [
        ("Cargo.toml", "deny.toml"),
        ("bindings/python/native/Cargo.toml", "bindings/python/native/deny.toml"),
        ("bindings/node/native/Cargo.toml", "bindings/node/native/deny.toml"),
    ]
    for manifest, config in targets:
        manifest_path = ctx.root / manifest
        if not manifest_path.is_file() or not (ctx.root / config).is_file():
            continue
        argv = [
            "cargo",
            "deny",
            "--locked",
            "check",
            "advisories",
            "licenses",
            "bans",
            "sources",
        ]
        code, _ = run_cmd(argv, ctx, cwd=manifest_path.parent)
        if code != 0:
            return failed(f"cargo deny failed for {manifest} (exit {code})")
    return PASSED


def check_cargo_audit(ctx: GateContext) -> Result:
    if shutil.which("cargo-audit") is None:
        return skipped("cargo-audit is not installed (run: cargo install cargo-audit --locked)")
    for lockfile in (
        "Cargo.lock",
        "bindings/python/native/Cargo.lock",
        "bindings/node/native/Cargo.lock",
    ):
        if not (ctx.root / lockfile).is_file():
            continue
        argv = ["cargo", "audit", "-f", lockfile]
        code, _ = run_cmd(argv, ctx)
        if code != 0:
            return failed(f"cargo audit failed for {lockfile} (exit {code})")
    return PASSED


def check_release_manifests(ctx: GateContext) -> Result:
    root = ctx.root
    tag = (ctx.tag or os.environ.get("RELEASE_TAG") or "").strip()
    expected: str | None = None
    if tag:
        if ctx.publishes() and "-" in tag:
            return failed(f"refusing to publish prerelease tag '{tag}' to stable registries")
        pattern = r"v\d+\.\d+\.\d+" if ctx.publishes() else r"v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?"
        if not re.fullmatch(pattern, tag):
            return failed(f"release tag '{tag}' does not match expected semver tag format")
        expected = tag[1:]
        if (root / ".git").exists():
            head = subprocess.run(
                ["git", "rev-parse", "HEAD"], cwd=root, capture_output=True, text=True
            )
            resolved = subprocess.run(
                ["git", "rev-parse", "--verify", "--quiet", f"refs/tags/{tag}^{{commit}}"],
                cwd=root,
                capture_output=True,
                text=True,
            )
            if resolved.returncode == 0 and head.returncode == 0:
                if resolved.stdout.strip() != head.stdout.strip():
                    return failed(f"tag '{tag}' resolves to {resolved.stdout.strip()}, not HEAD ({head.stdout.strip()})")
    elif ctx.profile in {"release", "publish"}:
        return failed("release tag is required (pass --tag or set RELEASE_TAG)")

    cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    pyproject = tomllib.loads((root / "bindings/python/pyproject.toml").read_text(encoding="utf-8"))
    node_pkg = json.loads((root / "bindings/node/package.json").read_text(encoding="utf-8"))
    vscode_pkg = json.loads((root / "plugins/vscode/package.json").read_text(encoding="utf-8"))
    py_native = tomllib.loads((root / "bindings/python/native/Cargo.toml").read_text(encoding="utf-8"))
    node_native = tomllib.loads((root / "bindings/node/native/Cargo.toml").read_text(encoding="utf-8"))

    manifests: dict[str, str] = {
        "Cargo.toml [workspace.package]": cargo["workspace"]["package"]["version"],
        "bindings/python/pyproject.toml [project]": pyproject["project"]["version"],
        "bindings/node/package.json": node_pkg["version"],
        "bindings/python/native/Cargo.toml [package]": py_native["package"]["version"],
        "bindings/node/native/Cargo.toml [package]": node_native["package"]["version"],
        "plugins/vscode/package.json": vscode_pkg["version"],
    }

    py_init = root / "bindings/python/weavon/__init__.py"
    if py_init.is_file():
        m = re.search(r'^__version__\s*=\s*"([^"]+)"', py_init.read_text(encoding="utf-8"), re.MULTILINE)
        if not m:
            return failed("bindings/python/weavon/__init__.py is missing __version__")
        manifests["bindings/python/weavon/__init__.py"] = m.group(1)

    for name, version in manifests.items():
        if "-" in version and ctx.publishes():
            return failed(f"refusing to publish prerelease version '{version}' in {name}")
        if expected is not None and version != expected:
            return failed(f"version mismatch in {name}: expected '{expected}' (from tag '{tag}'), found '{version}'")

    unique = set(manifests.values())
    if len(unique) != 1:
        return failed(f"manifest versions disagree across packages: {manifests}")
    workspace_version = next(iter(unique))

    # Verify internal workspace dependency versions match workspace package version.
    for dep_name, spec in cargo.get("workspace", {}).get("dependencies", {}).items():
        if isinstance(spec, dict) and "path" in spec and "version" in spec:
            dep_ver = str(spec["version"]).lstrip("=")
            if dep_ver != workspace_version:
                return failed(
                    f"Cargo.toml [workspace.dependencies].{dep_name} pins {spec['version']!r}, "
                    f"expected {workspace_version!r}"
                )

    verify_script = root / "tools/verify_versions.py"
    if verify_script.is_file():
        argv = [PYTHON, "-B", str(verify_script)]
        if tag:
            argv += ["--tag", tag]
        if not ctx.publishes():
            argv.append("--allow-prerelease")
        code, _ = run_cmd(argv, ctx)
        if code != 0:
            return failed(f"tools/verify_versions.py failed (exit {code})")
    return PASSED


def _strip_code_spans(text: str) -> list[tuple[int, str]]:
    """Returns non-code lines as (line_number, cleaned_text) for prose checks."""
    out: list[tuple[int, str]] = []
    fenced = False
    for number, line in enumerate(text.splitlines(), start=1):
        stripped = line.lstrip()
        if stripped.startswith("```") or stripped.startswith("~~~"):
            fenced = not fenced
            continue
        if fenced:
            continue
        cleaned = re.sub(r"`[^`]*`", "", line)
        cleaned = re.sub(r"https?://\S+", "", cleaned)
        out.append((number, cleaned))
    return out


def validate_release_notes_text(text: str) -> list[str]:
    errors: list[str] = []
    body = text.strip()
    if not body:
        return ["release notes are empty"]
    content_lines = [line for line in body.splitlines() if line.strip() and not line.strip().startswith("#")]
    if not content_lines:
        errors.append("release notes must describe what the release adds, changes, or fixes")
    for number, line in _strip_code_spans(body):
        for char, label in RELEASE_FORBIDDEN_CHARS.items():
            if char in line:
                errors.append(f"line {number}: contains forbidden {label} ({char!r})")
        if m := RELEASE_BANNED_TERMS.search(line):
            errors.append(f"line {number}: contains banned marketing or internal term {m.group(0)!r}")
        if m := RELEASE_UNPROVED_CLAIMS.search(line):
            errors.append(f"line {number}: contains unproved blanket claim {m.group(0)!r}")
    return errors


def _read_tag_notes(root: Path, tag: str) -> tuple[str | None, str | None]:
    obj_type = subprocess.run(
        ["git", "cat-file", "-t", f"refs/tags/{tag}"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if obj_type.returncode != 0:
        return None, f"git tag refs/tags/{tag} not found"
    if obj_type.stdout.strip() != "tag":
        return None, f"tag '{tag}' is a lightweight tag; use an annotated tag with checked release notes"
    msg = subprocess.run(
        ["git", "tag", "-l", "--format=%(contents)", tag],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if msg.returncode != 0:
        return None, f"cannot read tag message for '{tag}'"
    lines = []
    for line in msg.stdout.splitlines():
        if line.startswith("-----BEGIN PGP SIGNATURE-----") or line.startswith("-----BEGIN SSH SIGNATURE-----"):
            break
        lines.append(line)
    return "\n".join(lines).strip() + "\n", None


def _check_changelog_section(root: Path, version: str) -> str | None:
    changelog = root / "CHANGELOG.md"
    if not changelog.is_file():
        return "CHANGELOG.md is missing"
    text = changelog.read_text(encoding="utf-8")
    pattern = re.compile(rf"^## \[{re.escape(version)}\]", re.MULTILINE)
    match = pattern.search(text)
    if not match:
        return f"CHANGELOG.md has no section for version [{version}]"
    rest = text[match.end():]
    next_heading = re.search(r"^## \[", rest, re.MULTILINE)
    section = rest[:next_heading.start()] if next_heading else rest
    if not any(line.lstrip().startswith("- ") for line in section.splitlines()):
        return f"CHANGELOG.md section [{version}] has no list entries"
    return None


def check_release_notes(ctx: GateContext) -> Result:
    tag = (ctx.tag or os.environ.get("RELEASE_TAG") or "").strip()
    notes_text: str | None = None
    if ctx.notes_file is not None:
        try:
            notes_text = ctx.notes_file.read_text(encoding="utf-8")
        except OSError as error:
            return failed(f"cannot read release notes file {ctx.notes_file}: {error}")
    elif tag:
        notes_text, err = _read_tag_notes(ctx.root, tag)
        if err:
            return failed(err)
    else:
        return skipped("no release tag (--tag or RELEASE_TAG) and no --notes-file")

    errors = validate_release_notes_text(notes_text or "")
    if tag and "-" not in tag and re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        changelog_err = _check_changelog_section(ctx.root, tag[1:])
        if changelog_err:
            errors.append(changelog_err)
    if errors:
        for err in errors:
            note(ctx, f"FAIL release-notes: {err}")
        return failed(f"release notes check failed: {errors[0]}")
    if ctx.write_notes is not None and notes_text is not None:
        ctx.write_notes.parent.mkdir(parents=True, exist_ok=True)
        ctx.write_notes.write_text(notes_text, encoding="utf-8")
    return PASSED


def check_facts(ctx: GateContext) -> Result:
    script = ctx.root / "tools/site/check_facts.py"
    if not script.is_file():
        return skipped("tools/site/check_facts.py is missing")
    code, _ = run_cmd([PYTHON, "-B", "tools/site/check_facts.py", "--root", str(ctx.root)], ctx)
    return PASSED if code == 0 else failed(f"tools/site/check_facts.py failed (exit {code})")


def check_oracle_stamps(ctx: GateContext) -> Result:
    # Calls the entry points built on branch fix/pandoc-3.14-proof:
    # 1. `tests::the_declared_oracle_is_the_pandoc_version_that_weavon_emulates` in weavon-harness
    #    proves spec/inventory/oracle.json matches weavon_core::PANDOC_VERSION and has a SHA-256.
    # 2. `records::tests::every_stored_record_names_the_declared_oracle` in weavon-harness
    #    checks every stored oracle record and every conformance/expected/*.json file against
    #    spec/inventory/oracle.json.
    # 3. `weavon-cli --test conformance` runs `weavon_harness::check_baseline`.
    for harness_test in (
        "tests::the_declared_oracle_is_the_pandoc_version_that_weavon_emulates",
        "records::tests::every_stored_record_names_the_declared_oracle",
    ):
        argv = [
            "cargo",
            "test",
            "--locked",
            "-p",
            "weavon-harness",
            "--lib",
            harness_test,
            "--",
            "--exact",
        ]
        code, out = run_cmd(argv, ctx, capture=True)
        if ctx.log_path is None and out:
            sys.stdout.write(out)
        if code != 0:
            return failed(f"oracle check {harness_test} failed (exit {code})")
        if "test result: ok. 1 passed; 0 failed" not in out:
            return failed(
                f"oracle check test {harness_test} did not run "
                "(merge fix/pandoc-3.14-proof before releasing)"
            )
    code, out = run_cmd(
        ["cargo", "test", "--locked", "-p", "weavon-cli", "--test", "conformance"],
        ctx,
        capture=True,
    )
    if ctx.log_path is None and out:
        sys.stdout.write(out)
    if code != 0:
        return failed(f"conformance oracle-stamp and baseline check failed (exit {code})")
    return PASSED


def check_site_assets(ctx: GateContext) -> Result:
    root = ctx.root
    cname = root / "site/CNAME"
    if not cname.is_file() or cname.read_text(encoding="utf-8").strip() != "weavon.org":
        return failed("site/CNAME must equal weavon.org")

    for name in ("install.sh", "install.ps1"):
        path = root / "site" / name
        if not path.is_file() or path.stat().st_size == 0:
            return failed(f"site/{name} is missing or empty; run python3 tools/site/build_site.py")
        text = path.read_text(encoding="utf-8")
        if "https://weavon.org" not in text:
            return failed(f"site/{name} must reference https://weavon.org")
    first_line = (root / "site/install.sh").read_text(encoding="utf-8").splitlines()[0]
    if not first_line.startswith("#!/bin/sh"):
        return failed("site/install.sh must start with #!/bin/sh")

    code, _ = run_cmd([PYTHON, "-B", "tools/site/indexnow_ping.py", "--dry-run"], ctx)
    if code != 0:
        return failed(f"indexnow_ping.py --dry-run failed (exit {code})")

    if shutil.which("node") is None:
        return skipped("node is not on PATH, so the site JavaScript syntax was not checked")
    js_files = sorted(
        p for p in (root / "site").glob("*.js") if not p.name.startswith("._")
    )
    esm = root / "site/wasm/weavon.mjs"
    if esm.is_file():
        js_files.append(esm)
    for js_file in js_files:
        proc = subprocess.run(
            ["node", "--check", "--input-type=module"],
            input=js_file.read_bytes(),
            cwd=root,
            capture_output=True,
        )
        if proc.returncode != 0:
            return failed(f"JS syntax check failed for {js_file.relative_to(root)}: {proc.stderr.decode('utf-8', 'replace').strip()}")
    return PASSED


def check_site_wasm(ctx: GateContext) -> Result:
    wasm = ctx.root / "site/wasm/weavon_wasm.wasm"
    if not wasm.is_file():
        return failed("site/wasm/weavon_wasm.wasm is missing (the pages workflow builds it)")
    magic = wasm.read_bytes()[:4]
    if magic != b"\x00asm":
        return failed(f"site/wasm/weavon_wasm.wasm is not a WebAssembly module ({magic.hex()})")
    return PASSED


def check_cargo_features(ctx: GateContext) -> Result:
    manifest = tomllib.loads((ctx.root / "crates/weavon/Cargo.toml").read_text(encoding="utf-8"))
    declared = sorted(
        name for name in manifest.get("features", {}) if name not in {"default", "all-formats"}
    )
    missing = sorted(set(EXPECTED_WEAVON_FEATURES) - set(declared))
    if missing:
        return failed(f"crates/weavon/Cargo.toml is missing expected features: {', '.join(missing)}")

    combos: list[list[str]] = [["cargo", "check", "--locked", "-p", "weavon", "--no-default-features"]]
    for feature in declared:
        combos.append(
            ["cargo", "check", "--locked", "-p", "weavon", "--no-default-features", "--features", feature]
        )
    combos.append(
        ["cargo", "clippy", "--locked", "-p", "weavon-cli", "--no-default-features", "--", "-D", "warnings"]
    )
    for argv in combos:
        code, _ = run_cmd(argv, ctx)
        if code != 0:
            return failed(f"feature check failed: {' '.join(argv)} (exit {code})")

    code, out = run_cmd(
        ["cargo", "tree", "--locked", "-p", "weavon-cli", "--no-default-features", "--features", "server", "-e", "normal"],
        ctx,
        capture=True,
    )
    if code != 0:
        return failed(f"cargo tree failed (exit {code})")
    if "weavon-lua" in out:
        return failed("weavon-cli with --no-default-features --features server must not pull in weavon-lua")
    return PASSED


def check_wasm(ctx: GateContext) -> Result:
    for argv, env in (
        (
            ["cargo", "check", "--locked", "-p", "weavon-wasm", "--target", "wasm32-unknown-unknown"],
            {"RUSTFLAGS": "-D warnings"},
        ),
        (
            ["cargo", "check", "--locked", "-p", "weavon-wasm", "--features", "pdf", "--target", "wasm32-unknown-unknown"],
            {"RUSTFLAGS": "-D warnings"},
        ),
        (["cargo", "test", "--locked", "-p", "weavon-wasm", "--features", "all-formats"], None),
    ):
        code, _ = run_cmd(argv, ctx, env=env)
        if code != 0:
            return failed(f"wasm check failed: {' '.join(argv)} (exit {code})")
    return PASSED


def check_rust_tests(ctx: GateContext) -> Result:
    local_baseline = ctx.root / "target/harness/local-baseline.json"
    harness_bin = repo_paths.cargo_binary("weavon-harness", "debug", root=ctx.root)
    if ctx.update_spec and not local_baseline.exists():
        code, _ = run_cmd(
            ["cargo", "test", "--workspace", "--locked", "--", "--skip", "each_unit_of_the_baseline_passes"],
            ctx,
        )
        if code != 0:
            return failed(f"cargo test failed (exit {code})")
        code, _ = run_cmd(["cargo", "build", "--locked", "--quiet", "-p", "weavon-harness"], ctx)
        if code != 0:
            return failed(f"cargo build weavon-harness failed (exit {code})")
        code, _ = run_cmd(
            [
                str(harness_bin),
                "run",
                "--timeout",
                "20",
                "--baseline",
                "spec/baseline.json",
                "--update-baseline",
                "--matrix",
                "spec/capabilities.json",
            ],
            ctx,
        )
        return PASSED if code == 0 else failed(f"weavon-harness failed (exit {code})")

    code, _ = run_cmd(["cargo", "test", "--workspace", "--locked", "--no-fail-fast"], ctx)
    if code != 0:
        return failed(f"cargo test --workspace failed (exit {code})")
    if ctx.update_spec:
        code, _ = run_cmd(["cargo", "build", "--locked", "--quiet", "-p", "weavon-harness"], ctx)
        if code != 0:
            return failed(f"cargo build weavon-harness failed (exit {code})")
        code, _ = run_cmd(
            [
                str(harness_bin),
                "run",
                "--timeout",
                "20",
                "--baseline",
                "spec/baseline.json",
                "--update-baseline",
                "--matrix",
                "spec/capabilities.json",
            ],
            ctx,
        )
        return PASSED if code == 0 else failed(f"weavon-harness failed (exit {code})")
    return PASSED


def check_docs_fmt(ctx: GateContext) -> Result:
    binary, err = ensure_weavon_binary(ctx)
    if err or binary is None:
        return failed(err or "no weavon binary")

    # Canonical formatting check on strictly formatted repository docs.
    canonical = [str(ctx.root / rel) for rel in CANONICAL_FMT_DOCS if (ctx.root / rel).is_file()]
    if canonical:
        code, out = run_cmd([str(binary), "fmt", "--check", *canonical], ctx, capture=True)
        if code != 0:
            return failed(f"weavon fmt --check failed (exit {code}): {out.strip()}")

    # AST round-trip preservation across all tracked root and docs/*.md files.
    doc_files: list[Path] = []
    for path in sorted(ctx.root.glob("*.md")):
        if not path.name.startswith("._") and path.name not in AST_FMT_SKIP:
            doc_files.append(path)
    docs_dir = ctx.root / "docs"
    if docs_dir.is_dir():
        for path in sorted(docs_dir.rglob("*.md")):
            rel = path.relative_to(ctx.root).as_posix()
            if not path.name.startswith("._") and rel not in AST_FMT_SKIP:
                doc_files.append(path)

    for doc in doc_files:
        proc = subprocess.run(
            [str(binary), "fmt", str(doc)],
            cwd=ctx.root,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
        )
        if proc.returncode != 0:
            rel = doc.relative_to(ctx.root).as_posix()
            return failed(f"weavon fmt AST check failed on {rel} (exit {proc.returncode}): {proc.stderr.strip()}")
    return PASSED


def check_ecosystem_tests(ctx: GateContext) -> Result:
    binary, err = ensure_weavon_binary(ctx)
    if err or binary is None:
        return failed(err or "no weavon binary")
    env = {"PYTHONDONTWRITEBYTECODE": "1", "WEAVON_BIN": str(binary.resolve())}
    for script in ("tools/measure/test_installers.py", "tools/measure/test_ecosystem.py"):
        code, _ = run_cmd([PYTHON, "-B", "-m", "unittest", script], ctx, env=env)
        if code != 0:
            return failed(f"{script} failed (exit {code})")
    return PASSED


def check_tool_tests(ctx: GateContext) -> Result:
    folders: list[Path] = []
    if (ctx.root / "scripts/test_gate.py").is_file():
        folders.append(ctx.root / "scripts")
    tool_dirs = sorted(
        {p.parent for p in ctx.root.glob("tools/*/test_*.py") if p.parent.name != "measure"}
        | {p.parent for p in ctx.root.glob("tools/*/tests/test_*.py")}
    )
    folders.extend(tool_dirs)
    failed = []
    for folder in folders:
        code, _ = run_cmd(
            [PYTHON, "-B", "-m", "unittest", "discover", "-s", str(folder)],
            ctx,
            env={"PYTHONDONTWRITEBYTECODE": "1"},
        )
        if code != 0:
            failed.append(folder.relative_to(ctx.root).as_posix())
    extra_scripts = sorted(
        p
        for p in ctx.root.glob("tools/test_*.py")
        if not p.name.startswith("._")
    )
    facts_test = ctx.root / "tools/measure/test_facts.py"
    if facts_test.is_file():
        extra_scripts.append(facts_test)
    for script in extra_scripts:
        rel = script.relative_to(ctx.root).as_posix()
        code, _ = run_cmd(
            [PYTHON, "-B", "-m", "unittest", rel],
            ctx,
            env={"PYTHONDONTWRITEBYTECODE": "1"},
        )
        if code != 0:
            failed.append(rel)
    commit_hook_test = ctx.root / "scripts/hooks/test_commit_msg.py"
    if os.name != "nt" and commit_hook_test.is_file():
        for locale in ("C", "C.UTF-8"):
            code, _ = run_cmd(
                [PYTHON, "-B", "-m", "unittest", "scripts/hooks/test_commit_msg.py"],
                ctx,
                env={"PYTHONDONTWRITEBYTECODE": "1", "LC_ALL": locale},
            )
            if code != 0:
                failed.append(f"scripts/hooks/test_commit_msg.py ({locale})")
    return failed(f"tool tests failed in {', '.join(failed)}" if failed else None)


def _host_triple() -> str | None:
    proc = subprocess.run(["rustc", "-vV"], capture_output=True, text=True)
    if proc.returncode != 0:
        return None
    for line in proc.stdout.splitlines():
        if line.startswith("host: "):
            return line.split("host: ", 1)[1].strip()
    return None


def check_dist_smoke(ctx: GateContext) -> Result:
    env: dict[str, str] = {"WEAVON_ZOPFLI": "1"}
    rustflags = os.environ.get("RUSTFLAGS", "")
    host = _host_triple()
    if host and "-unknown-linux-" in host:
        env["WEAVON_DIST_LINK"] = "1"
        sysroot = subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip()
        gcc_ld = Path(sysroot) / "lib/rustlib" / host / "bin/gcc-ld"
        if (gcc_ld / "ld.lld").is_file():
            rustflags = f"{rustflags} -C link-arg=-B{gcc_ld} -C link-arg=-fuse-ld=lld".strip()
    cargo_home = os.environ.get("CARGO_HOME") or str(Path.home() / ".cargo")
    rustflags = (
        f"{rustflags} --remap-path-prefix={cargo_home}/registry/src/= "
        f"--remap-path-prefix={ctx.root}=w"
    ).strip()
    env["RUSTFLAGS"] = rustflags

    code, _ = run_cmd(
        ["cargo", "build", "--locked", "--profile", "dist", "-p", "weavon-cli", "--bin", "weavon"],
        ctx,
        env=env,
    )
    if code != 0:
        return failed(f"dist build failed (exit {code})")

    binary = repo_paths.cargo_binary("weavon", "dist", root=ctx.root)
    if not binary.is_file():
        return failed(f"dist binary missing at {binary}")

    ver = subprocess.run([str(binary), "--version"], capture_output=True, text=True)
    if ver.returncode != 0 or not ver.stdout.startswith("weavon "):
        return failed(f"dist --version check failed: {ver.stdout!r} {ver.stderr!r}")

    if os.name != "nt":
        pver = subprocess.run(
            ["bash", "-c", f'exec -a pandoc "{binary}" --version'],
            capture_output=True,
            text=True,
        )
        if pver.returncode != 0 or not pver.stdout.startswith("pandoc 3.14\n"):
            return failed(f"dist pandoc --version check failed: {pver.stdout!r}")

    conv = subprocess.run(
        [str(binary), "-f", "markdown", "-t", "html"],
        input="# Hello\n\n**world**\n",
        capture_output=True,
        text=True,
    )
    if conv.returncode != 0 or '<h1 id="hello">Hello</h1>' not in conv.stdout:
        return failed(f"dist markdown->html smoke failed: {conv.stdout!r} {conv.stderr!r}")
    return PASSED


def release_binary(ctx: GateContext) -> Path:
    """The dist binary: --binary, else target/<--target>/dist/weavon, else target/dist/weavon."""
    if ctx.binary is not None:
        return ctx.binary
    if ctx.target:
        suffix = ".exe" if "-windows-" in ctx.target else ""
        return repo_paths.cargo_target_dir(root=ctx.root) / ctx.target / "dist" / f"weavon{suffix}"
    return repo_paths.cargo_binary("weavon", "dist", root=ctx.root)


def check_binary_size(ctx: GateContext) -> Result:
    binary = release_binary(ctx)
    target = ctx.target or _host_triple()
    if not binary.is_file():
        return failed(f"binary not found for size gate: {binary}")
    argv = [PYTHON, "-B", "tools/measure/size_ledger.py", str(binary)]
    if target:
        argv += ["--target", target]
    code, _ = run_cmd(argv, ctx)
    return PASSED if code == 0 else failed(f"binary size gate failed for {binary} ({target})")


def check_bindings_native(ctx: GateContext) -> Result:
    root = ctx.root
    # 1. PyO3 native extension
    py_manifest = root / "bindings/python/native/Cargo.toml"
    code, _ = run_cmd(["cargo", "build", "--locked", "--manifest-path", str(py_manifest)], ctx)
    if code != 0:
        return failed(f"PyO3 native build failed (exit {code})")
    # The binding crates are their own workspaces. `run_cmd` starts cargo in the root.
    py_target = repo_paths.cargo_target_dir(root=py_manifest.parent, cwd=root) / "debug"
    if sys.platform == "darwin":
        py_src, py_dst = py_target / "lib_native.dylib", "_native.so"
    elif sys.platform == "win32":
        py_src, py_dst = py_target / "_native.dll", "_native.pyd"
    else:
        py_src, py_dst = py_target / "lib_native.so", "_native.so"
    if not py_src.is_file():
        return failed(f"built PyO3 library missing at {py_src}")

    with tempfile.TemporaryDirectory(prefix="weavon-py-native-") as tmp:
        stage = Path(tmp)
        shutil.copytree(root / "bindings/python/weavon", stage / "weavon")
        shutil.copy2(py_src, stage / "weavon" / py_dst)
        (stage / "tests").mkdir()
        staged_test = stage / "tests/test_native.py"
        shutil.copy2(root / "bindings/python/tests/test_native.py", staged_test)
        env = {
            "PYTHONDONTWRITEBYTECODE": "1",
            "PYTHONPATH": str(stage),
            "WEAVON_EXPECT_BACKEND": "native",
        }
        code, _ = run_cmd(
            [PYTHON, "-B", "-m", "unittest", str(staged_test), "-v"],
            ctx,
            cwd=stage,
            env=env,
        )
        if code != 0:
            return failed(f"PyO3 native tests failed (exit {code})")

    # 2. Node.js N-API native addon
    node_manifest = root / "bindings/node/native/Cargo.toml"
    code, _ = run_cmd(["cargo", "build", "--locked", "--manifest-path", str(node_manifest)], ctx)
    if code != 0:
        return failed(f"Node N-API native build failed (exit {code})")
    node_target = repo_paths.cargo_target_dir(root=node_manifest.parent, cwd=root) / "debug"
    if sys.platform == "darwin":
        node_src = node_target / "libweavon_napi.dylib"
    elif sys.platform == "win32":
        node_src = node_target / "weavon_napi.dll"
    else:
        node_src = node_target / "libweavon_napi.so"
    if not node_src.is_file():
        return failed(f"built N-API library missing at {node_src}")

    with tempfile.TemporaryDirectory(prefix="weavon-node-native-") as tmp:
        addon = Path(tmp) / "weavon.node"
        shutil.copy2(node_src, addon)
        env = {
            "WEAVON_EXPECT_BACKEND": "native",
            "WEAVON_NATIVE_PATH": str(addon),
        }
        code, _ = run_cmd(["node", "--test", "bindings/node/tests/test_native.mjs"], ctx, env=env)
        if code != 0:
            return failed(f"Node N-API native tests failed (exit {code})")
    return PASSED


# Single canonical check registry. Adding a check is one entry here.
CHECKS: list[Check] = [
    Check("workflow-gate-audit", check_workflow_gate_audit, ("local", "ci", "platform", "pages", "release", "publish", "measure"), "All workflows invoke the unified gate"),
    Check("rust-fmt", cmd_check(["cargo", "fmt", "--all", "--", "--check"]), ("local", "ci", "platform", "measure"), "Rust formatting"),
    # The licence index is private to the maintainer machine, so CI does not list this check.
    Check("licence-scan", check_licence_scan, ("local", "maintainer", "measure"), "Copyleft shingle scan"),
    Check("no-oracle-call", check_no_oracle_call, ("local", "ci", "platform", "release", "publish", "measure"), "No Pandoc oracle calls in library crates"),
    Check("msrv-metadata", check_msrv_metadata, ("local", "ci", "platform", "msrv", "release", "publish", "measure"), "Single-source MSRV metadata consistency"),
    Check("release-manifests", check_release_manifests, ("local", "ci", "release", "publish", "measure"), "Package manifest versions and internal workspace pins"),
    Check("notices-check", cmd_check([PYTHON, "-B", "tools/check_notices.py"]), ("local", "ci", "release", "publish", "measure"), "Crate third-party NOTICE.md coverage"),
    Check("cargo-deny", check_cargo_deny, ("local", "ci", "release", "publish", "security", "measure"), "Dependency advisories, licences, bans, and sources"),
    Check("cargo-audit", check_cargo_audit, ("local", "ci", "release", "publish", "security", "measure"), "RustSec advisory audit"),
    Check("issues-tidy", cmd_check([PYTHON, "-B", "tools/issues_tidy.py", "--check"]), ("local", "ci", "platform", "release", "publish", "measure"), "docs/ISSUES.md table sorting and closed rows"),
    Check("site-build", cmd_check([PYTHON, "-B", "tools/site/build_site.py", "--check"]), ("local", "ci", "platform", "pages", "release", "publish", "measure"), "site/ matches site generator output"),
    Check("facts-check", check_facts, ("local", "release", "publish", "measure"), "Single-source repository facts"),
    Check("site-assets", check_site_assets, ("ci", "pages"), "Hosted site assets, CNAME, JS syntax, and IndexNow"),
    Check("site-wasm", check_site_wasm, ("pages",), "The site WebAssembly module is a WebAssembly file"),
    Check("site-seo", cmd_check([PYTHON, "-B", "-m", "unittest", "tools/measure/test_site_seo.py"], env={"PYTHONDONTWRITEBYTECODE": "1"}), ("local", "ci", "platform", "pages", "release", "publish", "measure"), "Static site SEO and integrity suite"),
    Check("release-notes", check_release_notes, ("release", "publish"), "Annotated tag release notes and CHANGELOG checks"),
    Check("oracle-stamps", check_oracle_stamps, ("release", "publish"), "Stored oracle records match spec/inventory/oracle.json"),
    Check("rust-clippy", cmd_check(["cargo", "clippy", "--workspace", "--all-targets", "--locked", "--quiet", "--", "-D", "warnings"]), ("local", "ci", "platform", "measure"), "Clippy lints across workspace"),
    Check("rust-doc", cmd_check(["cargo", "doc", "--workspace", "--no-deps", "--locked", "--quiet"], env={"RUSTDOCFLAGS": "-D warnings"}), ("local", "ci", "platform", "measure"), "Rustdoc warnings check", hosts=("linux", "macos")),
    Check("c-abi-build", cmd_check(["cargo", "build", "--locked", "--quiet", "-p", "weavon-c"]), ("local", "ci", "platform", "measure"), "Build weavon-c staticlib for C ABI tests"),
    Check("rust-tests", check_rust_tests, ("local", "ci", "platform"), "Workspace tests and conformance baseline"),
    Check("cargo-features", check_cargo_features, ("ci",), "All 11 Cargo feature sets and server isolation"),
    Check("wasm-check", check_wasm, ("ci",), "WebAssembly wasm32 build and all-formats tests"),
    Check("docs-fmt", check_docs_fmt, ("local", "ci", "release"), "weavon fmt --check and AST round-trip on repo docs"),
    Check("ecosystem-tests", check_ecosystem_tests, ("local", "ci", "release", "publish"), "Installer and ecosystem integration tests"),
    Check("tool-tests", check_tool_tests, ("local", "ci", "release", "publish", "measure"), "Python tool unit tests"),
    Check("dist-smoke", check_dist_smoke, ("dist",), "Stripped dist build and CLI smoke tests"),
    Check("binary-size", check_binary_size, ("dist",), "Per-target binary size ledger gate"),
    Check("msrv-check", check_msrv_build, ("msrv",), "Compile workspace and native bindings on declared MSRV"),
    Check("bindings-native", check_bindings_native, ("bindings",), "Build and test PyO3 and Node N-API native bindings"),
]

CHECKS_BY_NAME: dict[str, Check] = {check.name: check for check in CHECKS}
ALL_PROFILES: tuple[str, ...] = tuple(sorted({p for c in CHECKS for p in c.profiles}))


def checks_for_profile(profile: str, host: str | None = None) -> list[Check]:
    """The checks of `profile`; with `host`, only the checks that run on that system."""
    return [
        check
        for check in CHECKS
        if profile in check.profiles and (host is None or host in check.hosts)
    ]


def _duration(seconds: float) -> str:
    whole = round(seconds)
    return f"{whole // 60}m{whole % 60:02d}s" if whole >= 60 else f"{whole}s"


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run the unified Weavon verification gate.")
    parser.add_argument("--profile", default="local", choices=ALL_PROFILES, help="gate profile to run")
    parser.add_argument("--check", dest="checks", action="append", choices=list(CHECKS_BY_NAME), help="run only named check(s)")
    parser.add_argument("--list", action="store_true", help="list checks and profiles, then exit")
    parser.add_argument("--update-spec", action="store_true", help="update spec/baseline.json and spec/capabilities.json after tests pass")
    parser.add_argument("--base", help="base revision for licence-scan")
    parser.add_argument("--tag", help="release tag to validate (for example v0.3.1)")
    parser.add_argument("--notes-file", type=Path, help="release notes file to validate")
    parser.add_argument("--write-notes", type=Path, help="write verified release notes text to PATH")
    parser.add_argument("--binary", type=Path, help="binary path for binary-size or docs-fmt")
    parser.add_argument("--target", help="target triple for binary-size")
    parser.add_argument("--require-tools", action="store_true", help="fail when a check is skipped (always on in CI and in the ci, release, publish and security profiles)")
    parser.add_argument("--require-licence-index", action="store_true", help="fail when local licence index is missing")
    args = parser.parse_args(argv)

    if args.list:
        for check in CHECKS:
            profiles = ", ".join(check.profiles)
            hosts = "" if check.hosts == ALL_HOSTS else f" (only {', '.join(check.hosts)})"
            print(f"{check.name:22s} [{profiles}]{hosts}  {check.summary}")
        return 0

    host = host_os()
    if args.checks:
        selected = [CHECKS_BY_NAME[name] for name in args.checks]
        for check in selected:
            if host not in check.hosts:
                print(f"gate: FAIL at {check.name}: the check runs only on {', '.join(check.hosts)}, not on {host}", file=sys.stderr)
                return 1
    else:
        selected = checks_for_profile(args.profile, host)
        for check in checks_for_profile(args.profile):
            if check not in selected:
                print(f"gate [{args.profile}]: not for this host ({host}): {check.name} runs only on {', '.join(check.hosts)}", flush=True)
    ctx = GateContext(
        root=ROOT,
        profile=args.profile,
        explicit_checks=set(args.checks or ()),
        update_spec=args.update_spec,
        base=args.base,
        tag=args.tag,
        notes_file=args.notes_file,
        write_notes=args.write_notes,
        binary=args.binary,
        target=args.target,
        require_tools=args.require_tools,
        require_licence_index=args.require_licence_index,
    )

    started = time.monotonic()
    skips: list[str] = []
    for check in selected:
        t0 = time.monotonic()
        print(f"gate [{args.profile}]: {check.name} ({time.strftime('%H:%M:%S', time.gmtime())} UTC)", flush=True)
        result = evaluate(check, ctx)
        elapsed = _duration(time.monotonic() - t0)
        if result.status is Status.FAIL:
            print(f"gate: FAIL at {check.name} after {elapsed}: {result.reason}", file=sys.stderr, flush=True)
            return 1
        if result.status is Status.SKIP:
            skips.append(check.name)
            print(f"gate [{args.profile}]: SKIP {check.name} ({result.reason})", flush=True)
            continue
        print(f"gate [{args.profile}]: PASS {check.name} ({elapsed})", flush=True)

    passed = len(selected) - len(skips)
    total = _duration(time.monotonic() - started)
    if skips:
        print(f"gate [{args.profile}]: {passed} checks passed and {len(skips)} did not run ({', '.join(skips)}) in {total}", flush=True)
    else:
        print(f"gate [{args.profile}]: all {passed} checks passed in {total}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
