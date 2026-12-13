"""Tests of linux_packages.py on small .deb and .rpm files with the layout of cargo-deb and cargo-generate-rpm."""

from __future__ import annotations

import io
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import linux_packages  # noqa: E402

INSTALL_CHECK = Path(__file__).resolve().parents[1] / "packaging/linux/install-check.sh"
VERSION = "0.3.1"
DEB_FILES = {
    "/usr/bin/weavon": 0o755,
    "/usr/share/doc/weavon/LICENSE-MIT": 0o644,
    "/usr/share/doc/weavon/LICENSE-APACHE": 0o644,
}
RPM_FILES = {
    "/usr/bin/weavon": 0o755,
    "/usr/share/licenses/weavon/LICENSE-MIT": 0o644,
    "/usr/share/licenses/weavon/LICENSE-APACHE": 0o644,
}


def tar_bytes(files: dict[str, tuple[int, bytes]], compression: str) -> bytes:
    """A tar archive of `files` and of each folder above them, as cargo-deb writes it."""
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode=f"w:{compression}") as archive:
        folders = sorted({str(parent) for name in files for parent in Path(name).parents if str(parent) != "."})
        for folder in folders:
            info = tarfile.TarInfo(f"./{folder}/")
            info.type, info.mode = tarfile.DIRTYPE, 0o755
            archive.addfile(info)
        for name, (mode, content) in files.items():
            info = tarfile.TarInfo(name)
            info.mode, info.size = mode, len(content)
            archive.addfile(info, io.BytesIO(content))
    return buffer.getvalue()


def make_deb(name: str = "weavon", version: str = f"{VERSION}-1", licence: str | None = "MIT OR Apache-2.0",
             files: dict[str, int] = DEB_FILES, program: bytes = b"text\n") -> bytes:
    control = f"Package: {name}\nVersion: {version}\nArchitecture: all\nMaintainer: m\nDescription: d\n x\n"
    data = {f".{path}": (mode, program if path == "/usr/bin/weavon" else b"text\n") for path, mode in files.items()}
    if licence is not None:
        copyright_text = f"Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/\nLicense: {licence}\n"
        data["./usr/share/doc/weavon/copyright"] = (0o644, copyright_text.encode())
    members = [
        ("debian-binary", b"2.0\n"),
        ("control.tar.gz", tar_bytes({"./control": (0o644, control.encode())}, "gz")),
        ("data.tar.xz", tar_bytes(data, "xz")),
    ]
    out = b"!<arch>\n"
    for member, content in members:
        header = f"{member:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(content):<10}`\n".encode()
        out += header + content + b"\n" * (len(content) % 2)
    return out


def nul_strings(items) -> bytes:
    return b"".join(item.encode() + b"\0" for item in items)


def rpm_header(entries: list[tuple[int, int, bytes, int]]) -> bytes:
    index, store = b"", b""
    for tag, kind, value, count in entries:
        index += struct.pack(">IIII", tag, kind, len(store), count)
        store += value
    return b"\x8e\xad\xe8\x01\0\0\0\0" + struct.pack(">II", len(entries), len(store)) + index + store


def make_rpm(name: str = "weavon", version: str = VERSION, licence: str = "MIT OR Apache-2.0",
             files: dict[str, int] = RPM_FILES) -> bytes:
    folders = sorted({path.rsplit("/", 1)[0] + "/" for path in files})
    paths = list(files)
    header = rpm_header([
        (linux_packages.RPM_NAME, linux_packages.RPM_STRING, nul_strings([name]), 1),
        (linux_packages.RPM_VERSION, linux_packages.RPM_STRING, nul_strings([version]), 1),
        (linux_packages.RPM_LICENSE, linux_packages.RPM_STRING, nul_strings([licence]), 1),
        (linux_packages.RPM_FILEMODES, linux_packages.RPM_INT16,
         struct.pack(f">{len(paths)}H", *(0o100000 | files[path] for path in paths)), len(paths)),
        (linux_packages.RPM_DIRINDEXES, linux_packages.RPM_INT32,
         struct.pack(f">{len(paths)}I", *(folders.index(path.rsplit("/", 1)[0] + "/") for path in paths)), len(paths)),
        (linux_packages.RPM_BASENAMES, linux_packages.RPM_STRING_ARRAY, nul_strings(p.rsplit("/", 1)[1] for p in paths), len(paths)),
        (linux_packages.RPM_DIRNAMES, linux_packages.RPM_STRING_ARRAY, nul_strings(folders), len(folders)),
    ])
    signature = rpm_header([(1000, linux_packages.RPM_INT32, struct.pack(">I", len(header)), 1)])
    assert len(signature) % 8 == 4
    lead = b"\xed\xab\xee\xdb" + bytes(92)
    return lead + signature + bytes(-len(signature) % 8) + header


class LinuxPackageTests(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-linux-packages-")
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)

    def problems(self, data: bytes, suffix: str, version: str = VERSION) -> list[str]:
        path = self.folder / f"weavon{suffix}"
        path.write_bytes(data)
        return linux_packages.problems(linux_packages.read_package(path), version)

    def test_good_packages_have_no_problem(self) -> None:
        self.assertEqual(self.problems(make_deb(), ".deb"), [])
        self.assertEqual(self.problems(make_rpm(), ".rpm"), [])

    def test_a_prerelease_version_matches_the_crate_version(self) -> None:
        self.assertEqual(self.problems(make_deb(version="0.4.0~rc.1-1"), ".deb", "0.4.0-rc.1"), [])
        self.assertEqual(self.problems(make_rpm(version="0.4.0~rc.1"), ".rpm", "0.4.0-rc.1"), [])

    def test_each_invalid_package_gives_its_problem(self) -> None:
        no_program = {path: mode for path, mode in DEB_FILES.items() if path != "/usr/bin/weavon"}
        no_apache = {path: mode for path, mode in RPM_FILES.items() if not path.endswith("LICENSE-APACHE")}
        cases = [
            (make_deb(name="weavon-cli"), ".deb", "the package name is 'weavon-cli', expected 'weavon'"),
            (make_rpm(name="weavon-cli"), ".rpm", "the package name is 'weavon-cli', expected 'weavon'"),
            (make_deb(version="0.3.0-1"), ".deb", "the package version is '0.3.0', expected '0.3.1'"),
            (make_rpm(version="0.3.0"), ".rpm", "the package version is '0.3.0', expected '0.3.1'"),
            (make_deb(licence=None), ".deb", "the licence is '', expected 'MIT OR Apache-2.0'"),
            (make_rpm(licence="MIT"), ".rpm", "the licence is 'MIT', expected 'MIT OR Apache-2.0'"),
            (make_deb(files=no_program), ".deb", "the package has no file /usr/bin/weavon"),
            (make_rpm(files={**RPM_FILES, "/usr/bin/weavon": 0o644}), ".rpm", "/usr/bin/weavon has mode 644, expected 755"),
            (make_rpm(files=no_apache), ".rpm", "the package has no file /usr/share/licenses/weavon/LICENSE-APACHE"),
        ]
        for data, suffix, problem in cases:
            with self.subTest(problem=problem, suffix=suffix):
                self.assertEqual(self.problems(data, suffix), [problem])

    def test_a_file_that_is_not_a_package_is_an_error(self) -> None:
        cases = [
            (b"not a package", ".deb"),
            (make_deb()[:200], ".deb"),
            (b"not a package", ".rpm"),
            (make_rpm()[:150], ".rpm"),
            (make_deb(), ".tar.gz"),
        ]
        for data, suffix in cases:
            with self.subTest(suffix=suffix, size=len(data)):
                with self.assertRaises(linux_packages.PackageError):
                    self.problems(data, suffix)

    def test_choose_takes_the_package_of_this_cpu_from_a_release_folder(self) -> None:
        for target in ("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"):
            (self.folder / f"weavon-v{VERSION}-{target}.deb").write_bytes(b"")
            (self.folder / f"._weavon-v{VERSION}-{target}.deb").write_bytes(b"")
        chosen = linux_packages.choose(self.folder, ".deb", "aarch64")
        self.assertEqual(chosen.name, f"weavon-v{VERSION}-aarch64-unknown-linux-gnu.deb")
        with self.assertRaises(linux_packages.PackageError):
            linux_packages.choose(self.folder, ".deb", "riscv64")
        with self.assertRaises(linux_packages.PackageError):
            linux_packages.choose(self.folder, ".rpm", "aarch64")


# A weavon program with the output that install-check.sh expects.
PROGRAM = f"""#!/bin/sh
case "$1" in
  --version) echo "weavon {VERSION}" ;;
  *) printf '<h1 id="hello">Hello</h1>\\n<p>A <em>small</em> test.</p>\\n' ;;
esac
"""

# Stands in for dnf and rpm, because the test checks only the PATH layout of Fedora.
FEDORA_INSTALL = f"""set -eu
install -D -m 755 /check/weavon /usr/bin/weavon
for file in LICENSE-MIT LICENSE-APACHE; do echo text | install -D -m 644 /dev/stdin /usr/share/licenses/weavon/$file; done
printf '#!/bin/sh\\n' > /usr/local/bin/dnf
printf '#!/bin/sh\\ncase "$3" in %%{{VERSION}}) printf {VERSION} ;; %%{{NAME}}) printf weavon ;; *) printf "MIT OR Apache-2.0" ;; esac\\n' > /usr/local/bin/rpm
chmod 755 /usr/local/bin/dnf /usr/local/bin/rpm
exec sh /check/install-check.sh /check/weavon.rpm {VERSION}
"""


def docker_runs() -> bool:
    return shutil.which("docker") is not None and subprocess.run(["docker", "info"], capture_output=True).returncode == 0


@unittest.skipUnless(docker_runs(), "I-SETUP-02. The install-check.sh tests need a running Docker.")
class InstallCheckTests(unittest.TestCase):
    def install_check(self, image: str, files: dict[str, bytes], script: str) -> subprocess.CompletedProcess[str]:
        tmp = tempfile.TemporaryDirectory(prefix="weavon-install-check-")
        self.addCleanup(tmp.cleanup)
        mounts = ["-v", f"{INSTALL_CHECK}:/check/install-check.sh:ro"]
        for name, data in files.items():
            (Path(tmp.name) / name).write_bytes(data)
            mounts += ["-v", f"{Path(tmp.name) / name}:/check/{name}:ro"]
        return subprocess.run(
            ["docker", "run", "--rm", *mounts, image, "sh", "-c", script],
            capture_output=True, text=True, timeout=600,
        )

    def test_ubuntu_installs_the_licence_files_that_its_dpkg_settings_exclude(self) -> None:
        deb = make_deb(program=PROGRAM.encode())
        result = self.install_check(
            "ubuntu:26.04", {"weavon.deb": deb}, f"sh /check/install-check.sh /check/weavon.deb {VERSION}"
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("install-check: PASS", result.stdout)

    def test_fedora_finds_usr_bin_weavon_through_the_usr_sbin_link(self) -> None:
        files = {"weavon": PROGRAM.encode(), "weavon.rpm": b""}
        result = self.install_check("fedora:latest", files, FEDORA_INSTALL)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("install-check: PASS", result.stdout)


if __name__ == "__main__":
    unittest.main()
