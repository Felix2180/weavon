"""Writes string tables as packed Rust tables without pointers.

A packed table keeps all its strings in one `&str` constant, the text of the
table. Each string of a row is a span: its start and end byte offsets in the
text, as two `u16` values. The rows hold no pointers, so the linker puts them
in read-only data and the loader does not rebase them at start.

The generators of `weavon-core` and `weavon-math` use this module.
"""

# The largest number of characters of a line of the text constant.
LINE = 88


def pack(strings):
    """Returns the text and the (start, end) span of each string of `strings`.

    The longest strings go first. A string that is already part of the text
    uses that part. A match of valid UTF-8 in valid UTF-8 starts and ends at
    a character boundary, so each span is a valid `str` range.
    """
    blob = bytearray()
    spans = {}
    for text in sorted(set(strings), key=lambda s: (-len(s.encode()), s.encode())):
        data = text.encode()
        start = blob.find(data)
        if start < 0:
            start = len(blob)
            blob += data
        spans[text] = (start, start + len(data))
    if len(blob) > 0xFFFF:
        raise SystemExit("the text of a packed table has %d bytes, more than u16 offsets allow" % len(blob))
    return blob.decode(), [spans[text] for text in strings]


def escape(c):
    if c in '"\\':
        return "\\" + c
    if " " <= c <= "~":
        return c
    return "\\u{%X}" % ord(c)


def write_text(out, name, doc, text, visibility="pub(super) "):
    """Writes the text of a packed table as a `concat!` of short literals."""
    out.write("/// %s\n" % doc)
    out.write("%sconst %s: &str = concat!(\n" % (visibility, name))
    line = ""
    for c in text:
        part = escape(c)
        if len(line) + len(part) > LINE:
            out.write('    "%s",\n' % line)
            line = ""
        line += part
    out.write('    "%s",\n' % line)
    out.write(");\n\n")


def span(pair):
    return "(%d, %d)" % pair


def bytes_of(strings):
    """The number of bytes of the strings of a table with `&str` fields."""
    return sum(len(s.encode()) for s in strings)
