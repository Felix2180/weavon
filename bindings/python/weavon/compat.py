"""A drop-in replacement for the conversion functions of pypandoc.

Change one import line, and the calls stay the same. The conversion runs in
the process through ``libweavon_c``, with no ``pandoc`` program and no
subprocess.

    from weavon import compat as pypandoc

    html = pypandoc.convert_text("# Hello", "html", format="md")
    pypandoc.convert_file("notes.md", "docx", outputfile="notes.docx")

The functions write output that matches Pandoc 3.13. A PDF comes from the
built-in PDF engine, so it needs no TeX. The library has no template step, so
``extra_args`` takes only the options in ``SUPPORTED_EXTRA_ARGS``. Each other
option raises ``CompatError``, because a silent change of the output would be
worse than a clear error. ``CompatError`` is a ``RuntimeError``, like the
conversion errors of pypandoc.
"""

from __future__ import annotations

import os
from pathlib import Path
from typing import Iterable, List, Optional, Sequence, Union

from ._errors import WeavonError, WeavonLibraryNotFoundError
from ._ffi import CompatMode, default_client

__all__ = [
    "CompatError",
    "PANDOC_VERSION",
    "SUPPORTED_EXTRA_ARGS",
    "convert_file",
    "convert_text",
    "get_pandoc_version",
]

PANDOC_VERSION = "3.14"
"""The Pandoc version whose output the functions match."""

SUPPORTED_EXTRA_ARGS = ("--pdf-engine=embedded", "-s", "--standalone")
"""The options that ``extra_args`` accepts. ``-s`` is accepted for binary formats only."""

# These outputs are files that are always complete documents, so -s changes nothing.
_BINARY_OUTPUTS = frozenset({"docx", "odt", "epub", "epub2", "epub3", "pptx", "pdf", "chunkedhtml"})
_BINARY_INPUTS = frozenset({"docx", "odt", "epub", "pptx", "xlsx"})

# The input format of each file extension, for convert_file with no format.
# Pandoc reads a file with another extension as Markdown.
_EXTENSION_FORMATS = {
    ".md": "markdown",
    ".markdown": "markdown",
    ".mdown": "markdown",
    ".mkd": "markdown",
    ".mkdn": "markdown",
    ".rst": "rst",
    ".org": "org",
    ".html": "html",
    ".htm": "html",
    ".xhtml": "html",
    ".tex": "latex",
    ".latex": "latex",
    ".ltx": "latex",
    ".docx": "docx",
    ".odt": "odt",
    ".epub": "epub",
    ".pptx": "pptx",
    ".ipynb": "ipynb",
    ".typ": "typst",
    ".textile": "textile",
    ".muse": "muse",
    ".t2t": "t2t",
    ".dj": "djot",
    ".djot": "djot",
    ".wiki": "mediawiki",
    ".dbk": "docbook",
    ".json": "json",
    ".csv": "csv",
    ".tsv": "tsv",
    ".rtf": "rtf",
    ".opml": "opml",
    ".fb2": "fb2",
    ".xlsx": "xlsx",
    ".adoc": "asciidoc",
    ".asciidoc": "asciidoc",
    ".bib": "biblatex",
}

PathArg = Union[str, "os.PathLike[str]"]


class CompatError(WeavonError, RuntimeError):
    """An error of ``weavon.compat``. It is a ``RuntimeError``, like the errors of pypandoc."""


def get_pandoc_version() -> str:
    """Returns the Pandoc version whose output Weavon matches, for example ``"3.13"``."""
    return PANDOC_VERSION


# pypandoc accepts these short names, so the functions accept them too.
_ALIASES = {"md": "markdown", "tex": "latex", "dbk": "docbook"}


def _normalize(name: str) -> str:
    """Replaces a short format name, so ``md+smart`` gives ``markdown+smart``."""
    base = _base_format(name)
    return _ALIASES[base] + name[len(base):] if base in _ALIASES else name


def _base_format(name: str) -> str:
    """Returns the format name without its extensions, so ``markdown+smart`` gives ``markdown``."""
    for index, char in enumerate(name):
        if char in "+-" and index > 0:
            return name[:index]
    return name


def _check_options(to: str, extra_args: Sequence[str], filters: Optional[Iterable[str]]) -> None:
    if filters:
        raise CompatError(
            "weavon.compat does not run filter programs. Use the AST functions of weavon, "
            "for example weavon.parse and weavon.render, to change the document in Python."
        )
    if isinstance(extra_args, (str, bytes)) or not all(isinstance(arg, str) for arg in extra_args):
        raise CompatError("extra_args must be a list of strings, for example ['--standalone'].")
    args = list(extra_args)
    index = 0
    while index < len(args):
        arg = args[index]
        if arg in ("-s", "--standalone"):
            if _base_format(to) not in _BINARY_OUTPUTS:
                raise CompatError(
                    f"weavon.compat writes the document body of {to} output, so it does not support {arg}. "
                    "Run the weavon program to write a complete document."
                )
        elif arg == "--pdf-engine" or arg.startswith("--pdf-engine="):
            if arg == "--pdf-engine":
                index += 1
                engine = args[index] if index < len(args) else ""
            else:
                engine = arg.split("=", 1)[1]
            if engine != "embedded":
                raise CompatError(
                    f"weavon.compat writes PDF with the built-in engine, not with {engine or 'no engine'}. "
                    "Use --pdf-engine=embedded or leave the option out."
                )
        else:
            raise CompatError(
                f"weavon.compat does not support the option {arg}. It supports "
                + ", ".join(SUPPORTED_EXTRA_ARGS)
                + ". Run the weavon program for the other Pandoc options."
            )
        index += 1


def _convert(source: Union[str, bytes], to: str, format: Optional[str], outputfile: Optional[PathArg]) -> str:
    if not isinstance(to, str) or not to:
        raise CompatError("to must be the name of an output format, for example 'html'.")
    to = _normalize(to)
    format = _normalize(format) if format else None
    binary = _base_format(to) in _BINARY_OUTPUTS
    if binary and outputfile is None:
        raise CompatError(f"Output to {to} only works with an outputfile, because {to} is a binary format.")
    # Pandoc 3.13 has no PDF writer, so the PDF comes from the native built-in engine.
    mode = CompatMode.NATIVE if _base_format(to) == "pdf" else CompatMode.PANDOC_3_13
    try:
        from . import convert_bytes as _pkg_convert_bytes

        data = _pkg_convert_bytes(source, to, format, mode=mode)
    except WeavonLibraryNotFoundError:
        raise
    except WeavonError as error:
        raise CompatError(str(error), error.status) from error
    if not binary:
        # The pandoc program ends each text output with a newline, so pypandoc returns one.
        try:
            text = data.decode("utf-8")
        except UnicodeDecodeError:
            raise CompatError(f"The {to} output is binary. Give an outputfile.") from None
        data = (text if text.endswith("\n") else text + "\n").encode("utf-8")
    if outputfile is not None:
        Path(outputfile).write_bytes(data)
        return ""
    return data.decode("utf-8")


def convert_text(
    source: Union[str, bytes],
    to: str,
    format: Optional[str] = None,
    extra_args: Sequence[str] = (),
    encoding: str = "utf-8",
    outputfile: Optional[PathArg] = None,
    filters: Optional[Iterable[str]] = None,
) -> str:
    """Converts ``source`` and returns the output text, like ``pypandoc.convert_text``.

    ``format`` is the input format. With no ``format``, the input is
    Markdown. With an ``outputfile``, the function writes the output to that
    file and returns ``""``. A binary output format, for example ``docx`` or
    ``pdf``, needs an ``outputfile``.
    """
    _check_options(to, extra_args, filters)
    if isinstance(source, (bytes, bytearray)) and encoding.lower().replace("_", "-") not in ("utf-8", "utf8"):
        source = bytes(source).decode(encoding)
    return _convert(source, to, format, outputfile)


def _read_inputs(paths: List[Path], format: str, encoding: str) -> Union[str, bytes]:
    if _base_format(_normalize(format)) in _BINARY_INPUTS:
        if len(paths) != 1:
            raise CompatError(f"weavon.compat reads one {format} file at a time.")
        return paths[0].read_bytes()
    # Pandoc reads several text inputs as one document, with a blank line between them.
    return "\n\n".join(p.read_text(encoding=encoding) for p in paths)


def convert_file(
    source_file: Union[PathArg, Sequence[PathArg]],
    to: str,
    format: Optional[str] = None,
    extra_args: Sequence[str] = (),
    encoding: str = "utf-8",
    outputfile: Optional[PathArg] = None,
    filters: Optional[Iterable[str]] = None,
) -> str:
    """Converts a file, or a list of files, like ``pypandoc.convert_file``.

    With no ``format``, the file extension selects the input format, and a
    file with an unknown extension is read as Markdown. With an
    ``outputfile``, the function writes the output to that file and returns
    ``""``.
    """
    _check_options(to, extra_args, filters)
    items = [source_file] if isinstance(source_file, (str, os.PathLike)) else list(source_file)
    if not items:
        raise CompatError("source_file must name at least one file.")
    paths = [Path(item) for item in items]
    missing = [str(p) for p in paths if not p.is_file()]
    if missing:
        raise CompatError("weavon.compat could not find the file " + ", ".join(missing) + ".")
    if format is None:
        guessed = {_EXTENSION_FORMATS.get(p.suffix.lower(), "markdown") for p in paths}
        if len(guessed) > 1:
            raise CompatError("The input files have different formats. Give the format argument.")
        format = guessed.pop()
    return _convert(_read_inputs(paths, format, encoding), to, format, outputfile)
