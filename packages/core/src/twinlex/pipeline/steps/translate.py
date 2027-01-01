"""Translation step: pdf2zh_next (BabelDOC) through the review proxy for text pages, redraw for image pages."""

import asyncio
import contextlib
import logging
import multiprocessing
import os
import secrets
import shutil
import sys
import time
from collections.abc import Callable, Coroutine
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Any

from ... import babeldoc_child, edits, merge, source_lang as _lang, splice
from ...babeldoc_tap import TAP_DIR, TRACKING_FILE
from ...config import Settings
from ...events import Progress, raise_if_cancelled
from ...file_errors import file_code_of
from ...glossary import glossary_terms, reference_region
from ...llm import LLMError
from ...math_rules import fill_rules
from ...ocr import buried_text_pages, text_on_top
from ...pages import parse_pages
from ...review import Proxy, ProxyState
from ...text_runs import join_characters, restore_order
from ..context import REVIEW_FILE, TRANSLATED, RunContext, TranslateOptions
from ..run_log import _LineHandler
from . import figures, toc

# pdf2zh_next limits every request, also those the proxy answers from the translation memory. The proxy limits the calls to the provider.
NO_QPS_LIMIT = 10_000


# what the user reads while each of BabelDOC's stages runs
STAGE_MESSAGES = {
    "Parse PDF and Create Intermediate Representation": "Đang đọc nội dung PDF",
    "DetectScannedFile": "Đang xem PDF có phải bản quét",
    "Parse Page Layout": "Đang nhận diện bố cục trang",
    "Parse Table": "Đang nhận diện bảng",
    "Parse Paragraphs": "Đang tách đoạn văn",
    "Parse Formulas and Styles": "Đang nhận diện công thức và kiểu chữ",
    "Translate Paragraphs": "AI đang dịch",
    "Typesetting": "Đang dàn chữ tiếng Việt vào trang",
    "Add Fonts": "Đang nhúng font",
    "Generate drawing instructions": "Đang vẽ lại trang",
    "Subset font": "Đang thu gọn font",
    "Save PDF": "Đang ghi PDF",
}


def stage_message(stage: str, current: int | None, total: int | None) -> str:
    """The paragraph count of the translation stage is part of the message: the first answers take a while, and the bar stands still."""
    message = STAGE_MESSAGES.get(stage, stage)
    return f"{message}: {current or 0}/{total} đoạn" if stage == "Translate Paragraphs" and total else message


def build_pdf2zh_settings(args: list[str]):
    """Builds pdf2zh_next's `SettingsModel` from exactly the argument list the `pdf2zh_next` executable accepts.

    Uses `ConfigManager().initialize_config()` (the path pdf2zh_next's own CLI takes) instead of building SettingsModel
    by hand: defaults, validation and flag names are identical to running the executable, so we depend only on the
    published command-line interface, not on the internal structure of the settings groups.
    """
    from pdf2zh_next.config import ConfigManager

    saved = sys.argv
    sys.argv = ["pdf2zh_next", *args]
    try:
        return ConfigManager().initialize_config()
    finally:
        sys.argv = saved


def use_safe_child_start_method() -> None:
    """On Linux, start pdf2zh_next's and BabelDOC's child processes with `forkserver`, as BabelDOC's own command line does.

    Python 3.12 forks by default on Linux, but not on macOS and Windows (spawn). pdf2zh_next starts the translation in a child, and BabelDOC
    starts another child to save the PDF; a fork taken while the parent has other threads running (ONNX, logging) can inherit a lock that
    nobody will release. On the scan route the save child then hit its 120 s limit twice and the run took 4 minutes longer. A child started
    by forkserver or spawn imports `twinlex` first (babeldoc_child.py), so the changes to BabelDOC are installed there too."""
    if sys.platform.startswith("linux"):
        multiprocessing.set_start_method("forkserver", force=True)


def let_children_return_memory() -> None:
    """On macOS, make BabelDOC's child process give large freed blocks back at once. By default malloc keeps them for reuse, so the layout
    model still counted for about 400 MB during the minutes spent waiting for the LLM. malloc reads this when a process starts."""
    if sys.platform == "darwin":
        os.environ.setdefault("MallocLargeCache", "0")


def prepare(ctx: RunContext) -> None:
    """Starts BabelDOC's child process ahead of the translation, unless every page is an image page (those do not go through BabelDOC)."""
    if ctx.image_pages and not ctx.text_pages:
        return
    use_safe_child_start_method()
    let_children_return_memory()
    babeldoc_child.prepare()


async def run_pdf2zh(settings, source: Path, progress: Progress, log, base: float = 0.0, span: float = 100.0) -> dict:
    """Runs `do_translate_async_stream`, turning `progress_update` into progress events. Returns the `finish` event.

    `base` and `span` assign the range [base, base + span] of the translate stage's progress bar to this pass (documents mixing image
    pages and text pages)."""
    from pdf2zh_next.high_level import do_translate_async_stream

    use_safe_child_start_method()
    let_children_return_memory()
    babeldoc_child.install()
    label = None
    high = 0.0
    last: tuple | None = None
    async for event in do_translate_async_stream(settings, source):
        raise_if_cancelled()
        kind = event.get("type")
        if kind == "progress_update":
            # BabelDOC's overall_progress sometimes goes back when moving to a new stage (94.9 then 90.2): report only non-decreasing values
            high = max(high, float(event.get("overall_progress") or 0.0))
            percent = base + span * high / 100.0
            stage_name = str(event.get("stage") or "")
            current, total = event.get("stage_current"), event.get("stage_total")
            if (stage_name, percent, current, total) != last:
                last = (stage_name, percent, current, total)
                # at the end BabelDOC's process still reads the source paragraphs back for the paragraph map (babeldoc_tap)
                message = stage_message(stage_name, current, total) if high < 100 else "Đọc lại các đoạn của bản gốc"
                progress.progress("translate", percent, current, total, message)
            if stage_name != label:  # normal mode: one line per new stage, in place of pdf2zh_next's rich bar
                label = stage_name
                log(f"   [{percent:3.0f}%] {stage_name}")
        elif kind == "finish":
            return event
        elif kind == "error":
            raise RuntimeError(f"pdf2zh_next báo lỗi: {event.get('error', 'không rõ')}")
    raise_if_cancelled()  # pdf2zh_next's event stream swallows KeyboardInterrupt and ends quietly
    raise RuntimeError("pdf2zh_next kết thúc mà không trả kết quả")


def run_until_stopped(state: ProxyState, translation: Coroutine[Any, Any, dict]) -> None:
    """Runs pdf2zh_next, and cancels it when the proxy meets an error after which no paragraph can be translated any more
    (`ProxyState.stop_error`), which is then raised. pdf2zh_next would otherwise go on, leave the remaining paragraphs in English and
    report a finished translation."""

    async def run() -> None:
        loop, task = asyncio.get_running_loop(), asyncio.current_task()
        assert task is not None

        def stop() -> None:
            with contextlib.suppress(RuntimeError):  # the loop is closed: the translation just ended, and the check below sees the error
                loop.call_soon_threadsafe(task.cancel)

        state.on_stop = stop
        await translation

    try:
        asyncio.run(run())
    except (asyncio.CancelledError, Exception):
        if state.stop_error is None:
            raise
    finally:
        state.on_stop = None
    if state.stop_error is not None:
        raise state.stop_error


def fail_on_untranslated(ctx: RunContext) -> None:
    """Ends the run when failed requests left paragraphs untranslated (`ProxyState.failure`): a translation with gaps is not a finished one,
    and the next run fills them from `.resume.json`. `run` checks its own requests; the steps that translate after it need another check."""
    assert ctx.state is not None
    if failure := ctx.state.failure():
        raise failure


@dataclass
class BabeldocPass:
    """One pdf2zh_next pass: input PDF, output folder and the pass's share of the progress bar; `settings`, `opts` and `progress` are passed
    separately."""

    source: Path
    out_dir: Path
    flags: list[str]
    pages: str | None
    base: float = 0.0
    span: float = TRANSLATED


def _uncover_text(source: Path, pages: list[int] | None, copy: Path, log: Callable[[str], None]) -> Path:
    """The PDF to translate: `source`, or `copy` where the hidden text of a searchable scan is drawn above its picture (the translation
    takes the place of that text)."""
    buried = buried_text_pages(source, pages)
    if not buried:
        return source
    lifted = copy.with_name("lifted.pdf")  # `source` may be `copy` itself
    text_on_top(source, lifted, buried)
    for index in buried_text_pages(lifted, buried):
        log(f"   trang {index + 1}: không đưa được lớp chữ lên trên ảnh quét, bản dịch của trang có thể bị ảnh che")
    return lifted.replace(copy)


def babeldoc_run(
    job: BabeldocPass, settings: Settings, opts: TranslateOptions, glossary: Path, state: ProxyState, progress: Progress
) -> None:
    """Translates `job.source` with pdf2zh_next through the review proxy; the output lands in `job.out_dir` as `<source>.vi.mono.pdf`."""
    log = progress.log
    tap = job.out_dir / TAP_DIR  # its presence asks babeldoc_tap for the data of the paragraph map
    shutil.rmtree(tap, ignore_errors=True)
    tap.mkdir(parents=True)
    source = job.source
    pages = parse_pages(job.pages, splice.page_count(source)) if job.pages else None
    copy = tap / job.source.name  # same name: BabelDOC names its output after it
    if pages and opts.spliced:  # BabelDOC works through every page of its input, also those it does not translate: empty those
        splice.light_copy(job.source, pages, copy)
        source = copy
    source = _uncover_text(source, pages, copy, log)
    filled = 0
    try:
        filled = fill_rules(source, pages, copy)
        if filled:
            source = copy
    except Exception as e:  # noqa: BLE001 - the translation is complete without it, only some formula rules stay behind
        log(f"   bỏ qua bước giữ vạch công thức: {e}")
    with Proxy(state, port=opts.port) as proxy:
        if proxy.port != opts.port:
            log(f"   cổng {opts.port} bận, proxy dùng cổng {proxy.port} (cache dịch của BabelDOC sẽ không trúng)")
        progress.stage("translate", "Dịch và dựng lại PDF")
        log(f"== Dịch bằng pdf2zh_next qua proxy {proxy.base_url} (soát: {'bật' if opts.review else 'tắt'}, model: {settings.model})")
        args = [
            "--openaicompatible",
            "--term-openaicompatible",
            "--lang-in",
            opts.source_lang,
            "--lang-out",
            "vi",
            "--output",
            str(job.out_dir),
            "--qps",
            str(NO_QPS_LIMIT),
            "--pool-max-workers",
            # enough requests waiting to be merged; the merger limits the LLM calls that run at once to the QPS
            str(max(1, int(settings.qps)) * max(1, settings.merge_batches)),
            "--openai-compatible-base-url",
            proxy.base_url,
            "--openai-compatible-api-key",
            state.token or "proxy",
            "--openai-compatible-model",
            settings.model,
            "--openai-compatible-timeout",
            str(opts.timeout),
            "--term-openai-compatible-base-url",
            proxy.base_url,
            "--term-openai-compatible-api-key",
            state.token or "proxy",
            "--term-openai-compatible-model",
            settings.model,
            "--no-auto-extract-glossary",
            "--no-dual",  # only the Vietnamese PDF is wanted
            "--glossaries",
            str(glossary),
            "--custom-system-prompt",
            _lang.system_prompt(opts.source_lang),
            *job.flags,
        ]
        if filled:
            # BabelDOC deletes filled shapes it cannot tie to a formula; a rule it leaves where it was is better than a lost one
            args.append("--no-remove-non-formula-lines")
        if opts.source_lang == "ja":
            args += [
                "--min-text-length",
                "1",
            ]  # the default of 5 characters skips short Japanese headings (概要, はじめに); spike: 2-character headings translate fine
        if job.pages:
            args += ["--pages", job.pages]
        if opts.ignore_cache or opts.bypass_cache:
            args.append("--ignore-cache")
        args += [*opts.extra_args, str(source)]
        pdf2zh_settings = build_pdf2zh_settings(args)
        raise_if_cancelled()  # importing pdf2zh_next is slow and can lose the KeyboardInterrupt
        handler = _LineHandler(log)  # pdf2zh_next's log goes to the same place as the pipeline's log (stdout or stderr)
        logging.getLogger().addHandler(handler)
        try:
            run_until_stopped(state, run_pdf2zh(pdf2zh_settings, source, progress, log, job.base, job.span))
        finally:
            logging.getLogger().removeHandler(handler)
    output = job.out_dir / f"{job.source.stem}.vi.mono.pdf"
    if output.is_file():
        _polish(output, source, job.out_dir / TAP_DIR, log)


def _polish(output: Path, source: Path, tap: Path, log) -> None:
    """Repairs what BabelDOC leaves in its PDF. The translation is complete without it: an error is only a line in the log."""
    import pymupdf

    from ... import word_breaks
    from ...turned_text import restore_turned_text

    try:
        restore_order(output)
        if (tap / TRACKING_FILE).is_file():
            text = word_breaks.translations(tap)
            with pymupdf.open(
                stream=output.read_bytes(), filetype="pdf"
            ) as doc:  # not the file itself: Windows would not let it be replaced
                join_characters(output, lambda index, glyphs: word_breaks.rejoin_words(glyphs, doc[index], text))
        else:
            join_characters(output)
    except Exception as e:  # noqa: BLE001
        log(f"   bỏ qua bước gộp ký tự thành dòng chữ: {e}")
    try:
        restore_turned_text(source, output)
    except Exception as e:  # noqa: BLE001
        log(f"   bỏ qua bước trả lại chữ xoay của trang gốc: {e}")


def _overlay_base(ctx: RunContext, share: float) -> Path | None:
    """The text pages (if any) of a mixed document go through BabelDOC first; returns the base PDF the image pages are drawn onto (None
    when all pages are images)."""
    from ...imagepage import pages_spec

    if not ctx.text_pages:
        return None
    assert ctx.glossary is not None and ctx.state is not None
    log = ctx.progress.log
    mono_path = ctx.out_dir / f"{ctx.name}.vi.mono.pdf"
    log(
        f"== {len(ctx.text_pages)} trang có chữ đi đường BabelDOC (trang "
        f"{pages_spec(ctx.text_pages)}), {len(ctx.image_pages)} trang ảnh vẽ lại sau"
    )
    # BabelDOC builds the base the image pages are drawn onto, so it needs them too, even when the run is spliced later
    babeldoc_run(
        BabeldocPass(ctx.pdf, ctx.out_dir, [], pages_spec(ctx.text_pages), base=0.0, span=TRANSLATED * share),
        ctx.settings,
        replace(ctx.opts, spliced=False),
        ctx.glossary,
        ctx.state,
        ctx.progress,
    )
    base_pdf = ctx.out_dir / f"{ctx.name}.babeldoc-base.pdf"
    shutil.move(str(mono_path), str(base_pdf))
    try:
        if ctx.opts.toc:
            toc.run(ctx, ctx.pdf, [base_pdf], ctx.text_pages)
        if ctx.opts.figure_labels:
            figures.run(ctx, [base_pdf], ctx.text_pages)
    except BaseException:  # cancelled midway: keep the BabelDOC output that cost money, renamed back to mono
        base_pdf.replace(mono_path)
        raise
    return base_pdf


def overlay(ctx: RunContext) -> None:
    """Translates and redraws the image pages; the text pages (if any) go through BabelDOC first and the image pages are drawn onto that
    output."""
    from ...imagepage import translate_and_render
    from ...imagepage.render import OverlayWriter
    from ...imagepage.translate import PageTranslator

    assert ctx.glossary is not None and ctx.state is not None
    log, opts, settings, state, out_dir, result = ctx.progress.log, ctx.opts, ctx.settings, ctx.state, ctx.out_dir, ctx.result
    mono_path = out_dir / f"{ctx.name}.vi.mono.pdf"
    share = len(ctx.text_pages) / (len(ctx.text_pages) + len(ctx.image_pages))  # share of the progress bar for text pages
    base_pdf = _overlay_base(ctx, share)
    if not ctx.text_pages:  # with text pages the translate stage was already reported in the BabelDOC step
        ctx.progress.stage("translate", "Dịch và vẽ lại trang ảnh")
    log(f"== Dịch {len(ctx.image_pages)} trang ảnh rồi vẽ lại (soát: {'bật' if opts.review else 'tắt'}, model: {settings.model})")
    # drafts and reviews are both limited on this route; only a few pages are in flight so memory does not balloon
    for llm in (state.llm, state.review_llm):
        llm.min_interval = 1.0 / settings.qps if settings.qps > 0 else 0.0
    parallel = max(1, min(int(settings.qps), 4))
    translator = PageTranslator(
        state,
        ctx.glossary,
        cache_path=out_dir / "imagepage-cache.json",
        ignore_cache=opts.ignore_cache or opts.bypass_cache,
        parallel=parallel,
        log=log,
        source_lang=opts.source_lang,
    )
    writer = OverlayWriter(ctx.pdf, base_pdf)
    ok = False
    try:
        report = translate_and_render(
            ctx.pdf,
            ctx.image_pages,
            ctx.lines,
            translator,
            writer,
            ctx.total_pages,
            parallel=parallel,
            out_dir=out_dir,
            progress=lambda done, total: ctx.progress.progress(
                "translate", TRANSLATED * (share + (1.0 - share) * done / total), done, total
            ),
        )
        writer.save(mono_path)
        ok = True
    finally:
        writer.close()
        if base_pdf is not None:
            if ok:
                base_pdf.unlink(missing_ok=True)
            else:  # failed or cancelled midway: keep the BabelDOC output that cost money, renamed back to mono
                base_pdf.replace(mono_path)
    ctx.timing["render_s"] = report["render_s"]
    ctx.map_rows["image"] = report.pop("blocks", [])
    result.layout_warnings = report["warnings"]
    if report["untranslated"]:
        result.image_untranslated = report["untranslated"]
    result.image_unchanged = report["unchanged"]
    for w in report["warnings"]:
        log(f"   cảnh báo bố cục: trang {w['page']}, {w['type']}: {w['text']!r}")
    if report["unchanged"]:
        log(f"   {len(report['unchanged'])} khối còn nguyên văn nguồn (tên riêng hoặc ký hiệu), xem image_unchanged trong result.json")


def run(ctx: RunContext, overrides: dict[str, str]) -> None:
    """Sets up the review proxy (`ctx.state`), then translates: redraw if there are image pages, otherwise one BabelDOC pass.
    `proxy_stats` is recorded even on error."""
    assert ctx.glossary is not None and ctx.memory is not None
    opts, out_dir, result, run_ = ctx.opts, ctx.out_dir, ctx.result, ctx.run
    translate_start = time.monotonic()
    ja = opts.source_lang == "ja"
    state = ProxyState(
        run_.llms["draft"],
        run_.llms["review"],
        review=opts.review,
        log_path=out_dir / REVIEW_FILE,
        memory=ctx.memory,
        overrides=overrides,
        replay=ctx.use_memory,
        token=secrets.token_hex(16),
        resume=run_.resume,
        run_id=run_.run_id,
        source_lang=opts.source_lang,
        glossary_terms=glossary_terms(ctx.glossary),
        reference_region=reference_region(ctx.source) if ja else None,
    )
    state.model_works = ctx.settings.glossary_model == ctx.settings.model and run_.llms["glossary"].usage["calls"] > 0
    state.merger = merge.BatchMerger(state.translate_batch, int(ctx.settings.qps), ctx.settings.merge_batches)
    ctx.state = state
    try:
        if ctx.image_pages:
            overlay(ctx)
        else:
            babeldoc_run(
                BabeldocPass(ctx.source, out_dir, ctx.flags, opts.pages),
                ctx.settings,
                opts,
                ctx.glossary,
                state,
                ctx.progress,
            )
        fail_on_untranslated(ctx)
    except LLMError:
        raise
    except Exception as e:
        # an image page or BabelDOC itself gave up because of the provider: keep the code, the app explains the error by it
        cause = state.failure() or state.last_error
        if cause is None or file_code_of(e):
            raise
        raise LLMError(str(e), cause.code or "internal") from e
    finally:
        result.proxy_stats = dict(state.stats)
        if cut := state.stats.get("truncated"):
            ctx.progress.log(
                f"   {cut} câu trả lời bị cắt ở giới hạn độ dài của model đã bị bỏ; đoạn nào không dịch lại được thì giữ nguyên văn"
            )
        if state.rejected:  # the proxy's guard rejected an edit: record it with the reason, that paragraph uses the machine translation
            known = {r["id"] for r in result.override_rejected or []}
            ids = edits.ids_by_key(out_dir)
            result.override_rejected = (result.override_rejected or []) + [
                {"id": ids.get(k, k), "reason": v} for k, v in state.rejected.items() if ids.get(k, k) not in known
            ]
        ctx.timing["translate_s"] = round(time.monotonic() - translate_start, 1)
        state.close()
