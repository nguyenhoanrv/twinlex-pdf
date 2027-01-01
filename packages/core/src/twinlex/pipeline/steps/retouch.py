"""Retouch step: redraw headings BabelDOC shrank and restore reference lists from the source page (`paragraph_retouch`), then hand the
paragraphs with their new boxes back to the paragraph map."""

import time
from pathlib import Path

from ..context import RunContext


def run(ctx: RunContext, records: list[dict]) -> list[dict]:
    """Returns the paragraphs to write in the map (with new boxes where something was redrawn). A failure is only a warning: the PDF and
    the paragraphs stay as BabelDOC made them (`retouch` swaps the file in only when it is ready)."""
    log = ctx.progress.log
    if (
        not ctx.opts.retouch or ctx.source != ctx.pdf or not records
    ):  # scanned PDF: the source page is an image, its text styles are unknown
        return records
    start = time.monotonic()
    try:  # no separate stage event: the app's stage contract is ocr, glossary, translate
        from ...paragraph_retouch import retouch

        [output] = map(Path, ctx.result.outputs or [])

        def on_page(done: int, total: int) -> None:
            ctx.finishing(f"Chỉnh tiêu đề và tài liệu tham khảo ({done}/{total} trang)", 0.6 + 0.4 * done / total)

        records, report = retouch(ctx.pdf, output, records, log, keep=set(ctx.overrides), progress=on_page)
        for key, what in (
            ("headings", "tiêu đề vẽ lại đúng cỡ"),
            ("lists", "mục danh sách vẽ lại đúng cỡ"),
            ("references", "đoạn tài liệu tham khảo giữ bản gốc"),
            ("skipped", "đoạn để nguyên vì sửa sẽ đè hoặc xóa chữ bên cạnh"),
        ):
            if report.get(key):
                log(f"== {len(report[key])} {what} (trang {', '.join(map(str, sorted(set(report[key]))))})")
    except Exception as e:  # noqa: BLE001 - a failure in this step must not lose the BabelDOC translation already made
        log(f"   bỏ qua bước sửa tiêu đề và tài liệu tham khảo: {e}")
    ctx.timing["retouch_s"] = round(time.monotonic() - start, 1)
    return records
