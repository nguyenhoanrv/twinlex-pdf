"""Builds the self-contained core for the app: the Rust engine, and the Python core it hands most commands to: portable Python + locked libraries + BabelDOC fonts, so the app runs on a
machine without uv and without the repo. The layout and OCR models and the Japanese fonts are not in it: the core downloads them the
first time they are needed (packages/core/src/twinlex/downloads.py). Runs on Apple-silicon
macOS, Windows x64 and Linux x86_64/arm64 (gnu; build it on the oldest system the release supports, Ubuntu 22.04); the built core only runs on the same platform as the build machine (the binary libraries are that
platform's builds).

  uv run python tools/build-core/build-core.py [output dir]      (default packages/core/dist/core)

Needs uv, Rust with what MuPDF needs to compile (docs/development.md), Bun and the packages of `npm ci` (for the model gateway) and network access at build time (downloading libraries and models); rerunning rebuilds from scratch, downloads are kept
in packages/core/.build-cache.
Check the freshly built core: `uv run python tools/build-core/checks/bundled-core-check.py` (every command path in a clean
environment, prints sizes).

Output (macOS about 620 MB, about 290 MB gzipped):
  bin/twinlex            the engine (packages/engine; twinlex.exe on Windows), which the app runs; it finds everything below from its own
                         place and hands the commands it does not have yet to launch.py. ONNX Runtime is part of it, except on Linux,
                         where it loads bin/libonnxruntime.so; Windows adds the Visual C++ runtime DLLs it needs
  launch.py              launcher of the Python core (tools/build-core/core-launch.py): `python -B -s launch.py <command>` sets PYTHONPATH, the paths to
                         models and the bytecode directory relative to its own location, then runs `python -m twinlex.cli`
  python/                uv's portable CPython (python-build-standalone), without pip, Tk, idle; Windows adds the Visual C++
                         runtime DLLs
  site-packages/         the libraries of uv.lock (no dev) and twinlex, unused packages pruned, plus core-shims/ (a trimmed
                         skimage); no bytecode (compiled into the user's cache on first run); on macOS the binary libraries
                         are stripped and ad-hoc signed
  gateway/               twinlex-gateway, the executable that calls the model providers (packages/gateway, compiled by Bun), and
                         THIRD-PARTY-LICENSES.txt, the licenses of the software inside it
  models/babeldoc/       English font families and one symbol font, the layout model, cmaps, BabelDOC's tiktoken
"""
from __future__ import annotations

import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = next(p for p in HERE.parents if (p / "uv.lock").is_file())  # repository root
CORE = ROOT / "packages" / "core"
CACHE = CORE / ".build-cache"
PYVER = "3.12"
WINDOWS = sys.platform == "win32"
LINUX = sys.platform.startswith("linux")
# ONNX Runtime for the engine on Linux, the version the Python core uses: Microsoft's build runs on glibc 2.28, while the one that the crate
# `ort` links into the executable needs 2.38. SHA-256 by machine.
ONNXRUNTIME = "1.32.0"
ONNXRUNTIME_LINUX = {
    "x86_64": ("x64", "bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503"),
    "aarch64": ("aarch64", "81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939"),
}

# Unused packages: no core path loads them (`tools/build-core/checks/bundled-core-check.py --trace` records the modules of every
# process across every command; rerun that check after every upgrade of pdf2zh_next or BabelDOC). By group:
# - pdf2zh_next's gradio web UI and the dependencies it and pandas, sklearn pull in: gradio gradio_client gradio_pdf
#   gradio_i18n langcodes language_data marisa_trie pandas pytz narwhals sklearn typer pydub
#   fastapi starlette sse_starlette uvicorn python_multipart multipart opentelemetry
# - websockets: comes with gradio_client; the openai package only loads it for its realtime connections
# - pdf2zh_next's other translators (the core always calls OpenAI-compatible through the review proxy): azure deepl ollama
#   xinference_client tencentcloud
# - Hugging Face Hub: tokenizers declares the dependency, but the Python core only calls Tokenizer.from_file, which runs without it
# - joblib: pdf2zh_next only loads it on Windows, inside try/except, to stop a PowerShell window popping up under pythonw.exe (the core runs
#   python.exe); PyObjCTest: PyObjC's test data; bin: the packages' commands, which the core never calls
PRUNE_PACKAGES = """gradio gradio_client gradio_pdf gradio_i18n langcodes language_data marisa_trie pandas pytz narwhals sklearn
typer pydub fastapi starlette sse_starlette uvicorn python_multipart multipart opentelemetry websockets
azure deepl ollama xinference_client tencentcloud huggingface_hub hf_xet fsspec joblib PyObjCTest bin""".split()
# BabelDOC only uses skimage.metrics.structural_similarity (rust_scan_service.py); scikit-image pulls in scipy, networkx, imageio,
# tifffile. Replaced by a trimmed copy in core-shims (tools/build-core/checks/test_ssim_shim.py compares it with the real one).
SKIMAGE_STACK = "skimage scipy scipy.libs networkx imageio tifffile lazy_loader".split()


def die(msg: str) -> None:
    sys.exit(f"Lỗi: {msg}")


def step(msg: str) -> None:
    print(f"== {msg}", flush=True)


def run(cmd: list, **kw) -> subprocess.CompletedProcess:
    return subprocess.run([str(c) for c in cmd], check=True, **kw)


def rm(*paths: Path) -> None:
    for p in paths:
        if p.is_dir() and not p.is_symlink():
            shutil.rmtree(p)
        elif p.exists() or p.is_symlink():
            p.unlink()


def portable_python() -> Path:
    """uv's CPython directory (not the python of the repo's .venv, which `uv python find` may return)."""
    target = {("Darwin", "arm64"): "macos-aarch64-none", ("Windows", "AMD64"): "windows-x86_64-none",
              ("Linux", "x86_64"): "linux-x86_64-gnu", ("Linux", "aarch64"): "linux-aarch64-gnu"}.get((platform.system(), platform.machine()))
    if target is None:
        die(f"chưa hỗ trợ dựng lõi trên {platform.system()} {platform.machine()} (chỉ macOS chip Apple, Windows x64 và Linux x86_64/arm64).")
    run(["uv", "python", "install", PYVER], stdout=subprocess.DEVNULL)
    base = Path(subprocess.run(["uv", "python", "dir"], check=True, capture_output=True, text=True).stdout.strip())
    pattern = re.compile(rf"cpython-{re.escape(PYVER)}\.(\d+)-{target}$")
    found = sorted((int(m.group(1)), p) for p in base.iterdir() if (m := pattern.match(p.name)))
    if not found:
        die(f"không thấy CPython {PYVER} của uv ({target}) trong {base}.")
    return found[-1][1]


class Layout:
    """Path inside the python/ directory following python-build-standalone's layout on each platform."""

    def __init__(self, py: Path) -> None:
        self.root = py
        if WINDOWS:
            self.exe, self.stdlib = py / "python.exe", py / "Lib"
        else:
            self.exe, self.stdlib = py / "bin" / "python3", py / "lib" / f"python{PYVER}"

    def extras(self) -> list[Path]:
        """Package installer, Tk UI, idle and command-line tools shipped with portable Python; the core uses none of them."""
        lib = self.stdlib
        common = [*lib.glob("site-packages/pip*"), *(lib / d for d in ("idlelib", "ensurepip", "tkinter", "turtledemo"))]
        py = self.root
        if WINDOWS:
            return [*common, py / "tcl", py / "include", py / "libs", py / "Scripts", *py.glob("DLLs/_tkinter*"), *py.glob("DLLs/tcl*.dll"),
                    *py.glob("DLLs/tk*.dll")]
        # Linux: the deprecated `crypt` module links libcrypt.so.1, which Arch and Fedora no longer install by default; nothing in the core imports it.
        return [*common, *lib.glob("lib-dynload/_tkinter*"),
                *(lib.glob("lib-dynload/_crypt*") if LINUX else []), *(py / "lib").glob("tcl9*"), *(py / "lib").glob("tk9*"),
                *(py / "lib").glob("thread*"), *(py / "lib").glob("itcl*"), *(py / "lib").glob("libtcl9*"), *(py / "lib").glob("libtk9*"),
                py / "lib" / "pkgconfig", py / "include", py / "share",
                *(py / "bin" / n for n in ("pip", "pip3", f"pip{PYVER}", "idle3", f"idle{PYVER}", "2to3", f"2to3-{PYVER}", "pydoc3", f"pydoc{PYVER}",
                                           "python3-config", f"python{PYVER}-config"))]


def single_python(layout: Layout) -> None:
    """One interpreter file instead of `python3.12` plus the symlinks `python` and `python3`: the packager copies a symlink as a
    full file, so the app would carry the same 10 MB executable three times."""
    if WINDOWS:
        return
    real = layout.exe.resolve()
    for name in ("python", "python3", f"python{PYVER}"):
        link = layout.exe.with_name(name)
        if link != real:
            rm(link)
    real.rename(layout.exe)


def linked_names(f: Path) -> set[str]:
    """File names of the shared libraries that the binary `f` links to, as its header lists them; empty when it is not a Mach-O or ELF file."""
    with open(f, "rb") as head:
        magic = head.read(4)
    if magic in (b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe"):  # Mach-O, one or several architectures
        lines = subprocess.run(["otool", "-L", f], capture_output=True, text=True, check=True).stdout.splitlines()
        found = {Path(line.split(" (")[0].strip()).name for line in lines if line.startswith("\t")}
        return found - ({f.name} if f.suffix == ".dylib" else set())  # a dylib also lists itself
    if magic == b"\x7fELF":
        out = subprocess.run(["objdump", "-p", f], capture_output=True, text=True, check=True).stdout
        return {Path(name).name for name in re.findall(r"^\s+NEEDED\s+(\S+)", out, re.MULTILINE)}  # some entries are paths ($ORIGIN/../lib/…)
    return set()


def drop_unlinked_libraries(layout: Layout, sp: Path) -> None:
    """Removes libpython and libonnxruntime when no binary links to them, and macOS debug symbols.

    onnxruntime's Python module has the runtime built in, and so has the interpreter of some builds of portable Python; other builds have a
    small executable that needs libpython. uv picks the build, so what the files say decides, not a list. bundled-core-check.py runs
    everything afterwards, in case one is loaded by name instead."""
    rm(*sp.rglob("*.dSYM"))
    if WINDOWS:  # the wheel's .pyd does not import onnxruntime.dll (read with lief, onnxruntime 1.32); python312.dll is needed
        rm(sp / "onnxruntime" / "capi" / "onnxruntime.dll")
        return
    libs = [*(layout.root / "lib").glob("libpython*"), *sp.glob("onnxruntime/capi/libonnxruntime.*")]
    ours = {lib.resolve() for lib in libs}
    files = [f for root in (layout.root, sp) for f in root.rglob("*") if f.is_file() and not f.is_symlink()]
    # libraries that only a removed one links to (libpython3.so needs libpython3.12.so.1.0) are not needed either
    linked = set().union(*(linked_names(f) for f in files if f.resolve() not in ours))
    used: set[Path] = set()
    while more := {lib.resolve() for lib in libs if lib.name in linked} - used:
        used |= more
        linked = linked.union(*(linked_names(f) for f in more))
    # Linux has version links (libpython3.12.so -> libpython3.12.so.1.0): they go or stay together with the file, decided before any is removed
    for lib in [lib for lib in libs if lib.resolve() not in used]:
        print(f"  bỏ {lib.name} ({lib.lstat().st_size >> 20} MB): không file nào liên kết tới")
        rm(lib)


def install_packages(layout: Layout, sp: Path) -> None:
    step("Cài thư viện theo uv.lock")
    req = CACHE / "requirements.txt"
    run(["uv", "export", "--frozen", "--package", "twinlex", "--no-dev", "--no-editable", "--no-emit-project", "--no-hashes", "-o", req], cwd=ROOT,
        stdout=subprocess.DEVNULL)
    # --link-mode copy: the strip and signing steps below modify files in place, which must not leak into uv's cache if the
    # builder set UV_LINK_MODE=hardlink
    common = ["uv", "pip", "install", "--python", layout.exe, "--target", sp, "--no-deps", "--link-mode", "copy", "-q"]
    run([*common, "-r", req])
    run([*common, CORE])


def prune(layout: Layout, sp: Path) -> None:
    step("Cắt gói không dùng")
    for pkg in PRUNE_PACKAGES:
        rm(sp / pkg, *sp.glob(f"{pkg}.cp*.so"), *sp.glob(f"{pkg}.cp*.pyd"))  # some packages are a single binary library file
    rm(*(d for d in sp.rglob("*") if d.is_dir() and d.name in ("tests", "test")))

    step("Cắt phần thừa")
    # The rapidocr wheel ships its models; the core downloads them when first needed instead (downloads.OCR_MODELS).
    rm(*sp.glob("rapidocr/models/*.onnx"))
    rm(*layout.extras())
    single_python(layout)
    drop_unlinked_libraries(layout, sp)
    # onnxruntime dev tools (model conversion, quantization), C sources only needed at compile time.
    rm(*(sp / "onnxruntime" / d for d in ("transformers", "tools", "quantization")))
    rm(*(f for f in sp.rglob("*") if f.suffix in (".c", ".h", ".pyx", ".pxd") and f.is_file()))
    rm(*(sp / d for d in SKIMAGE_STACK))
    shutil.copytree(HERE / "core-shims", sp, dirs_exist_ok=True)


def fetch_assets(layout: Layout, out: Path, sp: Path) -> None:
    """The BabelDOC fonts and tables the core carries. The models are downloaded too, but stay in the cache: bundled-core-check.py puts them
    where the core would have downloaded them."""
    stage = CACHE / "home"
    step(f"Font BabelDOC, và model để kiểm tra (tải một lần vào {stage})")
    stage.mkdir(parents=True, exist_ok=True)
    env = {**os.environ, "HOME": str(stage), "USERPROFILE": str(stage), "PYTHONPATH": str(sp)}
    run([layout.exe, "-c", "from twinlex import downloads\n"
                           "from twinlex.embed_model import package\n"
                           "from babeldoc.assets.assets import warmup\n"
                           "downloads.ensure(downloads.OCR_MODELS)\n"
                           "downloads.ensure(downloads.LAYOUT_MODEL)\n"
                           "downloads.ensure(package())\n"
                           "warmup()  # font, cmap, tiktoken vào ~/.cache/babeldoc\n"], env=env)
    babeldoc = out / "models" / "babeldoc"
    for name in ("fonts", "cmap", "tiktoken"):
        shutil.copytree(stage / ".cache" / "babeldoc" / name, babeldoc / name, ignore=shutil.ignore_patterns(".*"))
    # Only the fonts in BASE_FONTS: English families and one symbol font (twinlex/babeldoc_fonts.py explains why); the cache of
    # older builds may still hold more.
    keep = subprocess.run([str(layout.exe), "-c", "from twinlex.babeldoc_fonts import BASE_FONTS; print('\\n'.join(BASE_FONTS))"],
                          env=env, check=True, capture_output=True, text=True).stdout.split()
    for font in (babeldoc / "fonts").iterdir():
        if font.name not in keep:
            rm(font)
    have = sorted(f.name for f in (babeldoc / "fonts").iterdir())
    if have != sorted(keep):
        die(f"models/babeldoc/fonts không khớp BASE_FONTS: thiếu {sorted(set(keep) - set(have))}.")


def build_gateway(out: Path) -> None:
    """The model gateway at the place twinlex/gateway.py looks for it. Its build script picks the target of this machine (`baseline` on x64,
    for CPUs without AVX2) and writes the license texts beside it."""
    step("Cổng model")
    name = "twinlex-gateway.exe" if WINDOWS else "twinlex-gateway"
    run(["bun", ROOT / "packages" / "gateway" / "scripts" / "build.ts", "--outfile", out / "gateway" / name], cwd=ROOT)


def build_engine(out: Path) -> None:
    """The engine, compiled in the release profile of its Cargo.toml. On macOS for the oldest version the app runs on (`minimum-system-version`
    in apps/desktop/Cargo.toml), not for the one of this machine."""
    step("Lõi Rust")
    name = "twinlex.exe" if WINDOWS else "twinlex"
    features = ["--features", "onnxruntime-beside"] if LINUX else []
    built = subprocess.run(["cargo", "build", "--release", "--locked", *features, "--message-format=json-render-diagnostics"],
                           cwd=ROOT / "packages" / "engine", stdout=subprocess.PIPE, encoding="utf-8", check=True,
                           env={"MACOSX_DEPLOYMENT_TARGET": "15.0", **os.environ})
    messages = [json.loads(line) for line in built.stdout.splitlines()]
    executable = next((m["executable"] for m in messages if m.get("executable") and m["target"]["name"] == "twinlex"), None)
    if executable is None:
        die("cargo không cho biết nó đặt lệnh twinlex ở đâu.")
    (out / "bin").mkdir()
    shutil.copy2(executable, out / "bin" / name)
    if LINUX:
        fetch_onnxruntime(out / "bin" / "libonnxruntime.so")


def fetch_onnxruntime(target: Path) -> None:
    """The library the engine loads on Linux, under the name it looks for (packages/engine/src/onnx.rs)."""
    machine, sha256 = ONNXRUNTIME_LINUX[platform.machine()]
    name = f"onnxruntime-linux-{machine}-{ONNXRUNTIME}"
    archive = CACHE / f"{name}.tgz"
    if not archive.is_file():
        url = f"https://github.com/microsoft/onnxruntime/releases/download/v{ONNXRUNTIME}/{archive.name}"
        with urllib.request.urlopen(url, timeout=60) as response:
            archive.write_bytes(response.read())
    if hashlib.sha256(archive.read_bytes()).hexdigest() != sha256:
        rm(archive)
        die(f"{archive.name} không khớp mã SHA-256; chạy lại để tải lại.")
    with tarfile.open(archive) as tar:
        library = tar.extractfile(f"{name}/lib/libonnxruntime.so.{ONNXRUNTIME}")
        assert library is not None  # a file, not a folder
        target.write_bytes(library.read())
    target.chmod(0o755)


def write_launcher(out: Path) -> None:
    shutil.copy2(HERE / "core-launch.py", out / "launch.py")
    shutil.copy2(ROOT / ".env.example", out / ".env.example")  # the app takes the config template from here when there is no repo


def strip_and_sign(out: Path, layout: Layout) -> None:
    """macOS: local symbols take about 15% of the binary libraries. strip breaks the signature, and macOS kills a process right
    away when it loads a library with a broken signature (tried: import cv2 dies), so re-sign each file ad hoc, then verify; a file
    that cannot be signed fails the build."""
    step("Strip và ký lại thư viện nhị phân")
    exes = (layout.exe, out / "gateway" / "twinlex-gateway", out / "bin" / "twinlex")
    libs = [f for f in out.rglob("*") if f.is_file() and not f.is_symlink() and (f.suffix in (".so", ".dylib") or f in exes)]
    for lib in libs:
        subprocess.run(["strip", "-x", lib], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)  # some files have nothing to strip
        if subprocess.run(["codesign", "--force", "--sign", "-", lib], capture_output=True).returncode:
            die(f"không ký được {lib}.")
        if subprocess.run(["codesign", "--verify", lib], capture_output=True).returncode:
            die(f"chữ ký hỏng sau khi ký: {lib}.")


def strip_linux(out: Path) -> None:
    """Linux: drop local symbols of the binary libraries (`strip --strip-unneeded`); the python executable and libpython are left alone, and a file
    strip cannot handle is kept as it is. Never strip the gateway: an executable compiled by Bun loses its program. Cargo strips the engine."""
    step("Strip thư viện nhị phân")
    before = tree_mb(out)
    libs = [*(out / "site-packages").rglob("*.so*"), *(out / "bin").glob("*.so")]
    for lib in (f for f in libs if f.is_file() and not f.is_symlink()):
        subprocess.run(["strip", "--strip-unneeded", lib], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    print(f"  {before} MB -> {tree_mb(out)} MB")


def bundle_vc_runtime(out: Path, layout: Layout) -> None:
    """Windows: onnxruntime and opencv need the Visual C++ C++ libraries (msvcp140.dll...), which the wheels do not ship and a
    clean machine may not have installed. Copy the runtime DLL set from Visual Studio's Redist directory on the build machine next
    to python.exe (Microsoft allows shipping them with an app this way; Windows looks for an extension's dependent DLLs in
    python.exe's directory). Files the portable Python already has are kept. The engine needs the first few of them too, next to itself."""
    step("Thư viện Visual C++ cạnh python.exe và twinlex.exe")
    roots = [Path(os.environ.get(v, "")) / "Microsoft Visual Studio" for v in ("ProgramFiles", "ProgramFiles(x86)")]
    found = sorted((p for r in roots for p in r.glob("*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT") if p.is_dir()),
                   key=lambda p: [int(x) for x in re.findall(r"\d+", p.parent.parent.name)])
    if not found:
        die("không thấy thư mục VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT của Visual Studio (cài Visual Studio Build Tools).")
    for dll in found[-1].glob("*.dll"):
        if not (layout.root / dll.name).exists():
            shutil.copy2(dll, layout.root)
    for name in ("msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll"):
        shutil.copy2(found[-1] / name, out / "bin")
    print(f"  từ {found[-1]}")


def tree_mb(path: Path) -> int:
    return sum(f.lstat().st_size for f in path.rglob("*") if f.is_file() and not f.is_symlink()) >> 20


def main() -> None:
    if not shutil.which("uv"):
        die("không thấy uv. Cài từ https://docs.astral.sh/uv/.")
    if not shutil.which("bun"):
        die("không thấy Bun (phiên bản trong packages/gateway/.bun-version). Cài từ https://bun.com/.")
    if not shutil.which("cargo"):
        die("không thấy cargo. Cài Rust từ https://rustup.rs/.")
    out = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else CORE / "dist" / "core"
    if out == Path(out.anchor) or out in (ROOT, CORE, HERE):
        die(f"thư mục ra không hợp lệ: {out}")
    py_home = portable_python()
    step(f"Python di động {py_home.name}")

    step(f"Dựng lại {out}")
    rm(out)
    out.mkdir(parents=True)
    CACHE.mkdir(parents=True, exist_ok=True)
    shutil.copytree(py_home, out / "python", symlinks=True)
    layout = Layout(out / "python")
    sp = out / "site-packages"

    install_packages(layout, sp)
    prune(layout, sp)
    fetch_assets(layout, out, sp)
    # No bundled bytecode (about 160 MB, next to the .py files themselves): launch.py lets Python compile into the user's cache on the first
    # run (about 3 seconds slower, once). The model download step above wrote __pycache__ into this tree, so delete it after that step.
    step("Bỏ bytecode")
    rm(*(d for d in out.rglob("__pycache__") if d.is_dir()))
    build_gateway(out)
    build_engine(out)
    write_launcher(out)
    if sys.platform == "darwin":
        strip_and_sign(out, layout)
    if LINUX:
        strip_linux(out)
    if WINDOWS:
        bundle_vc_runtime(out, layout)

    step("Kích thước")
    for part in (out / "python", sp, out / "gateway", out / "bin", out / "models" / "babeldoc"):
        print(f"  {tree_mb(part):6d} MB  {part}")
    print(f"  {tree_mb(out):6d} MB  tổng")


if __name__ == "__main__":
    main()
