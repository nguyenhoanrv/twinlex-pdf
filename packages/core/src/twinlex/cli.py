"""Lệnh `twinlex`.

  twinlex translate <file.pdf> [--out DIR] [--glossary CSV] [--no-review] [--pages 1-3] [--image-mode auto|overlay|babeldoc] [--no-toc] [--no-figure-labels] [--no-retouch] [--rebuild | --append [--retranslate reuse|fresh]] [--progress-json] ...
  twinlex glossary  <file.pdf> --out <glossary.csv> [--core CSV] [--no-review] [--pages 1-3]
  twinlex ocr       <scan.pdf> <out.pdf> [--lang eng]
  twinlex proxy     [--port 8765] [--log FILE] [--dump FILE] [--no-review]
  twinlex annotate  <file.pdf> --notes <out>/notes.json --side src|dst --out <annotated.pdf>   (xuất highlight và ghi chú thành annotation PDF)
  twinlex assist    --stdio [--env-file FILE] [--api-base URL]   (trợ lý đọc: request JSONL vào stdin, sự kiện JSONL ra stdout)
  twinlex check     --env-file FILE [--model M]   (kiểm cấu hình và kết nối tới model: in một dòng JSON {ok, model, latency_s, price_known, error})
  twinlex catalog   [--provider ID [--live --env-file FILE [--base-url URL]]]   (danh sách provider và model gợi ý: in một dòng JSON)

Key và model đọc từ biến môi trường hoặc file .env trong thư mục hiện tại (xem .env.example).
"""  # noqa: E501 - this docstring is the --help text (RawDescriptionHelpFormatter): one usage line per command, unwrapped

import argparse
import json
import os
import re
import shutil
import signal
import sys
import tempfile
import time
from pathlib import Path
from typing import cast

from . import __version__, source_lang
from .config import DEFAULT_MODEL, Settings, install_redaction
from .events import Progress, cancel_on_stdin_eof, cancel_requested
from .file_errors import InputError, code_of
from .llm import LLM


def add_llm_args(p: argparse.ArgumentParser):
    p.add_argument("--env-file", type=Path, default=Path(".env"), help="file biến môi trường (mặc định .env trong thư mục hiện tại)")
    p.add_argument("--model", help="model dạng nhà-cung-cấp/tên, ví dụ openrouter/deepseek/deepseek-chat, anthropic/claude-sonnet-4-5")
    p.add_argument("--review-model", help="model cho lượt soát (mặc định = --model)")
    p.add_argument("--glossary-model", help="model cho lượt 0 rút thuật ngữ, có thể chọn model rẻ (mặc định = --model)")
    p.add_argument("--api-base", help="base URL máy chủ OpenAI-compatible tự chọn (dùng với model openai/<tên>)")
    p.add_argument("--qps", type=float, help="số request mỗi giây tới nhà cung cấp (mặc định 8)")
    p.add_argument("--workers", type=int, help="số luồng song song của lượt 0 rút thuật ngữ và của các trang mục lục (mặc định 16)")


def settings_of(args) -> Settings:
    return Settings.from_env(
        args.env_file,
        model=args.model,
        review_model=args.review_model,
        glossary_model=args.glossary_model,
        api_base=args.api_base,
        qps=args.qps,
        workers=args.workers,
    )


def isolate_stdout():
    """Keep the real stdout for JSONL: everything else written to fd 1 (child processes included) is redirected to stderr."""
    events = os.fdopen(os.dup(1), "w", encoding="utf-8", buffering=1)
    os.dup2(2, 1)
    return events


def raise_on_sigterm(signum, frame):
    # `uv run` forwards SIGTERM and the app also signals the whole group: ignore the second signal so cleanup is not cut short.
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    cancel_requested.set()
    raise KeyboardInterrupt


ONNX_TEMP = re.compile(r"^onnxruntime-[0-9A-Fa-f-]{36}-(\d+)-")


def sweep_onnx_temp(own_pid: int | None = None) -> int:
    """onnxruntime (CoreML) leaves ~13 MB per run in the system temp directory and never deletes it; macOS ignores a TMPDIR changed
    mid-process, so the files cannot be collected into a private directory. The file name carries the pid of the creating process:
    delete files of dead processes or of this process, keep files of other live processes. Returns the number of entries deleted."""
    own_pid = os.getpid() if own_pid is None else own_pid
    removed = 0
    for entry in Path(tempfile.gettempdir()).glob("onnxruntime-*"):
        m = ONNX_TEMP.match(entry.name)
        if not m:
            continue
        pid = int(m.group(1))
        if pid != own_pid:
            try:
                os.kill(pid, 0)
                continue  # alive: belongs to another process
            except ProcessLookupError:
                pass
            except PermissionError:
                continue
        try:
            shutil.rmtree(entry) if entry.is_dir() else entry.unlink()
            removed += 1
        except OSError:
            pass
    return removed


def cmd_translate(args):
    sweep_onnx_temp()  # clean up after earlier runs that were hard-killed
    try:
        _cmd_translate(args)
    finally:
        sweep_onnx_temp()


def _ocr_lang(value: str) -> str:
    codes = [code for code, _ in source_lang.OCR_CODES.values()]
    if value not in codes:
        raise argparse.ArgumentTypeError(f"OCR chỉ hỗ trợ {' hoặc '.join(codes)} (tiếng Anh, tiếng Nhật), không phải {value!r}")
    return value


def _source_lang_arg(args) -> str:
    """`--source-lang`, or `--ocr-lang` (old alias: eng is en, jpn is ja); passing both flags with different values is an error."""
    if args.ocr_lang is None:
        return args.source_lang
    alias = source_lang.from_ocr_code(args.ocr_lang)
    if args.source_lang not in ("auto", alias):
        sys.exit(f"lỗi: --ocr-lang {args.ocr_lang} (nguồn {alias}) khác --source-lang {args.source_lang}")
    return alias


def _cmd_translate(args):
    from .pipeline import TranslateOptions, translate

    if args.retranslate and not args.append:
        raise SystemExit("--retranslate chỉ đi cùng --append (dịch lại trang trong bản dịch đã có)")
    progress = Progress(jsonl=args.progress_json, out=isolate_stdout() if args.progress_json else None)
    signal.signal(signal.SIGTERM, raise_on_sigterm)  # the app cancels with SIGTERM: clean up child processes, then exit with code 130
    if args.cancel_on_stdin_eof:  # Windows: the app cancels by closing stdin
        cancel_on_stdin_eof()
    opts = TranslateOptions(
        out_dir=args.out,
        glossary=args.glossary,
        core=args.core,
        review=not args.no_review,
        ocr=args.ocr,
        source_lang=_source_lang_arg(args),
        image_mode=args.image_mode,
        pages=args.pages,
        ignore_cache=args.ignore_cache,
        toc=not args.no_toc,
        figure_labels=not args.no_figure_labels,
        retouch=not args.no_retouch,
        rebuild=args.rebuild,
        append=args.append,
        retranslate=args.retranslate,
        port=args.port,
        timeout=args.timeout,
        extra_args=args.pdf2zh_args,
    )
    try:
        translate(args.pdf, settings_of(args), opts, progress)
    except KeyboardInterrupt:
        progress.error("Đã hủy", cancelled=True)
        progress.log("đã hủy")
        sweep_onnx_temp()  # os._exit skips finally
        os._exit(130)  # do not wait for in-flight LLM threads
    except (Exception, SystemExit) as e:  # SystemExit: pdf2zh_next's argparse exits on a bad extra argument
        if not args.progress_json:
            if isinstance(e, InputError):
                sys.exit(f"lỗi: {e}")
            raise
        run_log = (args.out or args.pdf.resolve().parent / f"{args.pdf.stem}-vi") / "run.log"
        progress.error(
            str(e) or type(e).__name__,
            log_path=run_log if run_log.exists() else None,
            code=code_of(e),
        )
        progress.log(f"lỗi: {e}")
        sys.exit(1)


def cmd_glossary(args):
    from .glossary import GlossaryJob, core_table, page_texts
    from .pages import parse_pages

    s = settings_of(args)
    indexes = parse_pages(args.pages, len(page_texts(args.pdf))) if args.pages else None
    lang, how = source_lang.resolve(args.source_lang, args.pdf, args.pages)
    print(f"== Ngôn ngữ nguồn: {source_lang.NAMES[lang]} ({how})")
    GlossaryJob(
        args.pdf,
        args.out,
        # Settings.from_env sets review_model and glossary_model (falls back to model)
        LLM(cast(str, s.glossary_model), qps=s.qps, api_base=s.api_base),
        core_csv=args.core or core_table(lang),
        workers=s.workers,
        review=not args.no_review,
        pages=indexes,
        pages_spec=args.pages,
        source_lang=lang,
    ).run()


def cmd_ocr(args):
    from .ocr import ocr_pdf

    moved = ocr_pdf(args.pdf, args.out, lang=args.lang)
    print(f"ghi {args.out}; lớp chữ đã đưa lên trên ảnh ở {moved} trang")


def cmd_proxy(args):
    from .review import Proxy, ProxyConfig, ProxyState

    s = settings_of(args)
    # pdf2zh_next enforces --qps on its side; the proxy adds no further limit
    state = ProxyState.from_config(
        ProxyConfig(
            LLM(s.model, qps=0, api_base=s.api_base),
            # Settings.from_env sets review_model and glossary_model (falls back to model)
            LLM(cast(str, s.review_model), qps=0, api_base=s.api_base),
            review=not args.no_review,
            log_path=args.log,
            dump_path=args.dump,
        )
    )
    with Proxy(state, port=args.port) as proxy:
        print(f"proxy chạy tại {proxy.base_url} | model={s.model} | soát={'bật' if state.review else 'tắt'} ({s.review_model})", flush=True)
        try:
            proxy.thread.join()
        except KeyboardInterrupt:
            pass
    print("stats:", json.dumps(state.stats))


def cmd_annotate(args):
    from .annotate import AnnotateError, run

    try:
        sys.exit(run(args))
    except AnnotateError as e:
        sys.exit(f"lỗi: {e}")


def check_connection(env_file: Path, model: str | None) -> dict:
    """Read the configuration, then send the cheapest request (one output token) to the model. Never raises: every error goes into
    `error`, with keys redacted."""
    from .config import redact

    report: dict = {"ok": False, "model": model, "latency_s": None, "price_known": None, "error": None}
    try:
        if not env_file.is_file():
            raise RuntimeError(f"không đọc được file cấu hình {env_file}")
        s = Settings.from_env(env_file, model=model)
        report["model"] = s.model
        llm = LLM(s.model, qps=0, api_base=s.api_base, retries=1)  # connection check: no retries, report errors immediately
        started = time.monotonic()
        llm.complete([{"role": "user", "content": "ping"}], max_tokens=1, allow_truncated=True)  # one token is always cut
        report["latency_s"] = round(time.monotonic() - started, 2)
        report["price_known"] = llm.usage_report()["cost_usd"] is not None
        report["ok"] = True
    except Exception as e:  # noqa: BLE001 - missing key, wrong model, network or auth errors are all results of the check
        report["error"] = redact(str(e) or type(e).__name__)
        if report["model"] is None:  # config broke before Settings: the model a translation would use (the file is already in the env)
            report["model"] = os.environ.get("TWINLEX_MODEL") or DEFAULT_MODEL
    return report


def cmd_check(args):
    out = isolate_stdout()  # stdout carries only the one JSON line, whatever a library or child process prints
    report = check_connection(args.env_file, args.model)
    out.write(json.dumps(report, ensure_ascii=False) + "\n")
    out.flush()
    sys.exit(0 if report["ok"] else 1)


def cmd_catalog(args):
    from . import catalog
    from .config import load_env_file

    out = isolate_stdout()  # stdout carries only the one JSON line, whatever a library or child process prints
    if args.live and not args.provider:
        sys.exit("lỗi: --live cần --provider")
    if args.env_file is not None:
        load_env_file(args.env_file)
    try:
        result = catalog.build(args.provider, live=args.live, base_url=args.base_url)
    except catalog.CatalogError as e:
        sys.exit(f"lỗi: {e}")
    out.write(json.dumps(result, ensure_ascii=False) + "\n")
    out.flush()


def cmd_assist(args):
    from .assist import run

    sys.exit(run(args))


def _add_translate(sub) -> None:
    t = sub.add_parser("translate", help="dịch một PDF Anh→Việt, ra PDF tiếng Việt")
    t.add_argument("pdf", type=Path)
    t.add_argument("--out", type=Path, help="thư mục đầu ra (mặc định <tên>-vi/ cạnh file gốc)")
    t.add_argument("--glossary", type=Path, help="CSV thuật ngữ đã có (source,target,tgt_lng); bỏ qua lượt 0")
    t.add_argument("--core", type=Path, help="CSV bảng ngành làm tham chiếu cho lượt 0 (mặc định bảng AI/NLP đi kèm)")
    t.add_argument("--no-review", action="store_true", help="tắt lượt soát từng đoạn (nhanh hơn, rẻ hơn); bảng thuật ngữ vẫn được soát")
    t.add_argument("--ocr", choices=["auto", "force", "skip"], default="auto", help="OCR cho PDF scan (mặc định tự phát hiện)")
    t.add_argument(
        "--source-lang",
        choices=source_lang.CHOICES,
        default="auto",
        help="ngôn ngữ của tài liệu: auto = tự nhận từ chữ của PDF (bản scan: OCR nhanh vài trang đầu), en tiếng Anh, ja tiếng Nhật (chữ "
        "ngang). Dựng lại và dịch thêm dùng ngôn ngữ của bản dịch đã có",
    )
    t.add_argument("--ocr-lang", default=None, type=_ocr_lang, help=argparse.SUPPRESS)  # old alias of --source-lang: eng is en, jpn is ja
    t.add_argument(
        "--image-mode",
        choices=["auto", "overlay", "babeldoc"],
        default="auto",
        help="trang chỉ có ảnh (slide xuất ảnh, ảnh chụp, scan): auto = Apple Vision (macOS) hoặc RapidOCR (nơi khác, hay ép bằng "
        "TWINLEX_IMAGE_OCR=rapid) đọc chữ rồi vẽ lại chữ dịch với màu, font, cỡ lấy từ ảnh; overlay = luôn vẽ lại (lỗi nếu "
        "không có engine nào); babeldoc = luôn OCR RapidOCR rồi BabelDOC (ô trắng chữ đen)",
    )
    t.add_argument("--pages", help="trang cần dịch, cú pháp pdf2zh_next: 1,2,5-8")
    t.add_argument("--ignore-cache", action="store_true", help="dịch lại dù BabelDOC đã có cache")
    t.add_argument(
        "--rebuild",
        action="store_true",
        help="dựng lại bản dịch đã có trong --out từ bộ nhớ dịch (translations.json) cộng chỗ sửa tay (overrides.json, glossary-user.csv); "
        "chỉ các đoạn thiếu hoặc bị sửa thuật ngữ mới gọi LLM; hỏng thì bản cũ còn nguyên",
    )
    t.add_argument(
        "--append",
        action="store_true",
        help="dịch thêm các trang của --pages chưa dịch vào bản dịch của cuốn sách đã có trong --out (cần --out và --pages): chỉ trang mới "
        "gọi LLM, bản dịch, highlight, ghi chú và chỗ sửa cũ giữ nguyên; hỏng thì bản cũ còn nguyên",
    )
    t.add_argument(
        "--retranslate",
        choices=["reuse", "fresh"],
        default=None,
        help="đi cùng --append: các trang đã dịch trong --pages được dịch lại trong cùng lần chạy. reuse = dùng lại câu đã lưu "
        "trong bộ nhớ dịch (gần như không tốn tiền, trang được dàn lại); fresh = gửi lại LLM các đoạn chỉ có ở những trang đó. "
        "Chỗ sửa tay vẫn được áp",
    )
    t.add_argument(
        "--no-toc", action="store_true", help="không dựng lại trang mục lục theo cột của trang gốc (giữ nguyên kết quả BabelDOC)"
    )
    t.add_argument(
        "--no-retouch",
        action="store_true",
        help="không vẽ lại tiêu đề bị BabelDOC thu nhỏ và không lấy lại bản gốc cho danh sách tài liệu tham khảo "
        "(giữ nguyên kết quả BabelDOC)",
    )
    t.add_argument(
        "--no-figure-labels",
        action="store_true",
        help="không dịch chữ trong hình dạng ảnh của trang có chữ (sơ đồ, nhãn trục, bảng chụp); "
        "mặc định đọc bằng OCR rồi vẽ lại nhãn dịch lên hình",
    )
    t.add_argument("--port", type=int, default=8765, help="cổng proxy soát (mặc định 8765)")
    t.add_argument("--timeout", type=int, default=600, help="timeout mỗi request dịch, giây")
    t.add_argument(
        "--progress-json",
        action="store_true",
        help="stdout chỉ in JSON mỗi dòng một sự kiện (stage, progress, done, error); log người đọc đi stderr",
    )
    t.add_argument(
        "--cancel-on-stdin-eof",
        action="store_true",
        help="hủy (dọn dẹp rồi thoát mã 130) khi stdin bị đóng; app dùng trên Windows, nơi không có SIGTERM",
    )
    t.add_argument("pdf2zh_args", nargs="*", help="tham số thêm cho pdf2zh_next, đặt sau `--`")
    add_llm_args(t)
    t.set_defaults(func=cmd_translate)


def _add_glossary(sub) -> None:
    g = sub.add_parser("glossary", help="chỉ chạy lượt 0: rút và soát bảng thuật ngữ")
    g.add_argument("pdf", type=Path)
    g.add_argument("--out", type=Path, required=True)
    g.add_argument("--core", type=Path)
    g.add_argument("--no-review", action="store_true")
    g.add_argument("--pages", help="chỉ rút thuật ngữ từ các trang này, cú pháp pdf2zh_next: 1,2,5-8")
    g.add_argument("--source-lang", choices=source_lang.CHOICES, default="auto", help="ngôn ngữ của tài liệu (mặc định tự nhận)")
    add_llm_args(g)
    g.set_defaults(func=cmd_glossary)


def _add_ocr(sub) -> None:
    o = sub.add_parser("ocr", help="OCR một PDF scan thành PDF có lớp chữ nằm trên ảnh")
    o.add_argument("pdf", type=Path)
    o.add_argument("out", type=Path)
    o.add_argument("--lang", default="eng", type=_ocr_lang, help="eng (tiếng Anh) hoặc jpn (tiếng Nhật)")
    o.set_defaults(func=cmd_ocr)


def _add_proxy(sub) -> None:
    p = sub.add_parser("proxy", help="chạy proxy soát độc lập (cho bộ chấm hoặc gỡ lỗi)")
    p.add_argument("--port", type=int, default=8765)
    p.add_argument("--log", type=Path, help="JSONL các đoạn bị đổi hoặc bị từ chối")
    p.add_argument("--dump", type=Path, help="JSONL mọi request (nguồn, nháp, kết quả)")
    p.add_argument("--no-review", action="store_true")
    add_llm_args(p)
    p.set_defaults(func=cmd_proxy)


def _add_annotate(sub) -> None:
    n = sub.add_parser("annotate", help="xuất highlight và ghi chú (notes.json của app) ra PDF dạng annotation để mở bằng Preview")
    n.add_argument("pdf", type=Path, help="PDF để gắn annotation (bản gốc hoặc bản dịch)")
    n.add_argument("--notes", type=Path, required=True, help="notes.json của app")
    n.add_argument("--side", choices=["src", "dst"], required=True, help="bên của PDF này: src là bản gốc, dst là bản dịch")
    n.add_argument("--out", type=Path, required=True, help="file PDF ghi ra")
    n.add_argument("--map", type=Path, help="paragraphs.json (mặc định nằm cạnh notes.json)")
    n.set_defaults(func=cmd_annotate)


def _add_assist(sub) -> None:
    a = sub.add_parser("assist", help="trợ lý đọc chạy thường trực: nhận câu hỏi JSONL ở stdin, stream câu trả lời tiếng Việt ở stdout")
    a.add_argument("--stdio", action="store_true", required=True, help="giao tiếp qua stdin/stdout (cách duy nhất hiện có)")
    a.add_argument(
        "--env-file", type=Path, default=Path(".env"), help="file biến môi trường chứa key (mặc định .env trong thư mục hiện tại)"
    )
    a.add_argument("--api-base", help="base URL máy chủ OpenAI-compatible tự chọn")
    a.set_defaults(func=cmd_assist)


def _add_check(sub) -> None:
    c = sub.add_parser(
        "check",
        help="kiểm file cấu hình và kết nối tới model bằng một yêu cầu rẻ nhất; "
        "in một dòng JSON {ok, model, latency_s, price_known, error}",
    )
    c.add_argument("--env-file", type=Path, required=True, help="file biến môi trường chứa key")
    c.add_argument("--model", help="model cần kiểm (mặc định TWINLEX_MODEL trong file, rồi model mặc định)")
    c.set_defaults(func=cmd_check)


def _add_catalog(sub) -> None:
    c = sub.add_parser(
        "catalog",
        help="danh sách provider (không tham số) hoặc model gợi ý của một provider; in một dòng JSON khớp model-catalog.schema.json",
    )
    c.add_argument(
        "--provider", help="id provider cần liệt kê model, ví dụ openrouter, anthropic, claude, other (lệnh không tham số liệt kê mọi id)"
    )
    c.add_argument(
        "--live", action="store_true", help="hỏi thẳng provider (cần key trong --env-file, hoặc đã đăng nhập) thay vì danh mục đi kèm"
    )
    c.add_argument("--env-file", type=Path, help="file biến môi trường chứa key, chỉ để liệt kê trực tiếp")
    c.add_argument("--base-url", help="base URL của endpoint tương thích OpenAI (bắt buộc với provider other khi --live)")
    c.set_defaults(func=cmd_catalog)


def build_parser() -> argparse.ArgumentParser:
    ap = argparse.ArgumentParser(prog="twinlex", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--version", action="version", version=f"twinlex {__version__}")
    sub = ap.add_subparsers(dest="command", required=True)
    for add in (
        _add_translate,
        _add_glossary,
        _add_ocr,
        _add_proxy,
        _add_annotate,
        _add_assist,
        _add_check,
        _add_catalog,
    ):  # order of subcommands in --help
        add(sub)
    return ap


def main(argv: list[str] | None = None):
    install_redaction()
    args = build_parser().parse_args(argv)
    try:
        args.func(args)
    except (FileNotFoundError, RuntimeError) as e:
        sys.exit(f"lỗi: {e}")


if __name__ == "__main__":
    main()
