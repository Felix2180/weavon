#!/usr/bin/env python3
"""Find duplicated byte blobs in a binary and list the large static assets of the workspace.

`binary` reports each contiguous byte sequence of `--min-bytes` or more that the file holds
two or more times, with its length, its offsets and the bytes that the extra copies waste.
The scan reads raw bytes, so it works on Mach-O, ELF, PE and any other file.

`assets` lists each `include_bytes!` and `include_str!` target and each static array literal
of `--min-bytes` or more in the library code of `crates/*`, with the assets that have the
same bytes.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tomllib
from collections import Counter
from dataclasses import asdict, dataclass, replace
from itertools import chain, combinations, pairwise
from pathlib import Path
from typing import NamedTuple

DEFAULT_MIN_BYTES = 4096
WINDOW_MAX = 32
POINTER_BYTES = 8
FREQUENT_KEY_LIMIT = 64
SOURCE_DIRS = ("data", "fonts", "assets", "src")
SKIPPED_PARTS = frozenset({"tests", "benches", "examples", "fuzz"})


class Pair(NamedTuple):
    first: int
    later: int
    length: int


class Bracketed(NamedTuple):
    end: int
    elements: int


@dataclass(frozen=True)
class BlobSource:
    path: str
    matched_bytes: int


@dataclass(frozen=True)
class Blob:
    length: int
    offsets: tuple[int, ...]
    sources: tuple[BlobSource, ...] = ()

    @property
    def wasted(self) -> int:
        return (len(self.offsets) - 1) * self.length


@dataclass(frozen=True)
class Fill:
    offset: int
    length: int
    period: int


@dataclass
class BinaryReport:
    path: str
    size: int
    sha256: str
    min_bytes: int
    wasted: int
    blobs: list[Blob]
    fills: list[Fill]
    frequent_anchors: int


@dataclass(frozen=True)
class Asset:
    kind: str
    crate: str
    location: str
    name: str
    size: int | None
    digest: str | None
    resolved: str | None = None
    elements: int | None = None
    same_as: tuple[str, ...] = ()


def common_prefix_length(a: bytes, i: int, b: bytes, j: int, limit: int) -> int:
    done = 0
    while done < limit:
        step = min(4096, limit - done)
        if a[i + done : i + done + step] == b[j + done : j + done + step]:
            done += step
            continue
        lo, hi = 0, step - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if a[i + done : i + done + mid] == b[j + done : j + done + mid]:
                lo = mid
            else:
                hi = mid - 1
        return done + lo
    return done


def common_suffix_length(a: bytes, i: int, b: bytes, j: int, limit: int) -> int:
    done = 0
    while done < limit:
        step = min(4096, limit - done)
        if a[i - done - step : i - done] == b[j - done - step : j - done]:
            done += step
            continue
        lo, hi = 0, step - 1
        while lo < hi:
            mid = (lo + hi + 1) // 2
            if a[i - done - mid : i - done] == b[j - done - mid : j - done]:
                lo = mid
            else:
                hi = mid - 1
        return done + lo
    return done


def rank_text(data: bytes) -> bytes:
    seen = Counter(data[::16])
    order = sorted(range(256), key=lambda byte: (seen[byte], byte))
    return data.translate(bytes.maketrans(bytes(order), bytes(range(256))))


def winnow(text: bytes, hits: list[int], gap: range, window: int, span: int) -> list[int]:
    keys = [text[q : q + window] for q in hits]
    before, stack = [], []
    for i, key in enumerate(keys):
        while stack and keys[stack[-1]] > key:
            stack.pop()
        before.append(hits[stack[-1]] if stack else gap.start - 1)
        stack.append(i)
    after, stack = [0] * len(keys), []
    for i in reversed(range(len(keys))):
        while stack and keys[stack[-1]] >= keys[i]:
            stack.pop()
        after[i] = hits[stack[-1]] if stack else gap.stop
        stack.append(i)
    return [
        q for q, lo, hi in zip(hits, before, after)
        if max(lo + 1, q - span + 1) <= min(q, gap.stop - span, hi - span)
    ]


def anchors(data: bytes, window: int, span: int) -> list[int]:
    count = len(data) - window + 1
    if count <= 0:
        return []
    span = min(span, count)
    text = rank_text(data)
    found: list[int] = []
    gaps = [range(0, count)]
    for rank in range(256):
        if not gaps:
            break
        byte = re.escape(bytes([rank]))
        varied = re.compile(byte + b"(?!" + byte + b"{%d})" % (window - 1))
        still_open = []
        for gap in gaps:
            hits = [m.start() for m in varied.finditer(text, gap.start, gap.stop + window - 1) if m.start() < gap.stop]
            if not hits:
                still_open.append(gap)
                continue
            found.extend(winnow(text, hits, gap, window, span))
            bounds = [gap.start - 1, *hits, gap.stop]
            still_open.extend(range(lo + 1, hi) for lo, hi in zip(bounds, bounds[1:]) if hi - lo - 1 >= span)
        gaps = still_open
    return sorted(found)


def candidate_pairs(positions: list[int], min_bytes: int):
    if len(positions) <= FREQUENT_KEY_LIMIT:
        return combinations(positions, 2)
    heads = [p for i, p in enumerate(positions) if i == 0 or p - positions[i - 1] >= min_bytes]
    return chain(pairwise(positions), combinations(heads[:FREQUENT_KEY_LIMIT], 2))


def maximal_pairs(data: bytes, min_bytes: int) -> tuple[list[Pair], int]:
    window = max(4, min(WINDOW_MAX, min_bytes // 4))
    groups: dict[bytes, list[int]] = {}
    for p in anchors(data, window, min_bytes - window + 1):
        groups.setdefault(data[p : p + window], []).append(p)
    frequent = sum(len(positions) for positions in groups.values() if len(positions) > FREQUENT_KEY_LIMIT)
    seen: dict[int, list[tuple[int, int]]] = {}
    pairs: list[Pair] = []
    for positions in groups.values():
        for x, y in candidate_pairs(positions, min_bytes):
            shift = y - x
            if any(start <= x < end for start, end in seen.get(shift, ())):
                continue
            left = common_suffix_length(data, x, data, y, x)
            length = left + common_prefix_length(data, x, data, y, len(data) - y)
            seen.setdefault(shift, []).append((x - left, x - left + length))
            if length >= min_bytes:
                pairs.append(Pair(x - left, y - left, length))
    return pairs, frequent


def merge_fills(fills: list[Fill]) -> list[Fill]:
    merged: list[Fill] = []
    for fill in sorted(fills, key=lambda f: (f.offset, -f.length, f.period)):
        last = merged[-1] if merged else None
        if last and fill.offset < last.offset + last.length:
            end = max(last.offset + last.length, fill.offset + fill.length)
            merged[-1] = Fill(last.offset, end - last.offset, min(last.period, fill.period))
        else:
            merged.append(fill)
    return merged


def find_fills(data: bytes, pairs: list[Pair], min_bytes: int) -> list[Fill]:
    runs = [
        Fill(m.start(), m.end() - m.start(), 1)
        for m in re.finditer(rb"(.)\1{%d,}" % (min_bytes - 1), data, re.DOTALL)
    ]
    periodic = [Fill(a, b + n - a, b - a) for a, b, n in pairs if b - a < min_bytes]
    return merge_fills(runs + periodic)


def group_blobs(data: bytes, pairs: list[Pair], fills: list[Fill], min_bytes: int) -> list[Blob]:
    def inside_fill(start: int, end: int) -> bool:
        return any(f.offset <= start and end <= f.offset + f.length for f in fills)

    def content_bytes(start: int, end: int) -> int:
        runs = sum(max(0, min(end, f.offset + f.length) - max(start, f.offset)) for f in fills if f.period == 1)
        return end - start - runs

    def covered(pair: Pair, kept: list[Pair]) -> bool:
        a, b, n = pair
        return any(x <= a and y <= b and a + n <= x + m and b + n <= y + m for x, y, m in kept)

    kept: list[Pair] = []
    for pair in sorted(pairs, key=lambda p: -p.length):
        if (
            pair.later - pair.first >= min_bytes
            and not inside_fill(pair.first, pair.later + pair.length)
            and content_bytes(pair.first, pair.first + pair.length) >= min_bytes
            and not covered(pair, kept)
        ):
            kept.append(pair)
    groups: dict[tuple[int, str], set[int]] = {}
    for a, b, length in kept:
        shift = b - a
        if shift < length:
            copies = (shift + length) // shift
            offsets, length = [a + k * shift for k in range(copies)], shift
        else:
            offsets = [a, b]
        digest = hashlib.sha256(data[offsets[0] : offsets[0] + length]).hexdigest()
        groups.setdefault((length, digest), set()).update(offsets)
    blobs = [Blob(length, tuple(sorted(offsets))) for (length, _), offsets in groups.items()]
    return sorted(blobs, key=lambda blob: (-blob.wasted, blob.offsets[0]))


def wasted_bytes(blobs: list[Blob]) -> int:
    later = sorted((o, o + blob.length) for blob in blobs for o in blob.offsets[1:])
    total, reach = 0, 0
    for start, end in later:
        if end > reach:
            total += end - max(start, reach)
            reach = end
    return total


def attribute(blob: Blob, data: bytes, candidates: dict[str, bytes], min_bytes: int) -> Blob:
    content = data[blob.offsets[0] : blob.offsets[0] + blob.length]
    probe_len = min(64, min_bytes)
    best: dict[str, int] = {}
    for start in range(0, blob.length - probe_len + 1, max(probe_len, min_bytes // 2)):
        probe = content[start : start + probe_len]
        for path, body in candidates.items():
            at = body.find(probe)
            if at < 0:
                continue
            matched = common_suffix_length(content, start, body, at, min(start, at)) + common_prefix_length(
                content, start, body, at, min(blob.length - start, len(body) - at)
            )
            if matched >= min(min_bytes, len(body)):
                best[path] = max(best.get(path, 0), matched)
    sources = tuple(BlobSource(path, n) for path, n in sorted(best.items(), key=lambda kv: (-kv[1], kv[0])))
    return Blob(blob.length, blob.offsets, sources)


def scan_binary(data: bytes, min_bytes: int, candidates: dict[str, bytes] | None = None) -> tuple[list[Blob], list[Fill], int]:
    pairs, frequent = maximal_pairs(data, min_bytes)
    fills = find_fills(data, pairs, min_bytes)
    blobs = group_blobs(data, pairs, fills, min_bytes)
    if candidates:
        blobs = [attribute(blob, data, candidates, min_bytes) for blob in blobs]
    return blobs, fills, frequent


INCLUDE_RE = re.compile(
    r"include_(bytes|str)!\(\s*(?:\"((?:[^\"\\]|\\.)*)\"|concat!\(\s*env!\(\s*\"(CARGO_MANIFEST_DIR|OUT_DIR)\"\s*\)"
    r"\s*,\s*\"((?:[^\"\\]|\\.)*)\"\s*\))\s*\)"
)
ARRAY_RE = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(static|const)\s+([A-Z_][A-Z0-9_]*)\s*:\s*([^=\n]+?)\s*=\s*",
    re.MULTILINE,
)
TEST_MODULE_RE = re.compile(
    r"#\[cfg\(test\)\]\s*((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])"
)
PATH_ATTR_RE = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')
CODE_INCLUDE_RE = re.compile(r'include!\(\s*concat!\(\s*env!\(\s*"OUT_DIR"\s*\)\s*,\s*"([^"]+)"\s*\)\s*\)')
PRIMITIVES = {
    "u8": 1, "i8": 1, "bool": 1, "u16": 2, "i16": 2, "u32": 4, "i32": 4, "f32": 4, "char": 4,
    "u64": 8, "i64": 8, "f64": 8, "usize": POINTER_BYTES, "isize": POINTER_BYTES, "u128": 16, "i128": 16,
}
RAW_STRING_RE = re.compile(r'b?r(#*)".*?"\1', re.DOTALL)
STRING_RE = re.compile(r'b?"(?:[^"\\]|\\.)*"', re.DOTALL)
CHAR_RE = re.compile(r"b?'(?:[^'\\\n]|\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.))'")


def split_top(text: str) -> list[str]:
    parts, depth, start = [], 0, 0
    for i, ch in enumerate(text):
        if ch in "([<":
            depth += 1
        elif ch in ")]>":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(text[start:i].strip())
            start = i + 1
    tail = text[start:].strip()
    return parts + [tail] if tail else parts


def estimated_layout(ty: str) -> tuple[int, int] | None:
    ty = ty.strip()
    if ty in PRIMITIVES:
        return PRIMITIVES[ty], PRIMITIVES[ty]
    if re.fullmatch(r"&(?:'static\s+)?(?:str|\[u8\])", ty):
        return 2 * POINTER_BYTES, POINTER_BYTES
    if ty.startswith("(") and ty.endswith(")"):
        fields = [estimated_layout(part) for part in split_top(ty[1:-1])]
        if not fields or None in fields:
            return None
        align = max(a for _, a in fields)
        return -(-sum(s for s, _ in fields) // align) * align, align
    m = re.fullmatch(r"\[(.+);\s*([0-9_]+)\s*\]", ty)
    if m and (inner := estimated_layout(m.group(1))):
        return inner[0] * int(m.group(2).replace("_", "")), inner[1]
    return None


def masked_code_chars(text: str, start: int):
    i = start
    while i < len(text):
        if text.startswith("//", i):
            i = text.find("\n", i)
            if i < 0:
                return
            continue
        if text.startswith("/*", i):
            close = text.find("*/", i)
            i = len(text) if close < 0 else close + 2
            continue
        literal = RAW_STRING_RE.match(text, i) or STRING_RE.match(text, i) or CHAR_RE.match(text, i)
        if literal:
            yield i, '"'
            i = literal.end()
            continue
        yield i, text[i]
        i += 1


def bracket_extent(text: str, start: int) -> Bracketed:
    depth, commas, pending = 0, 0, False
    for i, ch in masked_code_chars(text, start):
        if ch in "([{":
            depth += 1
            if depth == 1:
                continue
        elif ch in ")]}":
            depth -= 1
            if depth == 0:
                return Bracketed(i + 1, commas + pending)
        if depth == 1 and ch == ",":
            commas, pending = commas + 1, False
        elif not ch.isspace():
            pending = True
    return Bracketed(len(text), commas + pending)


def string_payload(body: str) -> int:
    total = 0
    for m in STRING_RE.finditer(body):
        inner = m.group(0)[m.group(0).index('"') + 1 : -1]
        decoded = re.sub(r"\\u\{([0-9a-fA-F]+)\}", lambda u: chr(int(u.group(1), 16)), inner)
        decoded = re.sub(r"\\x[0-9a-fA-F]{2}|\\.", "x", decoded)
        total += len(decoded.encode("utf-8"))
    return total


def array_asset(text: str, m: re.Match[str], crate: str, location: str, min_bytes: int) -> Asset | None:
    ty, start = m.group(3).strip(), m.end()
    open_at = start + 1 if text.startswith("&[", start) else start
    if not text.startswith("[", open_at):
        return None
    end, count = bracket_extent(text, open_at)
    body = text[open_at:end]
    fixed = re.fullmatch(r"&?(?:'static\s+)?\[(.+);\s*([^;\]]+?)\s*\]", ty)
    slice_ = re.fullmatch(r"&(?:'static\s+)?\[(.+)\]", ty)
    element = fixed.group(1) if fixed else slice_.group(1) if slice_ else None
    if element is None:
        return None
    repeat = re.fullmatch(r"\[.+;\s*([0-9_]+)\s*\]", body, re.DOTALL)
    if fixed and fixed.group(2).replace("_", "").isdigit():
        count = int(fixed.group(2).replace("_", ""))
    elif repeat:
        count = int(repeat.group(1).replace("_", ""))
    shape = estimated_layout(element)
    if shape is None:
        size = None
    else:
        size = count * shape[0] + (string_payload(body) if re.search(r"str|\[u8\]", element) else 0)
    if (len(body) if size is None else size) < min_bytes:
        return None
    digest = hashlib.sha256(re.sub(r"\s+", "", body).encode()).hexdigest()
    return Asset(m.group(1), crate, location, m.group(2), size, digest, elements=count)


def blank_inline_test_modules(text: str) -> str:
    for m in reversed(list(TEST_MODULE_RE.finditer(text))):
        if m.group(3) == "{":
            end = bracket_extent(text, m.end() - 1).end
            text = text[: m.start()] + re.sub(r"[^\n]", " ", text[m.start() : end]) + text[end:]
    return text


def declared_test_modules(text: str) -> list[tuple[str, str | None]]:
    declared = []
    for m in TEST_MODULE_RE.finditer(text):
        if m.group(3) == ";":
            path = PATH_ATTR_RE.search(m.group(1))
            declared.append((m.group(2), path.group(1) if path else None))
    return declared


def library_rust_files(crate_dir: Path) -> dict[Path, str]:
    texts: dict[Path, str] = {}
    test_only: set[Path] = set()
    for path in sorted((crate_dir / "src").rglob("*.rs")):
        rel = path.relative_to(crate_dir).parts
        if SKIPPED_PARTS.intersection(rel) or path.stem == "tests" or path.stem.endswith(("_tests", "_test")):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        texts[path] = blank_inline_test_modules(text)
        home = path.parent if path.stem in ("lib", "main", "mod") else path.parent / path.stem
        for name, attribute in declared_test_modules(text):
            if attribute:
                test_only.add((path.parent / attribute).resolve())
            else:
                test_only.update({(home / f"{name}.rs").resolve(), (home / name).resolve()})
    return {
        path: text
        for path, text in texts.items()
        if not any(path.resolve() == gone or path.resolve().is_relative_to(gone) for gone in test_only)
    }


def package_name(crate_dir: Path) -> str:
    try:
        return tomllib.loads((crate_dir / "Cargo.toml").read_text(encoding="utf-8"))["package"]["name"]
    except (OSError, KeyError, tomllib.TOMLDecodeError):
        return crate_dir.name


def out_dir_file(build_dir: Path | None, package: str, name: str) -> Path | None:
    if build_dir is None:
        return None
    found = [p for p in build_dir.glob(f"build/{package}-*/out/{name.lstrip('/')}") if p.is_file()]
    return max(found, key=lambda p: p.stat().st_mtime) if found else None


def include_asset(m: re.Match[str], rs: Path, crate_dir: Path, package: str, build_dir: Path | None,
                  root: Path, location: str) -> Asset:
    kind = f"include_{m.group(1)}"
    literal, env, joined = m.group(2), m.group(3), m.group(4)
    if literal is not None:
        name, target = literal, (rs.parent / literal).resolve()
    elif env == "CARGO_MANIFEST_DIR":
        name, target = joined, (crate_dir / joined.lstrip("/")).resolve()
    else:
        name, target = f"$OUT_DIR{joined}", out_dir_file(build_dir, package, joined)
    if target is None or not target.is_file():
        return Asset(kind, crate_dir.name, location, name, None, None)
    body = target.read_bytes()
    shown = target.relative_to(root).as_posix() if target.is_relative_to(root) else str(target)
    return Asset(kind, crate_dir.name, location, name, len(body), hashlib.sha256(body).hexdigest(), shown)


def array_assets(text: str, crate: str, where: str, min_bytes: int) -> list[Asset]:
    found = []
    for m in ARRAY_RE.finditer(text):
        asset = array_asset(text, m, crate, f"{where}:{text.count(chr(10), 0, m.start()) + 1}", min_bytes)
        if asset:
            found.append(asset)
    return found


def scan_assets(root: Path, min_bytes: int, build_dir: Path | None = None) -> list[Asset]:
    root = root.resolve()
    found: list[Asset] = []
    for crate_dir in sorted(p for p in (root / "crates").iterdir() if (p / "Cargo.toml").is_file()):
        package = package_name(crate_dir)
        for rs, text in library_rust_files(crate_dir).items():
            rel = rs.relative_to(root).as_posix()
            for m in INCLUDE_RE.finditer(text):
                where = f"{rel}:{text.count(chr(10), 0, m.start()) + 1}"
                found.append(include_asset(m, rs, crate_dir, package, build_dir, root, where))
            found.extend(array_assets(text, crate_dir.name, rel, min_bytes))
            for m in CODE_INCLUDE_RE.finditer(text):
                generated = out_dir_file(build_dir, package, m.group(1))
                if generated:
                    code = generated.read_text(encoding="utf-8", errors="replace")
                    found.extend(array_assets(code, crate_dir.name, f"{crate_dir.name}/$OUT_DIR{m.group(1)}", min_bytes))
    by_digest: dict[str, list[str]] = {}
    for asset in found:
        if asset.digest:
            by_digest.setdefault(asset.digest, []).append(asset.location)
    large = [
        replace(a, same_as=tuple(loc for loc in by_digest.get(a.digest or "", []) if loc != a.location))
        for a in found
        if a.size is None or a.size >= min_bytes
    ]
    return sorted(large, key=lambda a: (-(a.size or 0), a.location))


def source_candidates(root: Path, build_dir: Path | None, min_bytes: int) -> dict[str, bytes]:
    candidates: dict[str, bytes] = {}
    for crate_dir in sorted(p for p in (root / "crates").iterdir() if p.is_dir()):
        for sub in SOURCE_DIRS:
            for path in sorted((crate_dir / sub).rglob("*")):
                if path.is_file() and path.suffix != ".rs" and path.stat().st_size >= 64:
                    candidates[path.relative_to(root).as_posix()] = path.read_bytes()
    for asset in scan_assets(root, min_bytes, build_dir):
        if asset.resolved and asset.resolved not in candidates:
            path = Path(asset.resolved)
            candidates[asset.resolved] = (path if path.is_absolute() else root / path).read_bytes()
    return candidates


def print_binary(report: BinaryReport) -> None:
    print(f"{report.path}: {report.size:,} B, sha256 {report.sha256}")
    print(
        f"{len(report.blobs)} duplicated blobs of {report.min_bytes:,} B or more, "
        f"{report.wasted:,} B in extra copies"
    )
    if report.blobs:
        print(f"{'length':>10} {'copies':>6} {'wasted':>10}  offsets and sources")
    for blob in report.blobs:
        offsets = ", ".join(f"0x{o:x}" for o in blob.offsets[:6]) + (" ..." if len(blob.offsets) > 6 else "")
        print(f"{blob.length:>10,} {len(blob.offsets):>6} {blob.wasted:>10,}  {offsets}")
        for source in blob.sources:
            print(f"{'':>30}{source.path} ({source.matched_bytes:,} B)")
    if report.fills:
        print(f"{len(report.fills)} fill runs of {report.min_bytes:,} B or more")
        for fill in report.fills:
            print(f"{fill.length:>10,} B at 0x{fill.offset:x}, period {fill.period}")
    if report.frequent_anchors:
        print(f"{report.frequent_anchors:,} anchors of frequent keys compared only with their neighbours")


def print_assets(assets: list[Asset], min_bytes: int) -> None:
    sized = [a for a in assets if a.size is not None]
    print(f"{len(sized)} static assets of {min_bytes:,} B or more, {sum(a.size or 0 for a in sized):,} B")
    for a in assets:
        size = f"{a.size:,}" if a.size is not None else "unresolved" if a.kind.startswith("include") else "unsized"
        count = f" ({a.elements:,} elements)" if a.elements is not None else ""
        print(f"{size:>12}  {a.kind:<13} {a.location}  {a.name}{count}")
        for other in a.same_as:
            print(f"{'':>28}same bytes as {other}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    binary = commands.add_parser("binary", help="find duplicated blobs in a binary")
    binary.add_argument("path", type=Path)
    binary.add_argument("--source-root", type=Path, help="repository root: name the source file of each blob")
    binary.add_argument("--fail-above-wasted", type=int, metavar="N", help="exit 1 when the extra copies hold more than N bytes")
    assets = commands.add_parser("assets", help="list embedded assets and static arrays")
    assets.add_argument("root", type=Path)
    for sub in (binary, assets):
        sub.add_argument("--min-bytes", type=int, default=DEFAULT_MIN_BYTES)
        sub.add_argument("--build-dir", type=Path, help="cargo profile folder, for example target/dist: resolve OUT_DIR includes")
        sub.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    if args.min_bytes < 16:
        parser.error("--min-bytes must be 16 or more")

    if args.command == "assets":
        if not (args.root / "crates").is_dir():
            print(f"error: no crates folder in {args.root}", file=sys.stderr)
            return 2
        found = scan_assets(args.root, args.min_bytes, args.build_dir)
        if args.json:
            print(json.dumps([asdict(a) for a in found], indent=2))
        else:
            print_assets(found, args.min_bytes)
        return 0

    if not args.path.is_file():
        print(f"error: binary not found: {args.path}", file=sys.stderr)
        return 2
    if args.source_root and not (args.source_root / "crates").is_dir():
        print(f"error: no crates folder in {args.source_root}", file=sys.stderr)
        return 2
    data = args.path.read_bytes()
    candidates = source_candidates(args.source_root.resolve(), args.build_dir, args.min_bytes) if args.source_root else None
    blobs, fills, frequent = scan_binary(data, args.min_bytes, candidates)
    report = BinaryReport(
        str(args.path), len(data), hashlib.sha256(data).hexdigest(), args.min_bytes,
        wasted_bytes(blobs), blobs, fills, frequent,
    )
    if args.json:
        payload = asdict(report)
        for blob, out in zip(report.blobs, payload["blobs"]):
            out["wasted"] = blob.wasted
        print(json.dumps(payload, indent=2))
    else:
        print_binary(report)
    if args.fail_above_wasted is not None and report.wasted > args.fail_above_wasted:
        print(f"FAIL: {report.wasted:,} B in extra copies, limit {args.fail_above_wasted:,} B", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
