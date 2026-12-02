"""Weavon for Python. It converts documents in the process, with no subprocess.

The functions of this module use one shared ``WeavonClient``. Make a
``WeavonClient`` to load the library from a specific path.

    import weavon

    html = weavon.convert("# Hello", "html", "markdown")
"""

from __future__ import annotations

from typing import Any, Dict, List, Optional, Union

from . import ast, compat
from ._ffi import (
    CompatMode,
    WeavonClient,
    WeavonConvertError,
    WeavonError,
    WeavonInvalidArgError,
    WeavonLibraryNotFoundError,
    WeavonPanicError,
    WeavonUtf8Error,
    Source,
    default_client,
)
from .ast import Attr, Block, Document, Inline, MetaValue, Node, Target, stringify, walk

__all__ = [
    "Attr",
    "Block",
    "CompatMode",
    "Document",
    "Inline",
    "MetaValue",
    "Node",
    "WeavonClient",
    "WeavonConvertError",
    "WeavonError",
    "WeavonInvalidArgError",
    "WeavonLibraryNotFoundError",
    "WeavonPanicError",
    "WeavonUtf8Error",
    "Target",
    "ast",
    "chunk",
    "compat",
    "convert",
    "convert_bytes",
    "default_client",
    "diff",
    "lint",
    "parse",
    "render",
    "render_bytes",
    "stringify",
    "version",
    "walk",
]


def version() -> str:
    """Returns the Weavon version, for example ``"0.1.0"``."""
    return default_client().version()


def convert(
    source: Source,
    to_format: str,
    from_format: Optional[str] = None,
    *,
    mode: CompatMode = CompatMode.NATIVE,
    main_content: bool = False,
    clean: bool = False,
    base_url: Optional[str] = None,
) -> str:
    """Converts a document and returns the output text. See ``WeavonClient.convert``."""
    return default_client().convert(
        source, to_format, from_format,
        mode=mode, main_content=main_content, clean=clean, base_url=base_url,
    )


def convert_bytes(
    source: Source,
    to_format: str,
    from_format: Optional[str] = None,
    *,
    mode: CompatMode = CompatMode.NATIVE,
    main_content: bool = False,
    clean: bool = False,
    base_url: Optional[str] = None,
) -> bytes:
    """Converts a document and returns the output bytes. See ``WeavonClient.convert_bytes``."""
    return default_client().convert_bytes(
        source, to_format, from_format,
        mode=mode, main_content=main_content, clean=clean, base_url=base_url,
    )


def diff(
    old: Source,
    new: Source,
    to_format: str = "criticmarkup",
    *,
    old_format: Optional[str] = None,
    new_format: Optional[str] = None,
    author: Optional[str] = None,
) -> Union[str, bytes]:
    """Compares two documents. See ``WeavonClient.diff``."""
    return default_client().diff(
        old, new, to_format, old_format=old_format, new_format=new_format, author=author
    )


def chunk(
    source: Source,
    from_format: Optional[str] = None,
    *,
    max_tokens: int = 512,
    overlap_tokens: int = 64,
    main_content: bool = False,
    clean: bool = False,
) -> List[Dict[str, Any]]:
    """Splits a document into chunks for retrieval. See ``WeavonClient.chunk``."""
    return default_client().chunk(
        source, from_format,
        max_tokens=max_tokens, overlap_tokens=overlap_tokens,
        main_content=main_content, clean=clean,
    )


def lint(source: Source, from_format: Optional[str] = None, *, format: str = "json") -> Any:
    """Checks a document. See ``WeavonClient.lint``."""
    return default_client().lint(source, from_format, format=format)


def parse(
    source: Source,
    from_format: Optional[str] = None,
    *,
    mode: CompatMode = CompatMode.NATIVE,
    main_content: bool = False,
    clean: bool = False,
    base_url: Optional[str] = None,
) -> Document:
    """Reads a document into a typed ``Document``. See ``WeavonClient.parse``."""
    return default_client().parse(
        source, from_format,
        mode=mode, main_content=main_content, clean=clean, base_url=base_url,
    )


def render(doc: Document, to_format: str, *, mode: CompatMode = CompatMode.NATIVE) -> str:
    """Writes a ``Document`` and returns the output text. See ``WeavonClient.render``."""
    return default_client().render(doc, to_format, mode=mode)


def render_bytes(doc: Document, to_format: str, *, mode: CompatMode = CompatMode.NATIVE) -> bytes:
    """Writes a ``Document`` and returns the output bytes. See ``WeavonClient.render_bytes``."""
    return default_client().render_bytes(doc, to_format, mode=mode)
