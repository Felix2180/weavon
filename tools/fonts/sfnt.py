"""Read names, units per em, and advance widths from TrueType and OpenType files.

The reader knows the sfnt table directory, TrueType collections (`ttcf`), and
the tables `head`, `hhea`, `hmtx`, `name`, and `cmap` (formats 4 and 12). The
gate runs the tests of `tools/fonts/` with the Python standard library only.
"""

from __future__ import annotations

import struct
from dataclasses import dataclass

CMAP_PREFERENCE = ((3, 10), (0, 6), (0, 4), (3, 1), (0, 3))


class FontError(ValueError):
    pass


@dataclass(frozen=True)
class Member:
    data: bytes
    tables: dict[bytes, tuple[int, int]]

    def table(self, tag: bytes) -> int:
        if tag not in self.tables:
            raise FontError(f"no {tag.decode()} table")
        return self.tables[tag][0]


def members(data: bytes) -> list[Member]:
    try:
        if data[:4] == b"ttcf":
            (count,) = struct.unpack_from(">I", data, 8)
            offsets = struct.unpack_from(f">{count}I", data, 12)
        else:
            offsets = (0,)
        return [Member(data, table_directory(data, offset)) for offset in offsets]
    except (struct.error, IndexError) as error:
        raise FontError(f"bad table directory: {error}") from error


def table_directory(data: bytes, offset: int) -> dict[bytes, tuple[int, int]]:
    (count,) = struct.unpack_from(">H", data, offset + 4)
    tables = {}
    for index in range(count):
        tag, _, start, length = struct.unpack_from(">4sIII", data, offset + 12 + 16 * index)
        tables[tag] = (start, length)
    return tables


def names(member: Member) -> dict[int, str]:
    data, base = member.data, member.table(b"name")
    try:
        _, count, strings = struct.unpack_from(">HHH", data, base)
        found: dict[int, tuple[int, str]] = {}
        for index in range(count):
            platform, encoding, language, name_id, length, offset = struct.unpack_from(
                ">6H", data, base + 6 + 12 * index
            )
            raw = bytes(data[base + strings + offset : base + strings + offset + length])
            if (platform, language) == (3, 0x409):
                rank, text = 0, raw.decode("utf-16-be")
            elif platform == 0:
                rank, text = 1, raw.decode("utf-16-be")
            elif (platform, encoding, language) == (1, 0, 0):
                rank, text = 2, raw.decode("mac-roman")
            elif platform == 3:
                rank, text = 3, raw.decode("utf-16-be")
            else:
                continue
            if name_id not in found or rank < found[name_id][0]:
                found[name_id] = (rank, text)
    except (struct.error, UnicodeDecodeError) as error:
        raise FontError(f"bad name table: {error}") from error
    return {name_id: text for name_id, (_, text) in found.items()}


def units_per_em(member: Member) -> int:
    try:
        (units,) = struct.unpack_from(">H", member.data, member.table(b"head") + 18)
    except struct.error as error:
        raise FontError(f"bad head table: {error}") from error
    if not 16 <= units <= 16384:
        raise FontError(f"unitsPerEm {units} is outside 16 to 16384")
    return units


def advances(member: Member) -> dict[int, int]:
    data = member.data
    try:
        (metric_count,) = struct.unpack_from(">H", data, member.table(b"hhea") + 34)
        widths = struct.unpack_from(">" + "Hxx" * metric_count, data, member.table(b"hmtx"))
        glyphs = cmap(member)
    except (struct.error, IndexError) as error:
        raise FontError(f"bad hhea, hmtx, or cmap table: {error}") from error
    last = len(widths) - 1
    return {cp: widths[min(glyph, last)] for cp, glyph in glyphs.items()}


def cmap(member: Member) -> dict[int, int]:
    data, base = member.data, member.table(b"cmap")
    _, count = struct.unpack_from(">HH", data, base)
    subtables = {}
    for index in range(count):
        platform, encoding, offset = struct.unpack_from(">HHI", data, base + 4 + 8 * index)
        subtables.setdefault((platform, encoding), base + offset)
    for key in CMAP_PREFERENCE:
        if key in subtables:
            start = subtables[key]
            (form,) = struct.unpack_from(">H", data, start)
            if form == 4:
                return cmap_format_4(data, start)
            if form == 12:
                return cmap_format_12(data, start)
    raise FontError("no Unicode cmap subtable of format 4 or 12")


def cmap_format_4(data: bytes, start: int) -> dict[int, int]:
    (doubled,) = struct.unpack_from(">H", data, start + 6)
    segments = doubled // 2
    ends = struct.unpack_from(f">{segments}H", data, start + 14)
    starts = struct.unpack_from(f">{segments}H", data, start + 16 + 2 * segments)
    deltas = struct.unpack_from(f">{segments}H", data, start + 16 + 4 * segments)
    ranges_at = start + 16 + 6 * segments
    ranges = struct.unpack_from(f">{segments}H", data, ranges_at)
    glyphs = {}
    for index in range(segments):
        for cp in range(starts[index], ends[index] + 1):
            if cp == 0xFFFF:
                continue
            if ranges[index] == 0:
                glyph = (cp + deltas[index]) & 0xFFFF
            else:
                at = ranges_at + 2 * index + ranges[index] + 2 * (cp - starts[index])
                (glyph,) = struct.unpack_from(">H", data, at)
                glyph = (glyph + deltas[index]) & 0xFFFF if glyph else 0
            if glyph:
                glyphs[cp] = glyph
    return glyphs


def cmap_format_12(data: bytes, start: int) -> dict[int, int]:
    (groups,) = struct.unpack_from(">I", data, start + 12)
    glyphs = {}
    for index in range(groups):
        first, last, glyph = struct.unpack_from(">3I", data, start + 16 + 12 * index)
        for cp in range(first, last + 1):
            if glyph + cp - first:
                glyphs[cp] = glyph + cp - first
    return glyphs
