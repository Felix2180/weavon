import contextlib
import dataclasses
import fcntl
import importlib.util
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
COMMAND_SECONDS = 3600
TARGET_LIMIT_BYTES = 20 * 2**30


class KitError(Exception):
    """A part cannot run. This is not a difference between the two sides."""


def git(*args, repo=REPO):
    done = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise KitError(f"git {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout.rstrip("\n")


def entries(folder, pattern="*"):
    """The sorted children of `folder` that match `pattern`, without hidden files and the `._` companion files of macOS."""
    return sorted(path for path in Path(folder).glob(pattern) if not path.name.startswith("."))


def tail(text, lines=12):
    return "\n".join(text.rstrip().splitlines()[-lines:])


_children = {}
_stopping = False
_children_lock = threading.Lock()


def start_in_own_group(argv, **options):
    with _children_lock:
        if _stopping:
            raise KitError("the kit is stopping")
        process = subprocess.Popen(argv, start_new_session=True, **options)
        _children[process.pid] = process
    return process


def stop(process):
    with contextlib.suppress(ProcessLookupError, PermissionError):
        os.killpg(process.pid, signal.SIGKILL)
    process.wait()
    with _children_lock:
        _children.pop(process.pid, None)


def stop_all():
    global _stopping
    with _children_lock:
        _stopping = True
        running = list(_children.values())
    for process in running:
        stop(process)


def run_limited(argv, what, limit, **options):
    process = start_in_own_group(argv, **options)
    try:
        out, err = process.communicate(timeout=limit)
    except subprocess.TimeoutExpired as error:
        stop(process)
        for stream in (process.stdout, process.stderr):
            if stream:
                stream.close()
        shown = error.stdout.decode(errors="replace") if isinstance(error.stdout, bytes) else error.stdout or ""
        raise KitError(f"{what} ran longer than {limit} s, and the kit stopped it. Last output:\n{tail(shown)}") from None
    except BaseException:
        stop(process)
        raise
    with _children_lock:
        _children.pop(process.pid, None)
        if _stopping:
            raise KitError(f"{what} was stopped")
    return subprocess.CompletedProcess(argv, process.returncode, out, err)


@contextlib.contextmanager
def end_children_with_the_kit():
    def handler(number, _frame):
        stop_all()
        raise KitError(f"stopped by {signal.Signals(number).name}")

    global _stopping
    numbers = (signal.SIGTERM, signal.SIGHUP, signal.SIGINT)
    saved = {number: signal.signal(number, handler) for number in numbers}
    try:
        yield
    finally:
        stop_all()
        with _children_lock:
            _stopping = False
        for number, previous in saved.items():
            signal.signal(number, previous)


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def kit_folder():
    """The folder for the worktrees, the run folders and the lock. A worktree has thousands of small files."""
    given = os.environ.get("SAME_BEHAVIOUR_DIR")
    return Path(given) if given else Path.home() / ".cache" / "weavon-same-behaviour"


def target_folder():
    """The folder for the Cargo build output of both sides. It holds a few large files."""
    given = os.environ.get("SAME_BEHAVIOUR_TARGET")
    return Path(given) if given else Path(os.environ.get("TMPDIR") or tempfile.gettempdir()) / "same-behaviour-target"


def disk_usage(path):
    """Returns the bytes that `path` uses on the disk, with the block size of the file system."""
    if not Path(path).exists():
        return 0
    done = subprocess.run(["du", "-sk", str(path)], capture_output=True, text=True, check=False)
    return int(done.stdout.split()[0]) * 1024 if done.returncode == 0 and done.stdout else 0


@dataclasses.dataclass
class Side:
    role: str
    sha: str
    root: Path
    target: Path
    bins: Path
    built: set = dataclasses.field(default_factory=set)

    def env(self, extra=None):
        env = dict(
            os.environ,
            CARGO_TARGET_DIR=str(self.target),
            CARGO_TERM_COLOR="never",
            CARGO_PROFILE_DEV_DEBUG="0",
            CARGO_PROFILE_TEST_DEBUG="0",
        )
        env.update(extra or {})
        return env

    def run(self, argv, extra_env=None, merge=True, limit=COMMAND_SECONDS):
        argv = [str(arg) for arg in argv]
        return run_limited(
            argv,
            f"{self.role} {Path(argv[0]).name} {' '.join(argv[1:3])}",
            limit,
            cwd=self.root,
            env=self.env(extra_env),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT if merge else subprocess.PIPE,
            text=True,
            errors="replace",
        )

    def cargo(self, args, extra_env=None, check=True, merge=True):
        done = self.run(["cargo", *args], extra_env, merge)
        if check and done.returncode != 0:
            raise KitError(f"{self.role} cargo {' '.join(args)} failed:\n{tail(done.stdout + (done.stderr or ''))}")
        return done

    def build(self, profile, packages, programs):
        """Builds `packages` once for each profile. It copies `programs` out of the target folder shared by both sides."""
        key = (profile, tuple(packages))
        if key in self.built:
            return
        profile_args = [] if profile == "debug" else ["--profile", profile]
        self.cargo(["build", *profile_args, *(arg for name in packages for arg in ("-p", name))])
        for name in programs:
            copy = self.program(profile, name)
            copy.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(self.target / profile / name, copy)
        self.built.add(key)

    def program(self, profile, name):
        return self.bins / profile / name


@dataclasses.dataclass
class Sides:
    base: Side
    head: Side
    run_dir: Path


def place(repo, root, sha):
    if (root / ".git").exists():
        try:
            common = ("rev-parse", "--path-format=absolute", "--git-common-dir")
            if git(*common, repo=root) == git(*common, repo=repo):
                git("checkout", "--detach", "--force", "--quiet", sha, repo=root)
                git("clean", "-ffdxq", repo=root)
                return
        except KitError:
            pass
        shutil.rmtree(root, ignore_errors=True)
    git("worktree", "prune", repo=repo)
    git("worktree", "add", "--detach", "--force", "--quiet", str(root), sha, repo=repo)


@contextlib.contextmanager
def exclusive(lock_file):
    with open(lock_file, "a") as handle:
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            print("same-behaviour: waiting for another run to end", file=sys.stderr)
            fcntl.flock(handle, fcntl.LOCK_EX)
        yield


def delete_target_above(limit, target):
    used = disk_usage(target)
    if used <= limit:
        return 0
    try:
        shutil.rmtree(target)
    except OSError as error:
        raise KitError(f"{target} uses {used / 2**30:.1f} GiB, above the limit, and the kit cannot delete it: {error}") from None
    return used


@contextlib.contextmanager
def checkouts(base_ref, head_ref, repo=REPO, folder=None, target=None, target_limit=TARGET_LIMIT_BYTES):
    """Yields `Sides` for two Git references.

    The kit folder keeps one worktree for each side, and the target folder keeps
    the build output that both sides share. The next run reuses both. Each run
    makes a run folder in the kit folder, puts every temporary file there, and
    deletes it on exit, also after a failure. When both references name the same
    commit, both sides are one `Side` and the kit builds once.
    """
    folder = Path(folder) if folder else kit_folder()
    target = Path(target) if target else target_folder()
    shas = {role: git("rev-parse", "--verify", f"{ref}^{{commit}}", repo=repo) for role, ref in
            (("base", base_ref), ("head", head_ref))}
    folder.mkdir(parents=True, exist_ok=True)
    with exclusive(folder / "lock"):
        if deleted := delete_target_above(target_limit, target):
            print(
                f"same-behaviour: {target} used {deleted / 2**30:.1f} GiB, above the limit of {target_limit / 2**30:.0f} GiB. "
                "The kit deleted it, and this run builds again.",
                file=sys.stderr,
            )
        for orphan in entries(folder, "run-*"):
            shutil.rmtree(orphan, ignore_errors=True)
        run_dir = Path(tempfile.mkdtemp(prefix="run-", dir=folder))
        saved = os.environ.get("TMPDIR"), tempfile.tempdir
        os.environ["TMPDIR"] = tempfile.tempdir = str(run_dir)
        try:
            def side(role, sha):
                place(repo, folder / role, sha)
                return Side(role, sha, folder / role, target, run_dir / f"bin-{role}")

            base = side("base", shas["base"])
            head = base if shas["head"] == shas["base"] else side("head", shas["head"])
            yield Sides(base, head, run_dir)
        finally:
            shutil.rmtree(run_dir, ignore_errors=True)
            tempfile.tempdir = saved[1]
            if saved[0] is None:
                os.environ.pop("TMPDIR", None)
            else:
                os.environ["TMPDIR"] = saved[0]


def clean(folder=None, target=None, repo=REPO):
    folder = Path(folder or kit_folder())
    folder.mkdir(parents=True, exist_ok=True)
    with exclusive(folder / "lock"):
        used = disk_usage(folder) + disk_usage(target or target_folder())
        for path in folder.iterdir():
            if path.name != "lock":
                shutil.rmtree(path, ignore_errors=True) if path.is_dir() else path.unlink(missing_ok=True)
        shutil.rmtree(target or target_folder(), ignore_errors=True)
    subprocess.run(["git", "-C", str(repo), "worktree", "prune"], capture_output=True, check=False)
    print(f"same-behaviour: --clean deleted {used / 2**30:.1f} GiB", file=sys.stderr)
