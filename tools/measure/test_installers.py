"""Tests of the release installers `install.sh` and `install.ps1`.

`install.sh` runs end to end against a local HTTP server that serves a fake
release. The fake `weavon` is a small shell script. The tests also check
that both installers, the release workflow and the `cargo binstall`
metadata use the same archive names.

Run: python3 -B -m unittest tools/measure/test_installers.py
"""

import functools
import hashlib
import http.server
import io
import os
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
INSTALL_SH = ROOT / "install.sh"
INSTALL_PS1 = ROOT / "install.ps1"
RELEASE = ROOT / ".github" / "workflows" / "release.yml"
CLI_MANIFEST = ROOT / "crates" / "weavon-cli" / "Cargo.toml"
TAG = "v0.1.0"
FAKE_WEAVON = b"#!/bin/sh\necho 'weavon 0.1.0'\n"
OTHER_PANDOC = b"#!/bin/sh\necho 'pandoc 3.13'\n"
UNIX_TARGET = "x86_64-unknown-linux-gnu"


def host_target():
    """Returns the target that install.sh detects, or None on other systems."""
    system = {"Darwin": "apple-darwin", "Linux": "unknown-linux-gnu"}.get(platform.system())
    arch = {"arm64": "aarch64", "aarch64": "aarch64", "x86_64": "x86_64",
            "amd64": "x86_64"}.get(platform.machine().lower())
    if system is None or arch is None:
        return None
    if system == "apple-darwin" and arch == "x86_64":
        translated = subprocess.run(["sysctl", "-n", "sysctl.proc_translated"],
                                    capture_output=True, text=True, check=False)
        if translated.stdout.strip() == "1":
            arch = "aarch64"
    return f"{arch}-{system}"


def write_release(root, target, tamper=False, binary=FAKE_WEAVON):
    """Writes the archive and the checksum file of a fake release."""
    folder = Path(root) / TAG
    folder.mkdir(parents=True, exist_ok=True)
    name = f"weavon-{TAG}-{target}"
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
        directory = tarfile.TarInfo(name)
        directory.type = tarfile.DIRTYPE
        directory.mode = 0o755
        tar.addfile(directory)
        member = tarfile.TarInfo(f"{name}/weavon")
        member.size = len(binary)
        member.mode = 0o755
        tar.addfile(member, io.BytesIO(binary))
    data = buffer.getvalue()
    (folder / f"{name}.tar.gz").write_bytes(data)
    digest = hashlib.sha256(data + (b"x" if tamper else b"")).hexdigest()
    (folder / f"{name}.tar.gz.sha256").write_text(f"{digest}  {name}.tar.gz\n")


class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        self.server.paths.append(self.path)


class Release:
    """A fake release on a local HTTP server."""

    def __init__(self, root):
        handler = functools.partial(QuietHandler, directory=str(root))
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.server.paths = []
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}"

    def close(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join()


@unittest.skipUnless(shutil.which("sh") and shutil.which("curl") and shutil.which("tar"),
                     "install.sh needs sh, curl and tar")
class InstallShTest(unittest.TestCase):
    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="weavon-installer-"))
        self.home = self.temp / "home"
        self.home.mkdir()
        self.bin = self.temp / "bin"
        self.release = self.temp / "release"
        self.server = Release(self.release)

    def tearDown(self):
        self.server.close()
        shutil.rmtree(self.temp, ignore_errors=True)

    def run_installer(self, *args, target=UNIX_TARGET, extra=None):
        env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(self.home),
            "SHELL": "/bin/zsh",
            "NO_COLOR": "1",
            "WEAVON_RELEASE_BASE_URL": self.server.url,
        }
        if target is not None:
            env["WEAVON_TARGET"] = target
        env.update(extra or {})
        return subprocess.run(["sh", str(INSTALL_SH), "--version", TAG, "--dir", str(self.bin),
                               *args], env=env, capture_output=True, text=True, check=False,
                              timeout=60)

    def keeps_modes(self):
        probe = self.temp / "mode-probe"
        probe.write_bytes(b"")
        probe.chmod(0o640)
        return probe.stat().st_mode & 0o777 == 0o640

    def assert_weavon_runs(self, path):
        self.assertTrue(os.access(path, os.X_OK), path)
        if self.keeps_modes():
            self.assertEqual(path.stat().st_mode & 0o777, 0o755)
        result = subprocess.run([str(path), "--version"], capture_output=True, text=True,
                                check=True)
        self.assertEqual(result.stdout, "weavon 0.1.0\n")

    def leftovers(self):
        return sorted(p.name for p in self.bin.glob(".weavon.install.*")) if self.bin.exists() else []

    def test_syntax_is_posix_sh(self):
        result = subprocess.run(["sh", "-n", str(INSTALL_SH)], capture_output=True, text=True,
                                check=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(os.access(INSTALL_SH, os.X_OK), "install.sh is executable")
        if shutil.which("shellcheck"):
            check = subprocess.run(["shellcheck", "-s", "sh", str(INSTALL_SH)],
                                   capture_output=True, text=True, check=False)
            self.assertEqual(check.returncode, 0, check.stdout)

    def test_fresh_install_detects_the_target_and_verifies_the_binary(self):
        target = host_target()
        if target is None:
            self.skipTest("install.sh has no target for this system")
        write_release(self.release, target)
        result = self.run_installer(target=None)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_weavon_runs(self.bin / "weavon")
        archive = f"/{TAG}/weavon-{TAG}-{target}.tar.gz"
        self.assertEqual(self.server.server.paths, [archive, f"{archive}.sha256"])
        self.assertIn("checked the SHA-256 checksum", result.stdout)
        self.assertIn(f"installed weavon 0.1.0 to {self.bin}/weavon", result.stdout)
        zshrc = self.home / ".zshrc"
        self.assertTrue(zshrc.is_file(), "install.sh should add install dir to ~/.zshrc")
        self.assertIn(f'export PATH="{self.bin}:$PATH"', zshrc.read_text())
        self.assertIn(f"added {self.bin} to PATH in {zshrc}", result.stdout)
        self.assertIn("weavon doctor", result.stdout)
        self.assertNotIn("\033[", result.stdout)
        self.assertEqual(self.leftovers(), [])
        self.assertFalse((self.bin / "pandoc").exists())

    def test_no_modify_path_and_idempotent_profile_updates(self):
        write_release(self.release, UNIX_TARGET)
        no_mod = self.run_installer("--no-modify-path")
        self.assertEqual(no_mod.returncode, 0, no_mod.stderr)
        zshrc = self.home / ".zshrc"
        self.assertFalse(zshrc.exists(), "--no-modify-path must not touch ~/.zshrc")
        self.assertIn(f"{self.bin} is not on your PATH", no_mod.stdout)
        self.assertIn(f"echo 'export PATH=\"{self.bin}:$PATH\"' >> ~/.zshrc", no_mod.stdout)

        env_no_mod = self.run_installer(extra={"WEAVON_NO_MODIFY_PATH": "1"})
        self.assertEqual(env_no_mod.returncode, 0, env_no_mod.stderr)
        self.assertFalse(zshrc.exists(), "WEAVON_NO_MODIFY_PATH=1 must not touch ~/.zshrc")

        first = self.run_installer()
        self.assertEqual(first.returncode, 0, first.stderr)
        content_first = zshrc.read_text()
        self.assertEqual(content_first.count(str(self.bin)), 1)

        second = self.run_installer()
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertEqual(zshrc.read_text(), content_first, "profile update must be idempotent")
        self.assertIn("already adds", second.stdout)

        fish_run = self.run_installer(extra={"SHELL": "/usr/bin/fish"})
        self.assertEqual(fish_run.returncode, 0, fish_run.stderr)
        fish_cfg = self.home / ".config" / "fish" / "config.fish"
        self.assertTrue(fish_cfg.is_file())
        self.assertIn(f"fish_add_path '{self.bin}'", fish_cfg.read_text())

    def test_a_version_without_v_and_a_second_install_work(self):
        write_release(self.release, UNIX_TARGET)
        first = self.run_installer()
        self.assertEqual(first.returncode, 0, first.stderr)
        env = {"PATH": f"{self.bin}:{os.environ.get('PATH', '')}"}
        second = self.run_installer(extra=env)
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertNotIn("not on your PATH", second.stdout)
        self.assert_weavon_runs(self.bin / "weavon")

    def test_a_tampered_checksum_installs_nothing(self):
        write_release(self.release, UNIX_TARGET, tamper=True)
        result = self.run_installer()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("SHA-256 checksum", result.stderr)
        self.assertIn("does not match", result.stderr)
        self.assertFalse((self.bin / "weavon").exists())
        self.assertEqual(self.leftovers(), [])
        self.bin.mkdir(parents=True, exist_ok=True)
        (self.bin / "weavon").write_bytes(b"old program")
        again = self.run_installer()
        self.assertNotEqual(again.returncode, 0)
        self.assertEqual((self.bin / "weavon").read_bytes(), b"old program")

    def test_as_pandoc_links_refuses_a_foreign_pandoc_and_uninstall_cleans_up(self):
        write_release(self.release, UNIX_TARGET)
        result = self.run_installer("--as-pandoc")
        self.assertEqual(result.returncode, 0, result.stderr)
        link = self.bin / "pandoc"
        self.assertTrue(link.is_symlink())
        self.assertEqual(os.readlink(link), "weavon")
        self.assert_weavon_runs(link)
        again = self.run_installer(extra={"WEAVON_AS_PANDOC": "1"})
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertEqual(os.readlink(link), "weavon")

        removed = self.run_installer("--uninstall")
        self.assertEqual(removed.returncode, 0, removed.stderr)
        self.assertFalse((self.bin / "weavon").exists())
        self.assertFalse(link.exists() or link.is_symlink())

        link.write_bytes(OTHER_PANDOC)
        link.chmod(0o755)
        refused = self.run_installer("--as-pandoc")
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("is not a link to weavon", refused.stderr)
        self.assertIn("--force", refused.stderr)
        self.assertEqual(link.read_bytes(), OTHER_PANDOC)
        self.assertFalse((self.bin / "weavon").exists(), "a refused link changes nothing")
        self.assertEqual(self.server.server.paths, [
            f"/{TAG}/weavon-{TAG}-{UNIX_TARGET}.tar.gz",
            f"/{TAG}/weavon-{TAG}-{UNIX_TARGET}.tar.gz.sha256",
        ] * 2)

        plain = self.run_installer()
        self.assertEqual(plain.returncode, 0, plain.stderr)
        kept = self.run_installer("--uninstall")
        self.assertEqual(kept.returncode, 0, kept.stderr)
        self.assertIn("kept", kept.stdout)
        self.assertFalse((self.bin / "weavon").exists())
        self.assertEqual(link.read_bytes(), OTHER_PANDOC)

        forced = self.run_installer("--as-pandoc", "--force")
        self.assertEqual(forced.returncode, 0, forced.stderr)
        self.assertTrue(link.is_symlink())
        self.assertEqual(os.readlink(link), "weavon")

    def test_help_and_bad_options(self):
        result = subprocess.run(["sh", str(INSTALL_SH), "--help"], capture_output=True,
                                text=True, check=False)
        self.assertEqual(result.returncode, 0)
        for word in ("--version TAG", "--dir DIR", "--as-pandoc", "--force", "--no-modify-path",
                     "--uninstall", "WEAVON_RELEASE_BASE_URL"):
            self.assertIn(word, result.stdout)
        bad = self.run_installer("--colour")
        self.assertNotEqual(bad.returncode, 0)
        self.assertIn("unknown option '--colour'", bad.stderr)
        missing = subprocess.run(["sh", str(INSTALL_SH), "--dir"], capture_output=True,
                                 text=True, check=False)
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn("needs a value", missing.stderr)

    def test_refuses_a_directory_at_the_binary_destination(self):
        write_release(self.release, UNIX_TARGET)
        dest = self.bin / "weavon"
        dest.mkdir(parents=True)
        result = self.run_installer()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("is a folder", result.stderr)
        self.assertNotIn("installed ", result.stdout)
        self.assertTrue(dest.is_dir())
        self.assertEqual(list(dest.iterdir()), [])
        self.assertEqual(self.leftovers(), [])

    def test_musl_target_installs_via_override(self):
        musl_target = "x86_64-unknown-linux-musl"
        write_release(self.release, musl_target)
        result = self.run_installer(target=musl_target)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_weavon_runs(self.bin / "weavon")
        archive = f"/{TAG}/weavon-{TAG}-{musl_target}.tar.gz"
        self.assertEqual(self.server.server.paths, [archive, f"{archive}.sha256"])

    def test_android_termux_detects_aarch64_musl(self):
        musl_target = "aarch64-unknown-linux-musl"
        write_release(self.release, musl_target)
        fake_bin = self.temp / "fake-bin"
        fake_bin.mkdir()
        fake_uname = fake_bin / "uname"
        fake_uname.write_text(
            "#!/bin/sh\n"
            "case \"$1\" in\n"
            "  -s) echo Linux ;;\n"
            "  -m) echo aarch64 ;;\n"
            "  -o) echo Android ;;\n"
            "  *) echo Linux ;;\n"
            "esac\n"
        )
        fake_uname.chmod(0o755)
        env = {"PATH": f"{fake_bin}:{os.environ.get('PATH', '/usr/bin:/bin')}"}
        result = self.run_installer(target=None, extra=env)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assert_weavon_runs(self.bin / "weavon")
        archive = f"/{TAG}/weavon-{TAG}-{musl_target}.tar.gz"
        self.assertEqual(self.server.server.paths, [archive, f"{archive}.sha256"])

    def test_fails_when_installed_binary_fails_version_check(self):
        failing = b"#!/bin/sh\ncase \"$0\" in */bin/weavon) exit 1 ;; esac\necho 'weavon 0.1.0'\n"
        write_release(self.release, UNIX_TARGET, binary=failing)
        result = self.run_installer()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("failed to run", result.stderr)
        self.assertNotIn("installed weavon", result.stdout)
        self.assertEqual(self.leftovers(), [])


class ReleaseNamesTest(unittest.TestCase):
    """The installers, the workflow and the binstall metadata use the same names."""

    @classmethod
    def setUpClass(cls):
        cls.release = RELEASE.read_text()
        cls.sh = INSTALL_SH.read_text()
        cls.ps1 = INSTALL_PS1.read_text()
        cls.manifest = CLI_MANIFEST.read_text()
        cls.targets = set(re.findall(r"^\s*- target: (\S+)$", cls.release, re.MULTILINE))

    def test_the_workflow_builds_each_target_and_publishes_checksums(self):
        self.assertEqual(self.targets, {
            "aarch64-apple-darwin", "x86_64-apple-darwin", "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-musl",
            "aarch64-unknown-linux-musl", "x86_64-pc-windows-msvc",
        })
        self.assertIn('name="weavon-${GITHUB_REF_NAME}-$TARGET"', self.release)
        self.assertIn('archive="$name.zip"', self.release)
        self.assertIn('archive="$name.tar.gz"', self.release)
        self.assertIn('sha256sum "$archive" > "$archive.sha256"', self.release)
        self.assertIn('cp "target/$TARGET/dist/$binary" "$name/"', self.release)
        self.assertIn("SHA256SUMS.txt", self.release)
        self.assertIn('cargo build --locked --profile dist --target "$TARGET" -p weavon-cli '
                      "--bin weavon", self.release)
        self.assertNotIn("profile.dist.inherits", self.release)

    def test_install_sh_uses_the_release_names(self):
        self.assertIn('base_url="${WEAVON_RELEASE_BASE_URL:-$REPO_URL/releases/download}"',
                      self.sh)
        self.assertIn('REPO_URL="https://github.com/weavon/weavon"', self.sh)
        self.assertIn('archive="weavon-$tag-$target.tar.gz"', self.sh)
        self.assertIn('url="$base_url/$tag/$archive"', self.sh)
        self.assertIn('"$url.sha256"', self.sh)
        self.assertIn('binary="$work/unpacked/weavon-$tag-$target/weavon"', self.sh)
        unix = {t for t in self.targets if "windows" not in t}
        detected = {f"{arch}-{system}" for arch in ("aarch64", "x86_64")
                    for system in ("apple-darwin", "unknown-linux-gnu", "unknown-linux-musl")}
        self.assertEqual(detected, unix)
        for part in ('arch_part="aarch64"', 'arch_part="x86_64"', 'os_part="apple-darwin"',
                     'os_part="unknown-linux-gnu"', 'os_part="unknown-linux-musl"'):
            self.assertIn(part, self.sh)

    def test_install_ps1_uses_the_release_names_and_sha256(self):
        self.assertIn("$Target = 'x86_64-pc-windows-msvc'", self.ps1)
        self.assertIn("x86_64-pc-windows-msvc", self.targets)
        self.assertIn("$RepoUrl = 'https://github.com/weavon/weavon'", self.ps1)
        self.assertIn('$ReleaseBaseUrl = "$RepoUrl/releases/download"', self.ps1)
        self.assertIn('$archive = "weavon-$Tag-$Target.zip"', self.ps1)
        self.assertIn('$url = "$ReleaseBaseUrl/$Tag/$archive"', self.ps1)
        self.assertIn('-Uri "$url.sha256"', self.ps1)
        self.assertIn('Join-Path $unpacked "weavon-$Tag-$Target\\weavon.exe"', self.ps1)
        self.assertIn("Get-FileHash -Algorithm SHA256", self.ps1)
        self.assertIn("-split '\\s+')[0].ToLowerInvariant()", self.ps1)
        self.assertIn("$expected.Length -ne 64 -or $expected -ne $actual", self.ps1)
        self.assertIn("Join-Path $env:LOCALAPPDATA 'Programs\\Weavon\\bin'", self.ps1)
        self.assertNotRegex(self.ps1, r"(?m)^\s*exit\b", "iex must not close the shell")
        for name in ("Version", "InstallDir", "AsPandoc", "Force", "Uninstall", "ReleaseBaseUrl"):
            self.assertRegex(self.ps1, rf"\] \${name}\b")

    def test_install_ps1_parses(self):
        pwsh = shutil.which("pwsh") or shutil.which("powershell")
        if pwsh is None:
            self.skipTest("PowerShell is not installed")
        script = ("$errors = $null; [void][System.Management.Automation.Language.Parser]::"
                  f"ParseFile('{INSTALL_PS1}', [ref]$null, [ref]$errors); "
                  "if ($errors) { $errors | ForEach-Object { $_.ToString() }; exit 1 }")
        result = subprocess.run([pwsh, "-NoProfile", "-Command", script], capture_output=True,
                                text=True, check=False)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_binstall_metadata_matches_the_release(self):
        archive = "weavon-v{ version }-{ target }"
        self.assertIn(f'pkg-url = "{{ repo }}/releases/download/v{{ version }}/{archive}.tar.gz"',
                      self.manifest)
        self.assertIn(f'bin-dir = "{archive}/{{ bin }}{{ binary-ext }}"', self.manifest)
        self.assertIn('pkg-fmt = "tgz"', self.manifest)
        windows = self.manifest.split("[package.metadata.binstall.overrides.x86_64-pc-windows-msvc]")
        self.assertEqual(len(windows), 2)
        self.assertIn(f'pkg-url = "{{ repo }}/releases/download/v{{ version }}/{archive}.zip"',
                      windows[1])
        self.assertIn('pkg-fmt = "zip"', windows[1])


if __name__ == "__main__":
    unittest.main()
