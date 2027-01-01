"""Check that the app's bundled core runs every command route in a clean environment, and print the core's size.

The environment has a minimal PATH, an empty user directory, and a network blocked except for a local fake LLM. This is the proof
that the core is self-contained: no uv, no repo, nothing downloaded at run time but the models (downloads.py). Those are taken from the
folder build-core.py downloaded them into and put where the core would have, after one run without them, which must end with the error the
app explains. The user directory also starts with what version 0.4.10 left there. Runs on macOS, Windows and Linux.

  uv run python tools/build-core/checks/bundled-core-check.py
  uv run python tools/build-core/checks/bundled-core-check.py --core ".../Twinlex PDF.app/Contents/Resources/core"   # core inside the app
  uv run python tools/build-core/checks/bundled-core-check.py --trace     # also: log modules every process loaded, list unused packages
  uv run python tools/build-core/checks/bundled-core-check.py --samples <directory>   # other sample PDFs (text.pdf, scan.pdf, slides.pdf)

The default sample PDFs are three real files in samples/ when all are present (bert, the scanned attention paper, dark-deck);
without them (the CI build machine) three synthetic PDFs are built with packages/core/tests/support/make-ci-samples.py.
Routes: translate (PDF with text, scanned PDF with --ocr force, image slides), glossary, ocr, annotate, assist (explain and chat), whole-book
search (tokenizers without huggingface_hub, a small index), check, catalog (the model gateway).
Rerun after every change to build-core.py or upgrade of pdf2zh_next, BabelDOC: the list of pruned packages relies
on this check.
"""
import argparse
import gzip
import hashlib
import os
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent


def repo_root() -> Path:
    """Repository root: the nearest parent directory holding uv.lock (does not depend on where this script lives)."""
    for parent in HERE.parents:
        if (parent / "uv.lock").is_file():
            return parent
    sys.exit(f"Lỗi: không thấy uv.lock ở thư mục cha nào của {HERE}")


ROOT = repo_root()
SUPPORT = ROOT / "packages" / "core" / "tests" / "support"
REAL_SAMPLES = {"text.pdf": "samples/bert/bert.pdf", "scan.pdf": "samples/scan/attention-scanned.pdf",
                "slides.pdf": "samples/slides/dark-deck.pdf"}
MB = 1 << 20


def port_open(port: int) -> bool:
    with socket.socket() as s:
        s.settimeout(0.3)
        return s.connect_ex(("127.0.0.1", port)) == 0


class _Counter:
    """File that only counts the bytes written to it, to measure the compressed size without storing the archive."""

    def __init__(self) -> None:
        self.size = 0

    def write(self, data: bytes) -> int:
        self.size += len(data)
        return len(data)

    def flush(self) -> None:
        pass


def sizes(core: Path) -> tuple[int, int]:
    """Raw size (sum of file sizes, symlinks not followed) and the size of the whole directory as tar + gzip level 6."""
    raw = sum(p.lstat().st_size for p in core.rglob("*") if p.is_file() and not p.is_symlink())
    counter = _Counter()
    with gzip.GzipFile(fileobj=counter, mode="wb", compresslevel=6) as gz, tarfile.open(fileobj=gz, mode="w|") as tar:
        tar.add(core, arcname=core.name)
    return raw, counter.size


def duplicate_files(core: Path) -> list[list[Path]]:
    """Files over 1 MB with the same content. A symlink counts as a file: the installer holds a copy of what it points to."""
    by_size: dict[int, list[Path]] = {}
    for p in core.rglob("*"):
        if p.is_file() and p.stat().st_size > MB:
            by_size.setdefault(p.stat().st_size, []).append(p)
    by_hash: dict[str, list[Path]] = {}
    for p in (p for same in by_size.values() if len(same) > 1 for p in same):
        with open(p, "rb") as f:
            by_hash.setdefault(hashlib.file_digest(f, "sha256").hexdigest(), []).append(
                p
            )
    return [same for same in by_hash.values() if len(same) > 1]


def samples_dir(arg: str | None, work: Path) -> Path:
    """Directory with text.pdf, scan.pdf, slides.pdf: `--samples` if it has all three; else the real samples/ if present, else synthetic."""
    out = Path(arg).resolve() if arg else work / "samples"
    if all((out / name).is_file() for name in REAL_SAMPLES):
        return out
    out.mkdir(parents=True, exist_ok=True)
    if not arg and all((ROOT / src).is_file() for src in REAL_SAMPLES.values()):
        for name, src in REAL_SAMPLES.items():
            shutil.copyfile(ROOT / src, out / name)
        print(f"== PDF mẫu: samples/ thật ({', '.join(REAL_SAMPLES.values())})", flush=True)
    else:
        subprocess.run([sys.executable, str(SUPPORT / "make-ci-samples.py"), str(out)], check=True, stdout=subprocess.DEVNULL)
        print(f"== PDF mẫu: tổng hợp (packages/core/tests/support/make-ci-samples.py) trong {out}", flush=True)
    return out


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--core", default=str(ROOT / "packages" / "core" / "dist" / "core"))
    ap.add_argument("--samples", help="thư mục có text.pdf, scan.pdf, slides.pdf; nếu thư mục chưa có thì dựng PDF tổng hợp vào đó")
    ap.add_argument("--port", type=int, default=9971)
    ap.add_argument("--trace", action="store_true", help="ghi module mọi tiến trình đã nạp và liệt kê gói không được nạp")
    ap.add_argument("--models", type=Path, default=ROOT / "packages" / "core" / ".build-cache" / "home" / ".cache",
                    help="thư mục .cache có sẵn model (build-core.py tải vào đây)")
    ap.add_argument("--max-packed-mb", type=int, help="báo lỗi khi lõi nén lớn hơn ngần này MB")
    args = ap.parse_args()

    core = Path(args.core).resolve()
    python = core / "python" / ("python.exe" if sys.platform == "win32" else "bin/python3")
    engine = core / "bin" / ("twinlex.exe" if sys.platform == "win32" else "twinlex")
    if missing := [str(path) for path in (engine, core / "launch.py", python) if not path.is_file()]:
        sys.exit(f"Lỗi: không thấy {', '.join(missing)}; chạy tools/build-core/build-core.py trước.")
    # If the port already has a listener (another run of this test?), stop: the core would talk to someone else's stub.
    if port_open(args.port):
        sys.exit(f"Lỗi: cổng {args.port} đang bận; đặt --port <cổng trống>.")
    work = Path(tempfile.mkdtemp(prefix="bundled-core-check."))
    samples = samples_dir(args.samples, work)

    stub_log = open(work / "stub-llm.log", "w", encoding="utf-8")
    stub = subprocess.Popen([sys.executable, str(SUPPORT / "stub_llm.py"), "--port", str(args.port)], cwd=ROOT,
                            stdout=stub_log, stderr=subprocess.STDOUT)
    try:
        for _ in range(450):  # a fresh machine (CI) loads libraries slowly the first time, sometimes over ten seconds
            if port_open(args.port) or stub.poll() is not None:
                break
            time.sleep(0.2)
        if not port_open(args.port):
            stub_log.flush()
            tail = (work / "stub-llm.log").read_text(encoding="utf-8", errors="replace")[-3000:]
            sys.exit(f"Lỗi: LLM giả không lên ở cổng {args.port} (mã thoát {stub.poll()}). Cuối log:\n{tail}")
        cmd = [str(python), "-I", "-B", "-X", "utf8", str(HERE / "bundled-core-paths.py"), str(core), str(work),
               f"http://127.0.0.1:{args.port}/v1", "--samples", str(samples), "--models", str(args.models.resolve())]
        mods = work / "mods"
        if args.trace:
            mods.mkdir()
            cmd += ["--trace", str(mods)]
        rc = subprocess.call(cmd)  # -B: the test must not write bytecode into the core
    finally:
        stub.terminate()
        stub.wait()
        stub_log.close()

    print("== kích thước", flush=True)
    raw, packed = sizes(core)
    print(f"  {raw // MB} MB thô")
    print(f"  {packed // MB} MB nén gzip -6", flush=True)
    if args.max_packed_mb and packed > args.max_packed_mb * MB:
        print(f"  LỖI lõi nén lớn hơn giới hạn {args.max_packed_mb} MB")
        rc = 1
    copies = duplicate_files(core)
    for same in copies:
        print(
            f"  LỖI trùng nội dung ({same[0].stat().st_size // MB} MB): {', '.join(str(p.relative_to(core)) for p in same)}"
        )
        rc = 1
    links = [p for p in core.rglob("*") if p.is_symlink()]
    broken = [p for p in links if not p.exists()]
    for link in broken:
        print(f"  LỖI liên kết hỏng (không đóng gói được): {link.relative_to(core)}")
        rc = 1
    links = [p for p in links if p.exists()] if sys.platform == "darwin" else []
    for link in links:
        print(f"  LỖI symlink (bộ cài chép thành file thật): {link.relative_to(core)}")
        rc = 1
    if not copies and not links and not broken:
        print("  ok   không có file lớn nào trùng nhau")
    if args.trace:
        subprocess.call([str(python), "-I", "-B", "-X", "utf8", str(HERE / "bundled-unused-report.py"), str(core), str(mods)])
    # The core ships no bytecode and its launcher writes bytecode to the user's cache: a .pyc inside the core means the app bundle was
    # written at run time.
    pyc = sum(1 for _ in core.rglob("*.pyc"))
    if pyc:
        print(f"  LỖI lõi có {pyc} file .pyc (bytecode gói sẵn hoặc bị ghi lúc chạy)")
        rc = 1
    else:
        print("  ok   lõi không có file .pyc")
    print(f"== log trong {work}")
    sys.exit(rc)


if __name__ == "__main__":
    main()
