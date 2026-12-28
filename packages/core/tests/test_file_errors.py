"""Test that file problems end a run with a code the app can explain.

uv run pytest -q packages/core/tests/test_file_errors.py
"""

import errno
import json
import os
import subprocess
import sys

import pikepdf
import pymupdf
import pytest

from support.paths import CORE
from twinlex.file_errors import InputError, check_input, code_of
from twinlex.imagepage.render import OverlayWriter
from twinlex.llm import LLMError


def pdf(path, **save):
    with pymupdf.open() as doc:
        doc.new_page()
        if producer := save.pop("producer", None):
            doc.set_metadata({"producer": producer})
        doc.save(str(path), **save)
    return path


def encrypted(path, user_password: str):
    return pdf(path, encryption=pymupdf.PDF_ENCRYPT_AES_256, user_pw=user_password, owner_pw="owner")


def broken(path):
    path.write_bytes(b"%PDF-1.7\nnot a pdf")
    return path


def translated(path):
    return pdf(path, producer="BabelDOCv0.7.1_1798450662.0_Translation_generated_by_AI,please_carefully_discern")


@pytest.mark.parametrize(
    ("make", "code"),
    [(lambda p: encrypted(p, "secret"), "pdf_password"), (broken, "pdf_broken"), (translated, "pdf_translated")],
)
def test_an_input_that_cannot_be_translated_is_refused(tmp_path, make, code):
    with pytest.raises(InputError) as caught:
        check_input(make(tmp_path / "in.pdf"))
    assert caught.value.code == code


def test_ordinary_pdfs_pass(tmp_path):
    check_input(pdf(tmp_path / "plain.pdf"))
    check_input(encrypted(tmp_path / "owner-only.pdf", ""))  # restrictions without a password to open: readable


def test_a_redrawn_image_document_is_recognised_as_a_translation(tmp_path):
    source = pdf(tmp_path / "slides.pdf")
    writer = OverlayWriter(source)
    writer.save(tmp_path / "slides.vi.mono.pdf")
    writer.close()
    with pytest.raises(InputError):
        check_input(tmp_path / "slides.vi.mono.pdf")


def wrapped(cause: BaseException) -> RuntimeError:
    try:
        try:
            raise cause
        except BaseException as e:
            raise RuntimeError("không ghi được") from e
    except RuntimeError as outer:
        return outer


def test_codes_of_errors(check):
    full = OSError(errno.ENOSPC, "No space left on device")
    check(code_of(full) == "disk_full" and code_of(wrapped(full)) == "disk_full", "ổ đĩa đầy, kể cả khi bị bọc")
    check(code_of(pikepdf.PdfError("write: No space left on device")) == "disk_full", "thư viện không giữ errno")
    check(code_of(PermissionError(errno.EACCES, "Permission denied")) == "file_access", "không ghi được file")
    busy = OSError("being used by another process")
    busy.winerror = 32  # pyright: ignore[reportAttributeAccessIssue] - only Windows has the attribute
    check(code_of(busy) == "file_access", "file đang bị chương trình khác giữ trên Windows")
    check(code_of(LLMError("x (billing)", "billing")) == "billing", "lỗi model giữ nguyên mã")
    check(code_of(RuntimeError("khác")) is None, "lỗi khác không có mã")


def test_the_command_reports_the_code_and_leaves_nothing_behind(check, tmp_path):
    source = encrypted(tmp_path / "locked.pdf", "secret")
    cmd = [sys.executable, "-m", "twinlex.cli", "translate", str(source), "--progress-json", "--model", "openai/stub"]
    cmd += ["--api-base", "http://127.0.0.1:9/v1", "--env-file", os.devnull]
    proc = subprocess.run(cmd, capture_output=True, text=True, env={**os.environ, "OPENAI_API_KEY": "stub"}, cwd=CORE, timeout=120)
    events = [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]
    check(proc.returncode == 1 and events[-1].get("code") == "pdf_password", f"sự kiện lỗi có mã ({proc.returncode}, {events[-1:]})")
    check(not (tmp_path / "locked-vi").exists(), "không tạo thư mục kết quả")
