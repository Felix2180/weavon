"""Read a Weavon .deb or .rpm package with the standard library, and list what is wrong with it.

The gate check linux-package-files runs `problems` on the packages of an
--assets folder, on any system. Then linux-package-install installs them in clean
containers with packaging/linux/install-check.sh.
"""

from __future__ import annotations

import io
import stat
import struct
import tarfile
from dataclasses import dataclass
from pathlib import Path

NAME = "weavon"
LICENCE = "MIT OR Apache-2.0"
PROGRAM = "/usr/bin/weavon"
# The folder of LICENSE-MIT and LICENSE-APACHE in each package type
# ([package.metadata.deb] and [package.metadata.generate-rpm] of crates/weavon-cli/Cargo.toml).
LICENCE_FOLDERS = {".deb": "/usr/share/doc/weavon", ".rpm": "/usr/share/licenses/weavon"}


class PackageError(Exception):
    """The file is not a .deb or .rpm package that this module can read."""


@dataclass(frozen=True)
class Package:
    kind: str
    name: str
    # The crate version: the Debian revision removed and `~` read as `-`.
    version: str
    licence: str
    # The permission bits of each regular file, by absolute path.
    modes: dict[str, int]


def problems(package: Package, version: str) -> list[str]:
    """What differs from a Weavon package of `version`. An empty list is a good package."""
    found = []
    if package.name != NAME:
        found.append(f"the package name is {package.name!r}, expected {NAME!r}")
    if package.version != version:
        found.append(f"the package version is {package.version!r}, expected {version!r}")
    if package.licence != LICENCE:
        found.append(f"the licence is {package.licence!r}, expected {LICENCE!r}")
    mode = package.modes.get(PROGRAM)
    if mode is None:
        found.append(f"the package has no file {PROGRAM}")
    elif mode != 0o755:
        found.append(f"{PROGRAM} has mode {mode:o}, expected 755")
    for licence_file in ("LICENSE-MIT", "LICENSE-APACHE"):
        path = f"{LICENCE_FOLDERS[package.kind]}/{licence_file}"
        if path not in package.modes:
            found.append(f"the package has no file {path}")
    return found


def read_package(path: Path) -> Package:
    readers = {".deb": read_deb, ".rpm": read_rpm}
    if path.suffix not in readers:
        raise PackageError(f"{path.name} is not a .deb or .rpm file")
    try:
        return readers[path.suffix](path.read_bytes())
    except (OSError, ValueError, IndexError, KeyError, struct.error, tarfile.TarError, EOFError) as error:
        raise PackageError(f"cannot read {path.name}: {error}") from error


def choose(folder: Path, suffix: str, machine: str) -> Path:
    """The one package of `suffix` in `folder`: the CI folder has one, a release folder has one for each CPU."""
    found = sorted(p for p in folder.glob(f"*{suffix}") if not p.name.startswith("._"))
    native = [p for p in found if f"{machine}-unknown-linux-gnu" in p.name]
    candidates = native or found
    if len(candidates) != 1:
        names = ", ".join(p.name for p in candidates) or "none"
        raise PackageError(f"expected one {suffix} file for {machine} in {folder}, found {names}")
    return candidates[0]


def read_deb(data: bytes) -> Package:
    members = ar_members(data)
    control = tar_member(members, "control.tar")
    fields = control_fields(read_tar_file(control, tar_files(control)["/control"]).decode("utf-8"))
    payload = tar_member(members, "data.tar")
    files = tar_files(payload)
    copyright_file = files.get(f"/usr/share/doc/{NAME}/copyright")
    lines = read_tar_file(payload, copyright_file).decode("utf-8").splitlines() if copyright_file else []
    licence = next((line.removeprefix("License: ") for line in lines if line.startswith("License: ")), "")
    modes = {path: info.mode & 0o7777 for path, info in files.items()}
    version = fields.get("Version", "")
    upstream = version.rsplit("-", 1)[0] if "-" in version else version
    return Package(".deb", fields.get("Package", ""), upstream.replace("~", "-"), licence, modes)


def ar_members(data: bytes) -> dict[str, bytes]:
    if not data.startswith(b"!<arch>\n"):
        raise PackageError("not an ar archive, so not a .deb package")
    members, pos = {}, 8
    while pos < len(data):
        header = data[pos:pos + 60]
        if len(header) != 60 or header[58:60] != b"`\n":
            raise PackageError(f"bad ar member header at byte {pos}")
        size = int(header[48:58])
        members[header[:16].decode("ascii").strip().rstrip("/")] = data[pos + 60:pos + 60 + size]
        pos += 60 + size + size % 2
    return members


def tar_member(members: dict[str, bytes], stem: str) -> tarfile.TarFile:
    names = [name for name in members if name.startswith(stem)]
    if len(names) != 1:
        raise PackageError(f"expected one {stem}.* member, found {names}")
    return tarfile.open(fileobj=io.BytesIO(members[names[0]]), mode="r:*")


def tar_files(archive: tarfile.TarFile) -> dict[str, tarfile.TarInfo]:
    """The regular files of `archive` by absolute path: `./usr/bin/weavon` is `/usr/bin/weavon`."""
    return {"/" + info.name.removeprefix("./").lstrip("/"): info for info in archive.getmembers() if info.isfile()}


def read_tar_file(archive: tarfile.TarFile, info: tarfile.TarInfo) -> bytes:
    stream = archive.extractfile(info)
    if stream is None:
        raise PackageError(f"{info.name} is not a file")
    return stream.read()


def control_fields(text: str) -> dict[str, str]:
    fields = {}
    for line in text.splitlines():
        if line and not line[0].isspace() and ":" in line:
            key, value = line.split(":", 1)
            fields[key] = value.strip()
    return fields


RPM_LEAD = 96
RPM_STRING, RPM_STRING_ARRAY, RPM_I18NSTRING = 6, 8, 9
RPM_INT16, RPM_INT32 = 3, 4
RPM_NAME, RPM_VERSION, RPM_LICENSE = 1000, 1001, 1014
RPM_FILEMODES, RPM_DIRINDEXES, RPM_BASENAMES, RPM_DIRNAMES = 1030, 1116, 1117, 1118


def read_rpm(data: bytes) -> Package:
    if not data.startswith(b"\xed\xab\xee\xdb"):
        raise PackageError("no RPM lead, so not an .rpm package")
    _, signature_end = rpm_header(data, RPM_LEAD)
    header, _ = rpm_header(data, (signature_end + 7) // 8 * 8)
    folders = header.get(RPM_DIRNAMES, [])
    names = [f"{folders[index]}{base}" for index, base in zip(header.get(RPM_DIRINDEXES, []), header.get(RPM_BASENAMES, []))]
    modes = {name: mode & 0o7777 for name, mode in zip(names, header.get(RPM_FILEMODES, [])) if stat.S_ISREG(mode)}
    version = header.get(RPM_VERSION, "").replace("~", "-")
    return Package(".rpm", header.get(RPM_NAME, ""), version, header.get(RPM_LICENSE, ""), modes)


def rpm_header(data: bytes, offset: int) -> tuple[dict[int, object], int]:
    """The string and integer tags of the header at `offset`, and the offset after the header."""
    if data[offset:offset + 3] != b"\x8e\xad\xe8":
        raise PackageError(f"no RPM header at byte {offset}")
    count, size = struct.unpack(">II", data[offset + 8:offset + 16])
    store = offset + 16 + 16 * count
    tags: dict[int, object] = {}
    for entry in range(count):
        tag, kind, start, number = struct.unpack(">IIII", data[offset + 16 + 16 * entry:offset + 32 + 16 * entry])
        start += store
        if kind in (RPM_STRING, RPM_I18NSTRING):
            tags[tag] = data[start:data.index(b"\0", start)].decode("utf-8")
        elif kind == RPM_STRING_ARRAY:
            tags[tag] = [item.decode("utf-8") for item in data[start:].split(b"\0", number)[:number]]
        elif kind in (RPM_INT16, RPM_INT32):
            code = "H" if kind == RPM_INT16 else "I"
            width = struct.calcsize(code)
            tags[tag] = list(struct.unpack(f">{number}{code}", data[start:start + width * number]))
    return tags, store + size
