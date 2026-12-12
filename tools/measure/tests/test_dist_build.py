import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT / "tools/measure"), str(ROOT / "scripts")]
import dist_build
import workflow_yaml

LEDGER = ROOT / "tools/measure/size_ledger.py"
CALL = '$(python -B tools/measure/dist_build.py rustflags "$TARGET")'
OUTLINER = "-Cllvm-args=-enable-machine-outliner"
SIZE_FLAG = re.compile(r"-Cllvm-args=\S+")
BUILD_STEPS = {
    ".github/workflows/release.yml": "Build the stripped binary",
    ".github/workflows/benchmarks.yml": "Build stripped Weavon dist binary",
}


def stub(folder: Path, name: str, body: str) -> None:
    path = folder / name
    path.write_text("#!/bin/sh\n" + body, encoding="utf-8")
    path.chmod(0o755)


def build_step(rel: str) -> tuple[str, list[str]]:
    """The `run:` script of the dist build step of `rel` and the targets of its matrix."""
    data = workflow_yaml.loads((ROOT / rel).read_text(encoding="utf-8"))
    for job in data["jobs"].values():
        for step in job.get("steps") or []:
            if step.get("name") == BUILD_STEPS[rel]:
                include = job["strategy"]["matrix"]["include"]
                return step["run"], [entry["target"] for entry in include]
    raise AssertionError(f"{rel} has no step {BUILD_STEPS[rel]!r}")


def measured_flags(target: str) -> list[str]:
    return SIZE_FLAG.findall(dist_build.build_env(ROOT, target, {})["RUSTFLAGS"])


@unittest.skipIf(os.name == "nt" or shutil.which("bash") is None, "the workflow steps are bash scripts")
class PublishedBuildFlags(unittest.TestCase):
    """The release and benchmark builds pass the size flags of the build that CI measures."""

    def published_flags(self, run: str, target: str) -> list[str]:
        with tempfile.TemporaryDirectory(prefix="weavon-dist-flags-") as tmp:
            folder = Path(tmp)
            (folder / "bin").mkdir()
            gcc_ld = folder / "sysroot/lib/rustlib/x86_64-unknown-linux-gnu/bin/gcc-ld"
            gcc_ld.mkdir(parents=True)
            stub(gcc_ld, "ld.lld", "exit 0\n")
            stub(folder / "bin", "rustc", f'[ "$1" = -vV ] && echo "host: x86_64-unknown-linux-gnu" || echo "{folder / "sysroot"}"\n')
            stub(folder / "bin", "cargo", (
                f'printf "%s" "$RUSTFLAGS" > "{folder / "rustflags"}"\n'
                'mkdir -p "target/$TARGET/dist" && printf "#!/bin/sh\\n" > "target/$TARGET/dist/weavon"\n'
                'chmod +x "target/$TARGET/dist/weavon"\n'
            ))
            stub(folder / "bin", "python", f'exec "{sys.executable}" "$@"\n')
            (folder / "work").mkdir()
            (folder / "work/tools").symlink_to(ROOT / "tools")
            env = {"PATH": f"{folder / 'bin'}:/usr/bin:/bin", "HOME": tmp, "TARGET": target, "EXE_EXT": ""}
            done = subprocess.run(["bash", "-eo", "pipefail", "-c", run], cwd=folder / "work", env=env, capture_output=True, text=True)
            self.assertEqual(done.returncode, 0, done.stderr)
            return SIZE_FLAG.findall((folder / "rustflags").read_text(encoding="utf-8"))

    def test_each_published_target_gets_the_measured_size_flags(self) -> None:
        for rel in BUILD_STEPS:
            run, targets = build_step(rel)
            for target in targets:
                with self.subTest(workflow=rel, target=target):
                    self.assertEqual(self.published_flags(run, target), measured_flags(target))

    def test_the_x86_64_linux_release_turns_on_the_machine_outliner(self) -> None:
        run, _ = build_step(".github/workflows/release.yml")
        for target in ("x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl"):
            with self.subTest(target=target):
                self.assertIn(OUTLINER, self.published_flags(run, target))
                self.assertIn(OUTLINER, measured_flags(target))

    def test_planted_fault_release_build_without_the_size_flags(self) -> None:
        run, _ = build_step(".github/workflows/release.yml")
        self.assertIn(CALL, run)
        self.assertEqual(self.published_flags(run.replace(CALL, ""), "x86_64-unknown-linux-gnu"), [])


@unittest.skipIf(os.name == "nt", "the fake cargo is a POSIX shell script")
class Probe(unittest.TestCase):
    """`size_ledger.py --probe STEP` builds without and with STEP and reports the saving."""

    def probe(self, cargo_body: str, *args: str) -> subprocess.CompletedProcess:
        with tempfile.TemporaryDirectory(prefix="weavon-probe-") as tmp:
            folder = Path(tmp)
            (folder / "bin").mkdir()
            stub(folder / "bin", "cargo", cargo_body)
            env = {**os.environ, "PATH": f"{folder / 'bin'}{os.pathsep}{os.environ['PATH']}", "CARGO_TARGET_DIR": str(folder / "target")}
            return subprocess.run([sys.executable, "-B", str(LEDGER), *args], env=env, capture_output=True, text=True)

    @staticmethod
    def fake_cargo(with_bytes: int, without_bytes: int) -> str:
        return (
            'while [ "$1" != --target ]; do shift; done\n'
            'out="$CARGO_TARGET_DIR/$2/dist"; mkdir -p "$out"\n'
            f'case " $RUSTFLAGS " in *" {OUTLINER} "*) n={with_bytes};; *) n={without_bytes};; esac\n'
            'head -c "$n" /dev/zero > "$out/weavon"\n'
        )

    def test_the_probe_prints_the_bytes_that_the_step_saves(self) -> None:
        done = self.probe(self.fake_cargo(900, 1000), "--probe", "x86-64-linux-outliner", "--target", "x86_64-unknown-linux-gnu", "--json")
        self.assertEqual(done.returncode, 0, done.stderr)
        report = json.loads(done.stdout)
        self.assertEqual((report["without_bytes"], report["with_bytes"], report["saved_bytes"]), (1000, 900, 100))

    def test_planted_fault_a_step_that_saves_nothing_fails(self) -> None:
        done = self.probe(self.fake_cargo(1000, 1000), "--probe", "x86-64-linux-outliner", "--target", "x86_64-unknown-linux-gnu", "--json")
        self.assertEqual(done.returncode, 1, done.stdout + done.stderr)
        self.assertEqual(json.loads(done.stdout)["saved_bytes"], 0)

    def test_a_step_of_another_target_is_refused(self) -> None:
        done = self.probe(self.fake_cargo(900, 1000), "--probe", "aarch64-outliner", "--target", "x86_64-unknown-linux-gnu")
        self.assertEqual(done.returncode, 2)
        self.assertIn("does not apply to x86_64-unknown-linux-gnu", done.stderr)


if __name__ == "__main__":
    unittest.main()
