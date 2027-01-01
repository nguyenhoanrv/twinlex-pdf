"""Run every command route of the bundled core in a clean environment; tools/build-core/checks/bundled-core-check.py calls this file, it is
not run on its own.

  <core python> -I -B tools/build-core/checks/bundled-core-paths.py <core> <work directory> <fake LLM base URL> --samples <directory>
      --models <.cache directory> [--trace <module log directory>]

`--samples` holds text.pdf (a PDF with text), scan.pdf (a scanned PDF) and slides.pdf (image-only slides).
The core's environment has only a minimal PATH, an empty user directory (no caches at all), a fake key and a proxy pointing at a closed
port: every outbound connection other than the local fake LLM fails, so a route that needs to download something fails here instead of on
the user's machine. The models the core does download are copied from `--models` after the first check, which needs them missing.
Standard library only, so it runs with the core's own python, on macOS and Windows.

Every route starts the engine, `<core>/bin/twinlex`, as the app does; the engine hands most commands to the Python core beside it.
In --trace mode the routes that show which Python packages are needed skip the engine and go through bundled-trace-launch.py (same
directory): it runs the core's own `launch.py`, only putting bundled-trace/ in front of PYTHONPATH, so the environment variables still
come from the core's real launcher.
"""
from __future__ import annotations

import json
import os
import queue
import shutil
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent  # bundled-trace-launch.py sits next to this file
FAILURES: list[str] = []
WINDOWS = sys.platform == "win32"


def core_python(core: Path) -> Path:
    """The core's portable Python (python-build-standalone: `bin/python3` on macOS, `python.exe` at the root on Windows)."""
    return core / "python" / ("python.exe" if WINDOWS else "bin/python3")


def engine_command(core: Path) -> list[str]:
    r"""Command that runs the core exactly as the app does.

    On Windows the app's path to the core starts with `\\?\` (in its canonical form), which some Windows calls do not accept."""
    if WINDOWS:
        core = Path("\\\\?\\" + str(core))
    return [str(core / "bin" / ("twinlex.exe" if WINDOWS else "twinlex"))]


def traced_command(core: Path) -> list[str]:
    """Command that runs the Python core directly and logs the modules it loads."""
    return [str(core_python(core)), "-B", "-s", str(HERE / "bundled-trace-launch.py"), str(core / "launch.py")]


def clean_env(work: Path) -> dict:
    """Clean environment: minimal PATH, empty user and temp directories inside `work`, proxy pointing at a closed port."""
    home, tmp = work / "home", work / "tmp"
    for d in (home, tmp, home / "AppData" / "Roaming", home / "AppData" / "Local"):
        d.mkdir(parents=True, exist_ok=True)
    closed = "http://127.0.0.1:9"
    env = {"HOME": str(home), "OPENAI_API_KEY": "stub", "HF_HUB_OFFLINE": "1", "NO_PROXY": "127.0.0.1,localhost",
           "HTTPS_PROXY": closed, "HTTP_PROXY": closed, "ALL_PROXY": closed, "https_proxy": closed, "http_proxy": closed, "all_proxy": closed}
    if WINDOWS:
        # Without SystemRoot, Python on Windows cannot initialize sockets and random number generation; the other variables belong to the
        # operating system and do not point at any tool of the build machine.
        system_root = os.environ["SystemRoot"]
        env.update({k: os.environ[k] for k in ("SystemRoot", "SystemDrive", "windir", "ComSpec", "PATHEXT", "NUMBER_OF_PROCESSORS",
                                              "PROCESSOR_ARCHITECTURE") if k in os.environ})
        env.update({"PATH": f"{system_root}\\System32;{system_root}", "USERPROFILE": str(home), "APPDATA": str(home / "AppData" / "Roaming"),
                    "LOCALAPPDATA": str(home / "AppData" / "Local"), "TEMP": str(tmp), "TMP": str(tmp)})
    else:
        env["PATH"] = "/usr/bin:/bin"
    return env


def popen_group(cmd: list[str], **kw) -> subprocess.Popen:
    """Process in its own group, so kill_tree can also kill its child processes."""
    if WINDOWS:
        return subprocess.Popen(cmd, creationflags=subprocess.CREATE_NEW_PROCESS_GROUP, **kw)
    return subprocess.Popen(cmd, start_new_session=True, **kw)


def kill_tree(proc: subprocess.Popen) -> None:
    if WINDOWS:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    else:
        os.killpg(proc.pid, signal.SIGKILL)
    proc.wait()


SLOW_ROUTE_SECONDS = 60

# What the core downloads on first use, relative to the user's .cache.
MODEL_FILES = (
    "babeldoc/models/doclayout_yolo_docstructbench_imgsz1024.onnx",
    "twinlex/rapidocr/PP-OCRv6_det_small.onnx",
    "twinlex/rapidocr/PP-OCRv6_rec_small.onnx",
)


def leave_links_of_an_old_version(work: Path, cache: Path) -> None:
    """Version 0.4.10 linked BabelDOC's folders to those of the app; after an update the links lead nowhere, or into an app that is signed."""
    old = work / "old-app" / "core" / "models" / "babeldoc"
    (cache / "babeldoc").mkdir(parents=True)
    for name in ("fonts", "models", "cmap", "tiktoken"):
        (old / name).mkdir(parents=True)
        if WINDOWS:
            import _winapi

            _winapi.CreateJunction(str(old / name), str(cache / "babeldoc" / name))
        else:
            (cache / "babeldoc" / name).symlink_to(old / name, target_is_directory=True)
        if name != "fonts":  # one of them still leads somewhere
            (old / name).rmdir()


def first_run_without_network(
    cli: list[str], env: dict, work: Path, pdf: Path, llm: list[str]
) -> tuple[bool, str]:
    """No model, no network: the run ends with the error the app explains, before it calls the LLM, and the old links are gone."""
    cache = Path(env["HOME"]) / ".cache"
    leave_links_of_an_old_version(work, cache)
    rc, stdout = run_bounded(
        [
            *cli,
            "translate",
            str(pdf),
            "--out",
            str(work / "first-run"),
            *llm,
            "--pages",
            "1",
            "--progress-json",
        ],
        env,
        300,
        work,
        work / "first-run.log",
        capture=True,
    )
    events, error = progress_events(stdout)
    last = events[-1] if events else {}
    prepared = any(
        e.get("type") == "stage" and e.get("stage") == "prepare" for e in events
    )
    reached_llm = any(e.get("stage") in ("glossary", "translate") for e in events)
    folders = [
        cache / "babeldoc" / name for name in ("fonts", "models", "cmap", "tiktoken")
    ]
    links = [p.name for p in folders if p.is_symlink() or p.is_junction()]
    fonts = len(list((cache / "babeldoc" / "fonts").glob("*.ttf")))
    written = [p.name for p in (work / "old-app").rglob("*") if p.is_file()]
    ok = (
        rc == 1
        and last.get("code") == "asset_download"
        and prepared
        and not reached_llm
        and not links
        and fonts > 0
        and not written
        and not error
    )
    return (
        ok,
        f"rc={rc} code={last.get('code')} font={fonts} liên kết cũ còn lại={links} {error}",
    )


# Whole-book search in the bundled core: tokenizers declares huggingface_hub, which build-core prunes, so Tokenizer.from_file must work
# without it; then a small index over text.pdf (a random stand-in for the embedding model, which is downloaded on first use and not bundled)
# runs PyMuPDF chunking, the BM25 rank and the float16 vector file.
BOOK_SEARCH_CHECK = """
import importlib.util, os, sys
from pathlib import Path
assert importlib.util.find_spec("huggingface_hub") is None, "huggingface_hub is still bundled"
import numpy as np
from tokenizers import Tokenizer, models, pre_tokenizers
from twinlex import book_index, embed_model
work, pdf = Path(sys.argv[1]), Path(sys.argv[2])
tok = Tokenizer(models.WordLevel({"[UNK]": 0, "rate": 1, "limiter": 2}, unk_token="[UNK]"))
tok.pre_tokenizer = pre_tokenizers.Whitespace()
tok.save(str(work / "tokenizer.json"))
ids = Tokenizer.from_file(str(work / "tokenizer.json")).encode("rate limiter").ids
assert ids == [1, 2], ids
class Embedder:
    model_id = "stand-in"
    def embed(self, texts, kind):
        v = np.random.default_rng(len(texts)).normal(size=(len(texts), 8)).astype(np.float32)
        return v / np.linalg.norm(v, axis=1, keepdims=True)
out = work / "book-index-out"
out.mkdir(exist_ok=True)
index = book_index.build(pdf, out, Embedder())
assert book_index.load(out, Embedder()) is not None
hits = index.search("attention", ["transformer"]).hits
assert hits, "no hit"
print("ok", len(index.chunks), "chunks")
"""


def report(ok: bool, what: str, started: float, detail: str = "") -> None:
    print(f"  {'ok  ' if ok else 'LỖI'} {what} ({time.monotonic() - started:.0f}s){' ' + detail if detail else ''}", flush=True)
    if not ok:
        FAILURES.append(what)


def run_bounded(cmd: list[str], env: dict, timeout: int, cwd: Path, log: Path | None = None, capture: bool = False,
                hold_stdin: bool = False) -> tuple[int, bytes]:
    """Run a command in its own process group; on timeout kill the whole group (including the child processes of pdf2zh_next and BabelDOC).

    Without `log`: return stdout, discard stderr. With `log`: stdout and stderr go to the log, or only stderr when `capture` (stdout is
    returned). stdout is the raw bytes, so the caller checks the encoding itself. A timeout gives code -9 with a message, so the later
    routes still run. `hold_stdin`: stdin is a pipe that stays open and silent until the command ends, as the app keeps it on Windows."""
    err = open(log, "w", encoding="utf-8") if log else subprocess.DEVNULL
    out = subprocess.PIPE if capture or not log else err
    stdin, held = os.pipe() if hold_stdin else (None, None)
    try:
        proc = popen_group(cmd, env=env, cwd=cwd, stdin=stdin, stdout=out, stderr=subprocess.STDOUT if out is err else err)
        try:
            stdout, _ = proc.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            kill_tree(proc)
            return -9, f"hết giờ sau {timeout}s".encode()
        return proc.returncode, stdout or b""
    finally:
        for end in (stdin, held):
            if end is not None:
                os.close(end)
        if log:
            err.close()


def progress_events(stdout: bytes) -> tuple[list[dict], str]:
    """JSONL events of `--progress-json`; every line must be UTF-8 and valid JSON (the app reads it that way). Returns events and errors."""
    try:
        return [json.loads(line) for line in stdout.decode("utf-8").splitlines() if line.strip()], ""
    except (UnicodeDecodeError, ValueError) as e:
        return [], f"stdout không phải JSONL UTF-8: {e}"


def main() -> None:
    core, work, base = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve(), sys.argv[3]
    samples = Path(sys.argv[sys.argv.index("--samples") + 1]).resolve()
    models = Path(sys.argv[sys.argv.index("--models") + 1])
    trace_dir = Path(sys.argv[sys.argv.index("--trace") + 1]).resolve() if "--trace" in sys.argv else None
    env = clean_env(work)
    if trace_dir:
        env["IMPORT_TRACE_OUT"] = str(trace_dir)
    engine = engine_command(core)
    cli = traced_command(core) if trace_dir else engine
    text_pdf, scan_pdf, slides_pdf = samples / "text.pdf", samples / "scan.pdf", samples / "slides.pdf"
    llm = ["--model", "openai/stub", "--api-base", base]

    def run(command: list[str], args: list[str], log: str, timeout: int = 600) -> int:
        return run_bounded([*command, *args], env, timeout, work, work / log)[0]

    print(f"== lõi {core}{' (ghi module)' if trace_dir else ''}", flush=True)
    t = time.monotonic()
    rc, out = run_bounded([*engine, "translate", "--help"], env, 120, work)
    report(rc == 0 and b"--progress-json" in out, "translate --help nhắc --progress-json", t, f"rc={rc}")

    t = time.monotonic()
    ok, detail = first_run_without_network(engine, env, work, text_pdf, llm)
    report(
        ok, "lần đầu chưa có model và mất mạng, sau khi cập nhật từ bản cũ", t, detail
    )
    for name in MODEL_FILES:
        target = Path(env["HOME"]) / ".cache" / name
        target.parent.mkdir(parents=True, exist_ok=True)
        if not (models / name).is_file():
            sys.exit(
                f"Lỗi: không thấy {models / name}; chạy tools/build-core/build-core.py trước, hoặc đặt --models"
            )
        shutil.copyfile(models / name, target)

    translated: dict[str, Path] = {}
    # Each file must take its own route: the scan through OCR (result.json has "ocr"), the slides through the image-page route (has
    # "image_pages"). "text-rust" is the text route in the engine itself, which the variable turns on.
    rust = {**env, "TWINLEX_ENGINE": "rust"}
    for name, pdf, extra, path_key in [("text", text_pdf, ["--pages", "1"], None),
                                       ("text-rust", text_pdf, ["--pages", "1"], None),
                                       ("scan", scan_pdf, ["--pages", "1", "--ocr", "force"], "ocr"),
                                       ("slides", slides_pdf, ["--pages", "1-2"], "image_pages")]:
        t, out = time.monotonic(), work / f"translate-{name}"
        # The text route runs the way the app calls it on Windows, to the end: stdout has only JSONL (--progress-json), the Vietnamese stage
        # messages must pass through the pipe intact, and stdin stays open while the core waits for it to close (--cancel-on-stdin-eof).
        progress = name in ("text", "text-rust")
        rc, stdout = run_bounded([*(engine if progress else cli), "translate", str(pdf), "--out", str(out), *llm, *extra, *(["--progress-json", "--cancel-on-stdin-eof"] if progress else [])],
                                 rust if name == "text-rust" else env, 600, work, work / f"translate-{name}.log", capture=progress, hold_stdin=progress)
        events, events_error = progress_events(stdout) if progress else ([], "")
        try:
            result = json.loads((out / "result.json").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            result = {}
        ok = rc == 0 and result.get("status") == "ok" and (result.get("paragraph_count") or 0) > 0 and (path_key is None or bool(result.get(path_key)))
        detail = f"rc={rc} status={result.get('status')} paragraphs={result.get('paragraph_count')}"
        if path_key:
            detail += f" {path_key}={'có' if result.get(path_key) else 'không'}"
        if progress:
            stage_vi = any(e.get("type") == "stage" and "Dịch" in (e.get("message") or "") for e in events)
            ok = ok and not events_error and stage_vi and bool(events) and events[-1].get("type") == "done"
            detail += f" jsonl={len(events)} sự kiện, cuối={events[-1].get('type') if events else None}, lời tiếng Việt={'có' if stage_vi else 'không'}"
            detail += f" {events_error}" if events_error else ""
        if name == "text-rust":
            itself = "lõi Rust chạy lệnh translate" in (work / f"translate-{name}.log").read_text(encoding="utf-8", errors="replace")
            ok, detail = ok and itself, detail + f" lõi Rust tự dịch={'có' if itself else 'không'}"
        report(ok, f"translate {name}", t, detail)
        if time.monotonic() - t > SLOW_ROUTE_SECONDS:  # the work directory is gone when the runner ends: show why the route was slow while the log exists
            log_lines = (work / f"translate-{name}.log").read_text(encoding="utf-8", errors="replace").splitlines()
            print(f"  -- translate {name} mất hơn {SLOW_ROUTE_SECONDS}s, cuối log ({len(log_lines)} dòng):", *log_lines[-120:], sep="\n", flush=True)
        translated[name] = out

    for who, variables in (("lõi Python", env), ("lõi Rust", rust)):
        t = time.monotonic()
        ok, detail = cancel_by_closing_stdin(engine, variables, work, text_pdf, llm)
        report(ok, f"hủy bằng cách đóng stdin (cách app dừng lõi trên Windows), {who}", t, detail)

    t = time.monotonic()
    glossary = work / "glossary" / "bert.glossary.csv"
    rc = run(cli, ["glossary", str(text_pdf), "--out", str(glossary), "--pages", "1", *llm], "glossary.log")
    report(rc == 0 and glossary.is_file() and glossary.stat().st_size > 0, "glossary", t, f"rc={rc}")

    t = time.monotonic()
    one_page = work / "scan-page1.pdf"
    split_rc, _ = run_bounded([str(core_python(core)), "-B", "-c",
                               "import pikepdf, sys; src = pikepdf.open(sys.argv[1]); dst = pikepdf.new(); dst.pages.append(src.pages[0]); dst.save(sys.argv[2])",
                               str(scan_pdf), str(one_page)],
                              {**env, "PYTHONPATH": str(core / "site-packages")}, 120, work, work / "split.log")
    ocr_out = work / "scan-page1.ocr.pdf"
    rc = run(cli, ["ocr", str(one_page), str(ocr_out)], "ocr.log") if split_rc == 0 else -1
    report(rc == 0 and ocr_out.is_file(), "ocr", t, f"rc={rc}{' tách trang lỗi, xem split.log' if split_rc else ''}")

    t = time.monotonic()
    text_out = translated["text"]
    paragraphs = json.loads((text_out / "paragraphs.json").read_text(encoding="utf-8"))["paragraphs"] if (text_out / "paragraphs.json").is_file() else []
    if paragraphs:
        first = paragraphs[0]
        notes = text_out / "notes.json"
        notes.write_text(json.dumps({"version": 2, "highlights": [
            {"id": "h1", "color": "yellow", "paragraph_id": first["id"], "side": "src", "page": first["page"], "rects": [first["src_box"]],
             "text": first["src_text"][:20], "offset": 0, "note": "ghi chú thử"}]}, ensure_ascii=False), encoding="utf-8")
        annotated = work / "annotated.pdf"
        rc = run(engine, ["annotate", str(text_pdf), "--notes", str(notes), "--side", "src", "--out", str(annotated)], "annotate.log")
        report(rc == 0 and annotated.is_file(), "annotate", t, f"rc={rc}")
    else:
        report(False, "annotate", t, "không có paragraphs.json của translate text")

    t = time.monotonic()
    ok, detail = assist(cli, env, base, text_out, paragraphs[0] if paragraphs else None, work)
    report(ok, "assist explain và chat", t, detail)

    t = time.monotonic()
    rc, out = run_bounded([str(core_python(core)), "-B", "-c", BOOK_SEARCH_CHECK, str(work), str(text_pdf)],
                          {**env, "PYTHONPATH": str(core / "site-packages")}, 120, work, work / "book-search.log")
    report(rc == 0, "tìm cả sách: tokenizers không cần huggingface_hub, lập và tìm chỉ mục", t, f"rc={rc}, xem book-search.log")

    t = time.monotonic()
    env_file = work / "check.env"
    env_file.write_text(f"OPENAI_API_KEY=stub\nTWINLEX_MODEL=openai/stub\nTWINLEX_API_BASE={base}\n", encoding="utf-8")
    rc, raw = run_bounded([*engine, "check", "--env-file", str(env_file)], env, 120, work)
    out = raw.decode("utf-8", errors="replace")
    try:
        line = json.loads(out.strip().splitlines()[-1])
    except (IndexError, ValueError):
        line = {}
    report(rc == 0 and line.get("ok") is True, "check", t, f"rc={rc} {out.strip()[-200:]}")

    t = time.monotonic()
    ok, detail = gateway_catalog(engine, env, core, work)
    report(ok, "catalog: cổng model của lõi, kèm giấy phép", t, detail)

    if FAILURES:
        print(f"== {len(FAILURES)} đường lỗi: {', '.join(FAILURES)}; xem log trong {work}")
        sys.exit(1)
    print("== mọi đường đạt")


def gateway_catalog(cli: list[str], env: dict, core: Path, work: Path) -> tuple[bool, str]:
    """The provider table comes from the gateway shipped in the core (the clean environment names no other one), and the licenses of the
    software inside it are shipped too."""
    folder = core / "gateway"
    if not (folder / ("twinlex-gateway.exe" if WINDOWS else "twinlex-gateway")).is_file():
        return False, f"không có twinlex-gateway trong {folder}"
    licenses = folder / "THIRD-PARTY-LICENSES.txt"
    text = licenses.read_text(encoding="utf-8") if licenses.is_file() else ""
    needed = ("@earendil-works/pi-ai", "GNU LIBRARY GENERAL PUBLIC LICENSE", "GNU LESSER GENERAL PUBLIC LICENSE")  # Bun links LGPL code
    if missing := [name for name in needed if name not in text]:
        return False, f"{licenses} thiếu {', '.join(missing)}"
    rc, raw = run_bounded([*cli, "catalog"], env, 120, work, work / "catalog.log", capture=True)
    try:
        providers = json.loads(raw)["providers"]
    except (KeyError, TypeError, ValueError):
        providers = []
    return rc == 0 and bool(providers), f"rc={rc} {len(providers)} nhà cung cấp"


def cancel_by_closing_stdin(cli: list[str], env: dict, work: Path, pdf: Path, llm: list[str]) -> tuple[bool, str]:
    """`translate --progress-json --cancel-on-stdin-eof`: when stdin is closed right after the first stage event, the core must clean up by
    itself, report `error` with `cancelled` and exit with code 130 within 60 seconds, without the app having to force it to stop."""
    log = open(work / "cancel.log", "w", encoding="utf-8")
    proc = popen_group([*cli, "translate", str(pdf), "--out", str(work / "translate-cancel"), *llm, "--pages", "1", "--progress-json",
                        "--cancel-on-stdin-eof"], env=env, cwd=work, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
    events: list[dict] = []
    watchdog = threading.Timer(120, kill_tree, args=(proc,))  # a hung core must not hang the whole test
    watchdog.start()
    try:
        for raw in proc.stdout:
            events.append(json.loads(raw))
            if events[-1].get("type") == "stage":
                proc.stdin.close()
                break
        events += [json.loads(line) for line in proc.stdout.read().splitlines() if line.strip()]
        rc = proc.wait(timeout=60)
    except Exception as e:  # noqa: BLE001  any error means the cancel route is broken
        return False, f"{type(e).__name__}: {str(e)[:200]}"
    finally:
        watchdog.cancel()
        if proc.poll() is None:
            kill_tree(proc)
        log.close()
    last = events[-1] if events else {}
    ok = rc == 130 and last.get("type") == "error" and last.get("cancelled") is True
    return ok, f"rc={rc} sự kiện cuối={last.get('type')} cancelled={last.get('cancelled')}"


def assist(cli: list[str], env: dict, base: str, out_dir: Path, paragraph: dict | None, work: Path) -> tuple[bool, str]:
    """One Explain and one chat question through `assist --stdio`; each must give text (AG-UI `TEXT_MESSAGE_CONTENT`) then
    `RUN_FINISHED`. Closing stdin must make it exit."""
    if paragraph is None:
        return False, "không có đoạn để hỏi"
    log = open(work / "assist.log", "w", encoding="utf-8")
    proc = popen_group([*cli, "assist", "--stdio", "--env-file", os.devnull, "--api-base", base], env=env, cwd=work,
                       stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log, text=True, encoding="utf-8", bufsize=1)
    events: queue.Queue = queue.Queue()
    threading.Thread(target=lambda: [events.put(line) for line in proc.stdout], daemon=True).start()

    def wait(pred, timeout: float = 60.0) -> list[dict]:
        seen, end = [], time.monotonic() + timeout
        while time.monotonic() < end:
            try:
                ev = json.loads(events.get(timeout=0.5))
            except queue.Empty:
                continue
            except ValueError:
                continue
            if isinstance(ev, dict) and isinstance(ev.get("event"), dict):  # a question's AG-UI event in its {id, event} envelope
                ev = {"id": ev.get("id"), **ev["event"]}
            seen.append(ev)
            if pred(ev):
                return seen
        raise TimeoutError(f"hết giờ, đã nhận {seen[-3:]}")

    try:
        wait(lambda e: e.get("type") == "ready")
        common = {"type": "ask", "model": "openai/stub", "out_dir": str(out_dir), "paragraph_id": paragraph["id"], "side": "src"}
        proc.stdin.write(json.dumps({"id": "e1", "mode": "explain", "selection": paragraph["src_text"][:30], "messages": [], **common}) + "\n")
        proc.stdin.flush()
        explain = wait(lambda e: e.get("id") == "e1" and e.get("type") in ("RUN_FINISHED", "RUN_ERROR"))
        proc.stdin.write(json.dumps({"id": "c1", "mode": "chat", "messages": [{"role": "user", "content": "Đoạn này nói gì?"}], **common}) + "\n")
        proc.stdin.flush()
        chat = wait(lambda e: e.get("id") == "c1" and e.get("type") in ("RUN_FINISHED", "RUN_ERROR"))
        proc.stdin.close()
        proc.wait(timeout=15)
    except Exception as e:  # noqa: BLE001  any error means the assist route is broken, without stopping the whole test
        return False, f"{type(e).__name__}: {str(e)[:300]}"
    finally:
        if proc.poll() is None:
            kill_tree(proc)
        log.close()
    good = all(any(e.get("type") == "TEXT_MESSAGE_CONTENT" for e in evs) and evs[-1].get("type") == "RUN_FINISHED" for evs in (explain, chat))
    return good and proc.returncode == 0, f"rc={proc.returncode} explain={explain[-1].get('type')} chat={chat[-1].get('type')}"


if __name__ == "__main__":
    main()
