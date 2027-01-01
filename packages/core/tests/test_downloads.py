"""Downloads of the files the app does not carry (twinlex/downloads.py), against a local HTTP server.

  uv run pytest -q packages/core/tests/test_downloads.py

The real addresses are only checked for their shape here; .github/workflows/check-downloads.yml asks them for the sizes every week.
"""

import hashlib
import io
import os
import subprocess
import sys
import threading
import time
import zipfile
from pathlib import Path

import pytest
from werkzeug import Response

from twinlex import downloads
from twinlex.downloads import Archive, File, Mirror, Package

BODIES = {"a.onnx": os.urandom(900_000), "b.onnx": os.urandom(300_000)}


def spec(name: str, algorithm: str = "sha256") -> File:
    return File(name, len(BODIES[name]), f"{algorithm}:{hashlib.new(algorithm, BODIES[name]).hexdigest()}")


FILES = (spec("a.onnx"), spec("b.onnx", "sha3_256"))
TOTAL = sum(f.size for f in FILES)


@pytest.fixture(autouse=True)
def fast(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr("pooch.core.time.sleep", lambda s: None)  # the pause between two attempts
    monkeypatch.setattr(downloads, "CHUNK_BYTES", 1 << 15)
    monkeypatch.setattr(downloads, "READ_TIMEOUT", 3.0)


@pytest.fixture
def folder(tmp_path: Path) -> Path:
    return tmp_path / "Tài liệu của tôi" / "models"  # a user name with Vietnamese letters


@pytest.fixture
def package(httpserver, folder: Path) -> Package:
    return Package(
        "model thử",
        lambda: folder,
        FILES,
        (downloads.mirror(httpserver.url_for("/one"), FILES), downloads.mirror(httpserver.url_for("/two"), FILES)),
    )


def serve(httpserver, base: str, bodies: dict[str, bytes] = BODIES) -> None:
    for name, body in bodies.items():
        httpserver.expect_request(f"{base}/{name}").respond_with_data(body, content_type="application/octet-stream")


def paths(httpserver) -> list[str]:
    return [request.path for request, _ in httpserver.log]


def assert_complete(folder: Path) -> None:
    assert {p.name: p.read_bytes() for p in folder.iterdir() if p.name != ".lock"} == BODIES


def assert_empty(folder: Path) -> None:
    assert [p.name for p in folder.iterdir() if p.name != ".lock"] == []


def test_downloads_once_with_progress_that_never_goes_back(httpserver, package: Package, folder: Path) -> None:
    serve(httpserver, "/one")
    seen: list[tuple[int, int]] = []
    assert downloads.ensure(package, lambda done, total: seen.append((done, total))) == folder
    assert_complete(folder)
    assert seen == sorted(seen) and seen[-1] == (TOTAL, TOTAL)
    downloads.ensure(package, lambda *_: pytest.fail("nothing is left to download"))
    assert paths(httpserver) == ["/one/a.onnx", "/one/b.onnx"]


def test_only_the_broken_file_is_downloaded_again(httpserver, package: Package, folder: Path) -> None:
    serve(httpserver, "/one")
    downloads.ensure(package)
    broken = bytearray(BODIES["b.onnx"])
    broken[100] ^= 0xFF
    (folder / "b.onnx").write_bytes(broken)  # same size
    downloads.ensure(package)
    assert_complete(folder)
    assert paths(httpserver).count("/one/a.onnx") == 1 and paths(httpserver).count("/one/b.onnx") == 2


@pytest.mark.parametrize("bad", [os.urandom(900_000), BODIES["a.onnx"][:1000], BODIES["a.onnx"] + os.urandom(400_000), b""])
def test_wrong_content_is_refused_and_the_second_address_used(httpserver, package: Package, folder: Path, bad: bytes) -> None:
    serve(httpserver, "/one", {"a.onnx": bad})
    serve(httpserver, "/two")
    seen: list[int] = []
    downloads.ensure(package, lambda done, total: seen.append(done))
    assert_complete(folder)
    assert seen == sorted(seen)


def test_server_error_then_success(httpserver, package: Package, folder: Path) -> None:
    httpserver.expect_ordered_request("/one/a.onnx").respond_with_data("busy", status=503)
    for name in BODIES:
        httpserver.expect_ordered_request(f"/one/{name}").respond_with_data(BODIES[name])
    downloads.ensure(package)
    assert_complete(folder)
    assert paths(httpserver) == ["/one/a.onnx", "/one/a.onnx", "/one/b.onnx"]


def test_connection_cut_midway(httpserver, package: Package, folder: Path) -> None:
    def cut(_request) -> Response:
        return Response(BODIES["a.onnx"][:500_000], headers={"Content-Length": str(len(BODIES["a.onnx"]))})

    httpserver.expect_request("/one/a.onnx").respond_with_handler(cut)
    serve(httpserver, "/two")
    downloads.ensure(package)
    assert_complete(folder)


def test_no_address_answers(package: Package, folder: Path, httpserver) -> None:
    httpserver.stop()
    try:
        with pytest.raises(downloads.DownloadError) as err:
            downloads.ensure(package)
    finally:
        httpserver.start()
    assert err.value.code == "asset_download"
    message = str(err.value)
    assert str(folder) in message and "/one/a.onnx" in message and "/one/b.onnx" in message  # what to download by hand, and where to
    assert_empty(folder)


@pytest.mark.parametrize("error", [None, KeyboardInterrupt])
def test_cancel_leaves_nothing_behind(httpserver, package: Package, folder: Path, error) -> None:
    serve(httpserver, "/one")
    cancel = threading.Event()

    def stop(done: int, total: int) -> None:
        if error:
            raise error
        cancel.set()

    with pytest.raises(error or downloads.Cancelled):
        downloads.ensure(package, stop, cancel)
    assert_empty(folder)
    downloads.ensure(package)
    assert_complete(folder)


def test_remains_of_a_killed_process_are_removed(httpserver, package: Package, folder: Path) -> None:
    serve(httpserver, "/one")
    stale = folder / f"{downloads.TEMP_PREFIX}dead"
    stale.mkdir(parents=True)
    (stale / "tmpabc").write_bytes(b"x")
    downloads.ensure(package)
    assert_complete(folder)


def test_archive(httpserver, folder: Path) -> None:
    packed = io.BytesIO()
    with zipfile.ZipFile(packed, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("lib/code.py", "x")
        for name, body in BODIES.items():
            z.writestr(f"lib/models/{name}", body)
    data = packed.getvalue()
    httpserver.expect_request("/lib.whl").respond_with_data(data)
    source = Archive(
        httpserver.url_for("/lib.whl"), len(data), f"sha256:{hashlib.sha256(data).hexdigest()}", {n: f"lib/models/{n}" for n in BODIES}
    )
    seen: list[tuple[int, int]] = []
    downloads.ensure(Package("model thử", lambda: folder, FILES, (source,)), lambda done, total: seen.append((done, total)))
    assert_complete(folder)
    assert seen[-1] == (TOTAL, TOTAL)


@pytest.mark.skipif(sys.platform == "win32" or not hasattr(os, "geteuid") or os.geteuid() == 0, reason="needs a folder that refuses writes")
def test_disk_that_cannot_be_written_is_not_a_network_problem(httpserver, package: Package, folder: Path) -> None:
    from twinlex.file_errors import code_of

    folder.mkdir(parents=True)
    folder.chmod(0o500)
    try:
        with pytest.raises(OSError) as err:
            downloads.ensure(package)
    finally:
        folder.chmod(0o700)
    assert code_of(err.value) == "file_access"
    assert paths(httpserver) == []


WORKER = """
import sys
from pathlib import Path
from twinlex import downloads
from twinlex.downloads import File, Package
folder, base = Path(sys.argv[1]), sys.argv[2]
files = tuple(File(n, int(s), h) for n, s, h in (a.split("|") for a in sys.argv[3:]))
downloads.ensure(Package("x", lambda: folder, files, (downloads.mirror(base, files),)))
"""


def test_two_processes_download_once(httpserver, folder: Path) -> None:
    def slow(request) -> Response:
        time.sleep(1.0)
        return Response(BODIES[request.path.rsplit("/", 1)[-1]])

    for name in BODIES:
        httpserver.expect_request(f"/one/{name}").respond_with_handler(slow)
    args = [sys.executable, "-c", WORKER, str(folder), httpserver.url_for("/one"), *(f"{f.name}|{f.size}|{f.hash}" for f in FILES)]
    procs = [subprocess.Popen(args, stderr=subprocess.PIPE, text=True) for _ in range(2)]
    errors = [p.communicate(timeout=60)[1] for p in procs]
    assert [p.returncode for p in procs] == [0, 0], errors
    assert_complete(folder)
    assert sorted(paths(httpserver)) == ["/one/a.onnx", "/one/b.onnx"]


def test_hashes_are_those_of_the_libraries_that_read_the_files() -> None:
    """After an upgrade of BabelDOC or RapidOCR a stale hash here would make the library download its own file in the middle of a run."""
    import importlib.util

    import yaml
    from babeldoc.assets import embedding_assets_metadata as babeldoc

    assert downloads.LAYOUT_MODEL.files[0].hash == f"sha3_256:{babeldoc.DOCLAYOUT_YOLO_DOCSTRUCTBENCH_IMGSZ1024ONNX_SHA3_256}"
    spec = importlib.util.find_spec("rapidocr")
    assert spec and spec.origin
    config = yaml.safe_load((Path(spec.origin).parent / "default_models.yaml").read_text(encoding="utf-8"))
    models = config["onnxruntime"]["PP-OCRv6"]
    for file, kind in zip(downloads.OCR_MODELS.files, ("det", "rec"), strict=True):
        entry = models[kind][f"multi_PP-OCRv6_{kind}_small"]
        assert entry["model_dir"].endswith(f"/{file.name}") and file.hash == f"sha256:{entry['SHA256']}"


def test_ocr_archive_is_the_locked_wheel() -> None:
    from support.paths import REPO

    archive = downloads.OCR_MODELS.sources[0]
    assert isinstance(archive, Archive)
    assert f'url = "{archive.url}", hash = "{archive.hash}", size = {archive.size}' in (REPO / "uv.lock").read_text(encoding="utf-8")


@pytest.mark.parametrize("package", [downloads.LAYOUT_MODEL, downloads.OCR_MODELS, downloads.JAPANESE_FONTS], ids=lambda p: p.what)
def test_every_package_has_a_second_address(package: Package) -> None:
    hosts = {(s.url if isinstance(s, Archive) else next(iter(s.urls.values()))).split("/")[2] for s in package.sources}
    assert len(hosts) == len(package.sources) >= 2
    for source in package.sources:
        if isinstance(source, Mirror):
            assert set(source.urls) == {f.name for f in package.files}
            assert not any("/main/" in u or "/master/" in u for u in source.urls.values())  # a branch can change under us
