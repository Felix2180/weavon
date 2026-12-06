"""The exceptions of Weavon. Each error that Weavon raises is a ``WeavonError``."""

from __future__ import annotations

from typing import Optional


class WeavonError(Exception):
    """An error of Weavon. ``status`` is the status code of the C ABI."""

    def __init__(self, message: str, status: Optional[int] = None) -> None:
        super().__init__(message)
        self.status = status


class WeavonInvalidArgError(WeavonError):
    """An argument is not valid (``WEAVON_ERR_INVALID_ARG``)."""


class WeavonConvertError(WeavonError):
    """The conversion failed (``WEAVON_ERR_CONVERT``)."""


class WeavonCancelledError(WeavonConvertError):
    """The conversion was stopped by a cancellation token (``WEAVON_ERR_CANCELLED``)."""


class WeavonTimeoutError(WeavonConvertError):
    """The conversion exceeded its deadline (``WEAVON_ERR_TIMEOUT``)."""


class WeavonPanicError(WeavonError):
    """Weavon stopped on an internal error (``WEAVON_ERR_PANIC``)."""


class WeavonUtf8Error(WeavonError):
    """A string argument or a text input is not valid UTF-8 (``WEAVON_ERR_UTF8``)."""


class WeavonLibraryNotFoundError(WeavonError):
    """The ``libweavon_c`` shared library is not available."""
