"""Errors about files, given a code so that the app can say what happened: an input PDF that cannot be translated, a full disk, a file
that cannot be read or written.

The codes go where the codes of failed model calls go (`error` progress event, `error_code` of result.json). Unlike those, they say
nothing about the model, so a run that ends with one is not recorded as stopped by the provider (`ResumeStore.stop`).
"""

import errno
from pathlib import Path

from .downloads import DownloadError
from .llm import LLMError

# Ends the `producer` of every translated PDF: BabelDOC writes it (with its name), `OverlayWriter` for redrawn image pages.
AI_MARK = "Translation_generated_by_AI,please_carefully_discern"
NO_SPACE_ERRNOS = frozenset({errno.ENOSPC, errno.EDQUOT})
NO_SPACE_TEXTS = ("No space left on device", "not enough space on the disk")  # from libraries that keep no errno
WINDOWS_IN_USE = frozenset({32, 33})  # ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION


class InputError(RuntimeError):
    """The input PDF cannot be translated as it is. `code`: pdf_password, pdf_broken or pdf_translated."""

    def __init__(self, message: str, code: str):
        super().__init__(message)
        self.code = code


def check_input(pdf: Path) -> None:
    """Refuses, before anything is paid for, a PDF that needs a password, cannot be read, or is itself a translation."""
    import pikepdf

    try:
        with pikepdf.open(str(pdf)) as doc:
            pages = len(doc.pages)
            producer = str(doc.docinfo.get("/Producer", "")) if "/Info" in doc.trailer else ""
    except pikepdf.PasswordError as e:
        raise InputError(f"{pdf.name} có mật khẩu nên không mở được: hãy gỡ mật khẩu rồi dịch lại", "pdf_password") from e
    except pikepdf.PdfError as e:
        raise InputError(f"{pdf.name} bị hỏng hoặc không phải file PDF: {e}", "pdf_broken") from e
    if not pages:
        raise InputError(f"{pdf.name} không có trang nào: file bị hỏng", "pdf_broken")
    if AI_MARK in producer:
        raise InputError(f"{pdf.name} đã là một bản dịch: hãy dịch từ file gốc", "pdf_translated")


def file_code_of(error: BaseException) -> str | None:
    """`disk_full` or `file_access` when the error, or what caused it, is about a file; None otherwise."""
    seen: set[int] = set()
    e: BaseException | None = error
    while e is not None and id(e) not in seen:
        seen.add(id(e))
        if isinstance(e, OSError) and e.errno in NO_SPACE_ERRNOS:
            return "disk_full"
        if isinstance(e, PermissionError) or getattr(e, "winerror", None) in WINDOWS_IN_USE:
            return "file_access"
        if any(text in str(e) for text in NO_SPACE_TEXTS):
            return "disk_full"
        e = e.__cause__ or (None if e.__suppress_context__ else e.__context__)
    return None


def code_of(error: BaseException) -> str | None:
    """The code of a failed run: of the model calls, of the input PDF, of a download the run needs, or of a file problem."""
    if isinstance(error, LLMError | InputError | DownloadError):
        return error.code
    return file_code_of(error)
