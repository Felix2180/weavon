"""The ctypes binding of the Weavon C ABI (``weavon.h``, ADR 29).

Each call runs in the process. No call starts a subprocess. The library
copies each result into Python memory and then releases the C buffers.
"""

from __future__ import annotations

import ctypes
import ctypes.util
import enum
import json
import os
import platform
import threading
from pathlib import Path
from typing import Any, Dict, List, Optional, Union

from ._errors import (
    WeavonCancelledError,
    WeavonConvertError,
    WeavonError,
    WeavonInvalidArgError,
    WeavonLibraryNotFoundError,
    WeavonPanicError,
    WeavonTimeoutError,
    WeavonUtf8Error,
)
from .ast import Document

__all__ = [
    "CompatMode",
    "WeavonCancelledError",
    "WeavonClient",
    "WeavonConvertError",
    "WeavonError",
    "WeavonInvalidArgError",
    "WeavonLibraryNotFoundError",
    "WeavonPanicError",
    "WeavonTimeoutError",
    "WeavonUtf8Error",
    "Source",
    "default_client",
]

Source = Union[str, bytes, bytearray, memoryview]

# Status codes of WeavonResult.status (weavon.h).
_OK = 0
_ERR_INVALID_ARG = 1
_ERR_CONVERT = 2
_ERR_PANIC = 3
_ERR_UTF8 = 4
_ERR_CANCELLED = 5
_ERR_TIMEOUT = 6

# The diff formats with binary output, in lowercase.
_BINARY_DIFF_FORMATS = frozenset({"docx", "pdf"})

# The largest value of a ``size_t`` argument.
_SIZE_MAX = 2 ** (8 * ctypes.sizeof(ctypes.c_size_t)) - 1


_ERRORS = {
    _ERR_INVALID_ARG: WeavonInvalidArgError,
    _ERR_CONVERT: WeavonConvertError,
    _ERR_PANIC: WeavonPanicError,
    _ERR_UTF8: WeavonUtf8Error,
    _ERR_CANCELLED: WeavonCancelledError,
    _ERR_TIMEOUT: WeavonTimeoutError,
}


def _error(status: int, message: str) -> WeavonError:
    return _ERRORS.get(status, WeavonError)(message, status)


class CompatMode(enum.IntEnum):
    """The conversion mode."""

    NATIVE = 0
    """The Weavon behaviour, with the native extensions and steps."""
    PANDOC_3_14 = 1
    """Output that is byte-identical to Pandoc 3.14."""
    PANDOC = 1
    """Alias for the default Pandoc compatibility mode (Pandoc 3.14)."""
    PANDOC_3_13 = 1
    """Backward-compatible alias for ``PANDOC_3_14``."""


class _ConvertOptions(ctypes.Structure):
    _fields_ = [
        ("struct_size", ctypes.c_size_t),
        ("mode", ctypes.c_int32),
        ("main_content", ctypes.c_int32),
        ("clean", ctypes.c_int32),
        ("base_url", ctypes.c_char_p),
        ("timeout_ms", ctypes.c_uint64),
        ("cancel_token", ctypes.c_void_p),
        ("standalone", ctypes.c_int32),
        ("math_method", ctypes.c_char_p),
    ]


class _Result(ctypes.Structure):
    # ``data`` and ``error`` are ``c_void_p``, so ctypes keeps the raw
    # pointers for ``weavon_result_free`` and does not convert them.
    _fields_ = [
        ("status", ctypes.c_int32),
        ("data", ctypes.c_void_p),
        ("len", ctypes.c_size_t),
        ("error", ctypes.c_void_p),
    ]


def _library_name() -> str:
    system = platform.system()
    if system == "Darwin":
        return "libweavon_c.dylib"
    if system == "Windows":
        return "weavon_c.dll"
    return "libweavon_c.so"


def _not_found(detail: str) -> WeavonLibraryNotFoundError:
    name = _library_name()
    return WeavonLibraryNotFoundError(
        f"{detail}\n"
        f"Build the library with `cargo build -p weavon-c --release`. "
        f"The build writes target/release/{name}.\n"
        f"Then set WEAVON_LIB_PATH to that file, give lib_path to WeavonClient, "
        f"or put {name} next to the weavon package."
    )


def _load_library(lib_path: Union[str, "os.PathLike[str]", None]) -> ctypes.CDLL:
    """Loads the library from the first location that applies.

    The order is the ``lib_path`` argument, the ``WEAVON_LIB_PATH``
    environment variable, the package directory, and the system search path.
    A ``lib_path`` or ``WEAVON_LIB_PATH`` that is a directory names the
    directory of the library.
    """
    name = _library_name()
    explicit: List[tuple] = []
    if lib_path is not None:
        explicit.append(("lib_path", Path(lib_path)))
    env = os.environ.get("WEAVON_LIB_PATH")
    if env:
        explicit.append(("WEAVON_LIB_PATH", Path(env)))
    for label, path in explicit:
        if path.is_dir():
            path = path / name
        if not path.is_file():
            raise _not_found(f"{label} names {str(path)!r}, and that file does not exist.")
        try:
            return ctypes.CDLL(str(path))
        except OSError as exc:
            raise _not_found(f"Could not load {str(path)!r} from {label}: {exc}") from exc

    adjacent = Path(__file__).resolve().parent / name
    if adjacent.is_file():
        return ctypes.CDLL(str(adjacent))

    found = ctypes.util.find_library("weavon_c")
    for candidate in filter(None, (found, name)):
        try:
            return ctypes.CDLL(candidate)
        except OSError:
            continue
    raise _not_found(f"Could not find {name}.")


def _bind(lib: ctypes.CDLL) -> None:
    buf = ctypes.c_char_p  # A pointer to bytes. The length is a separate argument.
    text = ctypes.c_char_p
    size = ctypes.c_size_t
    i32 = ctypes.c_int32

    lib.weavon_version.argtypes = []
    lib.weavon_version.restype = ctypes.c_char_p
    signatures = {
        "weavon_convert": [buf, size, text, text, i32],
        "weavon_convert_with_options": [buf, size, text, text, i32, i32, i32, text],
        "weavon_diff": [buf, size, text, buf, size, text, text, text],
        "weavon_chunk": [buf, size, text, size, size, i32, i32],
        "weavon_lint": [buf, size, text, text],
    }
    for symbol, argtypes in signatures.items():
        function = getattr(lib, symbol)
        function.argtypes = argtypes
        function.restype = _Result
    if hasattr(lib, "weavon_convert_ex"):
        lib.weavon_convert_ex.argtypes = [buf, size, text, text, ctypes.POINTER(_ConvertOptions)]
        lib.weavon_convert_ex.restype = _Result
    lib.weavon_result_free.argtypes = [ctypes.POINTER(_Result)]
    lib.weavon_result_free.restype = None


def _source_bytes(source: Source, name: str = "source") -> bytes:
    if isinstance(source, str):
        try:
            return source.encode("utf-8")
        except UnicodeEncodeError as exc:
            raise WeavonUtf8Error(f"{name} is not valid UTF-8: {exc}", _ERR_UTF8) from exc
    if isinstance(source, (bytes, bytearray, memoryview)):
        return bytes(source)
    raise WeavonInvalidArgError(
        f"{name} must be str or bytes, not {type(source).__name__}.", _ERR_INVALID_ARG
    )


def _c_string(value: Optional[str], name: str) -> Optional[bytes]:
    """Encodes a text argument as a NUL-terminated C string.

    An embedded NUL character would cut the C string short, so it is an
    error.
    """
    if value is None:
        return None
    if not isinstance(value, str):
        raise WeavonInvalidArgError(
            f"{name} must be str or None, not {type(value).__name__}.", _ERR_INVALID_ARG
        )
    if "\x00" in value:
        raise WeavonInvalidArgError(f"{name} contains a NUL character.", _ERR_INVALID_ARG)
    try:
        return value.encode("utf-8")
    except UnicodeEncodeError as exc:
        raise WeavonUtf8Error(f"{name} is not valid UTF-8: {exc}", _ERR_UTF8) from exc


def _decode_text(data: bytes, what: str, alternative: str = "convert_bytes") -> str:
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise WeavonInvalidArgError(
            f"The {what!r} output is binary. Use {alternative} for binary output.",
            _ERR_INVALID_ARG,
        ) from exc


def _decode_result(data: bytes, what: str) -> str:
    """Decodes the UTF-8 text that a C ABI function returns."""
    try:
        return data.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise WeavonError(f"The {what} result is not valid UTF-8: {exc}", _ERR_UTF8) from exc


def _size(value: Any, name: str) -> int:
    """Checks a count argument: an ``int`` from 0 to the ``size_t`` maximum."""
    if isinstance(value, bool) or not isinstance(value, int):
        raise WeavonInvalidArgError(
            f"{name} must be int, not {type(value).__name__}.", _ERR_INVALID_ARG
        )
    if not 0 <= value <= _SIZE_MAX:
        raise WeavonInvalidArgError(
            f"{name} must be from 0 to {_SIZE_MAX}, not {value}.", _ERR_INVALID_ARG
        )
    return value


class WeavonClient:
    """One loaded ``libweavon_c`` library.

    ``lib_path`` names the library file or its directory. With no
    ``lib_path``, the client uses ``WEAVON_LIB_PATH``, the package directory
    or the system search path.
    """

    def __init__(self, lib_path: Union[str, "os.PathLike[str]", None] = None) -> None:
        self._lib = _load_library(lib_path)
        _bind(self._lib)

    def _call(self, symbol: str, *args: Any) -> bytes:
        try:
            result = getattr(self._lib, symbol)(*args)
        except ctypes.ArgumentError as exc:
            raise WeavonInvalidArgError(
                f"An argument of {symbol} is not valid: {exc}", _ERR_INVALID_ARG
            ) from exc
        try:
            # Copy the bytes before weavon_result_free releases them. The
            # copy uses ``len``, so binary output with 0 bytes stays whole.
            status = result.status
            data = ctypes.string_at(result.data, result.len) if result.data and result.len else b""
            message = ctypes.string_at(result.error).decode("utf-8", "replace") if result.error else ""
        finally:
            self._lib.weavon_result_free(ctypes.byref(result))
        if status != _OK:
            raise _error(status, message or f"Weavon returned status {status}.")
        return data

    def version(self) -> str:
        """Returns the Weavon version, for example ``"0.3.0"``."""
        return self._lib.weavon_version().decode("utf-8")

    def convert_bytes(
        self,
        source: Source,
        to_format: str,
        from_format: Optional[str] = None,
        *,
        mode: CompatMode = CompatMode.NATIVE,
        main_content: bool = False,
        clean: bool = False,
        base_url: Optional[str] = None,
        standalone: bool = False,
        math: Optional[str] = None,
        timeout_ms: int = 0,
    ) -> bytes:
        """Converts a document and returns the output bytes.

        With no ``from_format``, native mode sniffs the input and compat mode
        uses ``markdown``. ``main_content``, ``clean`` and ``base_url`` have
        an effect only in native mode.
        """
        data = _source_bytes(source)
        to_c = _c_string(to_format, "to_format")
        if to_c is None:
            raise WeavonInvalidArgError("to_format must not be None.", _ERR_INVALID_ARG)
        from_c = _c_string(from_format, "from_format")
        base_c = _c_string(base_url, "base_url")
        math_c = _c_string(math, "math")
        timeout_val = _size(timeout_ms, "timeout_ms")
        mode_value = int(mode)
        default_math = math is None or (mode == CompatMode.NATIVE and math == "mathml")
        needs_ex = bool(standalone) or not default_math or timeout_val > 0
        if needs_ex:
            if not hasattr(self._lib, "weavon_convert_ex"):
                raise WeavonInvalidArgError(
                    "standalone, custom math, and timeout_ms require libweavon_c 0.3.0 or newer (weavon_convert_ex).",
                    _ERR_INVALID_ARG,
                )
            opts = _ConvertOptions(
                struct_size=ctypes.sizeof(_ConvertOptions),
                mode=mode_value,
                main_content=int(bool(main_content)),
                clean=int(bool(clean)),
                base_url=base_c,
                timeout_ms=timeout_val,
                cancel_token=None,
                standalone=int(bool(standalone)),
                math_method=math_c,
            )
            return self._call("weavon_convert_ex", data, len(data), from_c, to_c, ctypes.byref(opts))
        if main_content or clean or base_c is not None:
            return self._call(
                "weavon_convert_with_options",
                data, len(data), from_c, to_c, mode_value,
                int(bool(main_content)), int(bool(clean)), base_c,
            )
        return self._call("weavon_convert", data, len(data), from_c, to_c, mode_value)

    def convert(
        self,
        source: Source,
        to_format: str,
        from_format: Optional[str] = None,
        *,
        mode: CompatMode = CompatMode.NATIVE,
        main_content: bool = False,
        clean: bool = False,
        base_url: Optional[str] = None,
        standalone: bool = False,
        math: Optional[str] = None,
        timeout_ms: int = 0,
    ) -> str:
        """Converts a document and returns the output text.

        Use ``convert_bytes`` for binary output, for example PDF or DOCX.
        """
        data = self.convert_bytes(
            source, to_format, from_format,
            mode=mode, main_content=main_content, clean=clean, base_url=base_url,
            standalone=standalone, math=math, timeout_ms=timeout_ms,
        )
        return _decode_text(data, to_format)

    def diff(
        self,
        old: Source,
        new: Source,
        to_format: str = "criticmarkup",
        *,
        old_format: Optional[str] = None,
        new_format: Optional[str] = None,
        author: Optional[str] = None,
    ) -> Union[str, bytes]:
        """Compares two documents block by block and word by word.

        ``to_format`` is ``criticmarkup``, ``html``, ``markdown``, ``json``,
        ``docx`` or ``pdf``. A ``docx`` or ``pdf`` diff gives bytes. The
        other formats give text.
        """
        old_data = _source_bytes(old, "old")
        new_data = _source_bytes(new, "new")
        to_c = _c_string(to_format, "to_format")
        data = self._call(
            "weavon_diff",
            old_data, len(old_data), _c_string(old_format, "old_format"),
            new_data, len(new_data), _c_string(new_format, "new_format"),
            to_c, _c_string(author, "author"),
        )
        if to_format.lower() in _BINARY_DIFF_FORMATS:
            return data
        return _decode_text(data, to_format, 'to_format="pdf" or "docx"')

    def chunk(
        self,
        source: Source,
        from_format: Optional[str] = None,
        *,
        max_tokens: int = 512,
        overlap_tokens: int = 64,
        main_content: bool = False,
        clean: bool = False,
    ) -> List[Dict[str, Any]]:
        """Splits a document into chunks for retrieval.

        Each chunk is a dict with ``index``, ``heading_path``, ``markdown``,
        ``token_estimate``, ``char_count``, ``block_start``, ``block_end``
        and ``metadata``.
        """
        max_tokens = _size(max_tokens, "max_tokens")
        overlap_tokens = _size(overlap_tokens, "overlap_tokens")
        data = _source_bytes(source)
        text = _decode_result(
            self._call(
                "weavon_chunk",
                data, len(data), _c_string(from_format, "from_format"),
                max_tokens, overlap_tokens, int(bool(main_content)), int(bool(clean)),
            ),
            "chunk",
        )
        return [json.loads(line) for line in text.split("\n") if line]

    def lint(
        self,
        source: Source,
        from_format: Optional[str] = None,
        *,
        format: str = "json",
    ) -> Any:
        """Checks a document.

        ``format`` is ``json``, ``sarif`` (SARIF 2.1.0) or ``human``. The
        ``json`` and ``sarif`` formats give parsed JSON. The ``human``
        format gives text.
        """
        data = _source_bytes(source)
        text = _decode_result(
            self._call(
                "weavon_lint",
                data, len(data), _c_string(from_format, "from_format"), _c_string(format, "format"),
            ),
            "lint",
        )
        return text if format == "human" else json.loads(text)

    def parse(
        self,
        source: Source,
        from_format: Optional[str] = None,
        *,
        mode: CompatMode = CompatMode.NATIVE,
        main_content: bool = False,
        clean: bool = False,
        base_url: Optional[str] = None,
        standalone: bool = False,
    ) -> Document:
        """Reads a document into a typed ``Document`` in the process."""
        raw = self.convert_bytes(
            source, "json", from_format,
            mode=mode, main_content=main_content, clean=clean, base_url=base_url,
            standalone=standalone,
        )
        return Document.from_json(raw)

    def render_bytes(
        self,
        doc: Document,
        to_format: str,
        *,
        mode: CompatMode = CompatMode.NATIVE,
        standalone: bool = False,
        math: Optional[str] = None,
    ) -> bytes:
        """Writes a ``Document`` in a format and returns the output bytes."""
        if not isinstance(doc, Document):
            raise WeavonInvalidArgError(
                f"doc must be a Document, not {type(doc).__name__}.", _ERR_INVALID_ARG
            )
        return self.convert_bytes(
            doc.to_json(), to_format, "json",
            mode=mode, standalone=standalone, math=math,
        )

    def render(
        self,
        doc: Document,
        to_format: str,
        *,
        mode: CompatMode = CompatMode.NATIVE,
        standalone: bool = False,
        math: Optional[str] = None,
    ) -> str:
        """Writes a ``Document`` in a format and returns the output text.

        Use ``render_bytes`` for binary output, for example PDF or DOCX.
        """
        return _decode_text(
            self.render_bytes(doc, to_format, mode=mode, standalone=standalone, math=math),
            to_format,
            "render_bytes",
        )


_default: Optional[WeavonClient] = None
_default_lock = threading.Lock()


def default_client() -> WeavonClient:
    """Returns the shared client of the module-level functions."""
    global _default
    with _default_lock:
        if _default is None:
            _default = WeavonClient()
        return _default
