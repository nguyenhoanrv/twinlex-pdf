"""Files the core downloads the first time they are needed: the layout model, the OCR models, the Japanese fonts and the search model.

None of them is hosted by this project except the search model, so every file is pinned: its size and hash are written here (or in
embed_model.py), the addresses name a fixed revision, and a file that does not match is thrown away. A second address is tried when the
first one fails. Each package can also be put into its folder by hand; the error message says which files, from where and where to.

`pooch` does the transfer (temporary file, hash check, retries with a pause). What it does not do is here: one `FileLock` per folder, so
two processes never download the same file at once; cancelling; one progress figure over several files; the fallback address. A broken
transfer starts that file again, it is not resumed.

BabelDOC and RapidOCR look for these files in the same folders and check the same hashes, so they find them and download nothing.
"""

from __future__ import annotations

import os
import shutil
import tempfile
import threading
import zipfile
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any, cast

from filelock import FileLock

CONNECT_TIMEOUT = 30.0
READ_TIMEOUT = 30.0
RETRIES = 2  # per address, after the first attempt
CHUNK_BYTES = 1 << 18
TEMP_PREFIX = ".download-"
MB = 1_000_000

ByteProgress = Callable[[int, int], None]  # (bytes downloaded so far, bytes to download in total)


class DownloadError(RuntimeError):
    """The files cannot be had from any address; the message is meant for the user."""

    code = "asset_download"


class Cancelled(Exception):
    """The caller set its cancel event; the work stopped without leaving partial files."""


class _TooLarge(Exception):
    pass


@dataclass(frozen=True)
class File:
    name: str
    size: int
    hash: str  # "sha256:..." or "sha3_256:...", the algorithm of the library that reads the file


@dataclass(frozen=True)
class Mirror:
    """One address per file name."""

    urls: Mapping[str, str]


@dataclass(frozen=True)
class Archive:
    """A zip file (a wheel) that holds the files; `members` gives the path of each one inside it."""

    url: str
    size: int
    hash: str
    members: Mapping[str, str]


@dataclass(frozen=True)
class Package:
    what: str  # named to the user: "phần nhận diện bố cục"
    folder: Callable[[], Path]
    files: tuple[File, ...]
    sources: tuple[Mirror | Archive, ...]


def mirror(base: str, files: Sequence[File]) -> Mirror:
    return Mirror({f.name: f"{base}/{f.name}" for f in files})


def megabytes(files: Sequence[File]) -> int:
    return round(sum(f.size for f in files) / MB)


def _babeldoc(name: str) -> Callable[[], Path]:
    return lambda: Path.home() / ".cache" / "babeldoc" / name  # BabelDOC's own location, which cannot be changed


_LAYOUT_FILES = (
    File(
        "doclayout_yolo_docstructbench_imgsz1024.onnx",
        75_324_598,
        "sha3_256:60be061226930524958b5465c8c04af3d7c03bcb0beb66454f5da9f792e3cf2a",
    ),
)
LAYOUT_MODEL = Package(
    "phần nhận diện bố cục",
    _babeldoc("models"),
    _LAYOUT_FILES,
    (
        mirror(
            "https://huggingface.co/wybxc/DocLayout-YOLO-DocStructBench-onnx/resolve/ee7c3d744e5c47c58e267044ac825f95abe69653",
            _LAYOUT_FILES,
        ),
        mirror(
            "https://www.modelscope.cn/models/AI-ModelScope/DocLayout-YOLO-DocStructBench-onnx/resolve/6e1e0e0740d37cebdf76fee93e473119a2f1ac7e",
            _LAYOUT_FILES,
        ),
    ),
)

_DET = File("PP-OCRv6_det_small.onnx", 9_929_594, "sha256:090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f")
_REC = File("PP-OCRv6_rec_small.onnx", 21_234_383, "sha256:6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884")
_RAPIDOCR = "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6"
# The files of the same name in PaddlePaddle's repositories on Hugging Face are different files.
OCR_MODELS = Package(
    "phần đọc chữ trong ảnh",
    lambda: Path.home() / ".cache" / "twinlex" / "rapidocr",
    (_DET, _REC),
    (
        Archive(  # the wheel of the very version this project uses, which ships both files (address and hash as in uv.lock)
            "https://files.pythonhosted.org/packages/59/07/203065283bba0c5e9c10af3602dc25ab3e59ee54dc2d1d22c8faeabf5ed8/rapidocr-3.10.0-py3-none-any.whl",
            27_288_134,
            "sha256:2fc34e26cd0f48514804a94f8832283039c7334076bff60768b1fed9ad068050",
            {f.name: f"rapidocr/models/{f.name}" for f in (_DET, _REC)},
        ),
        Mirror({_DET.name: f"{_RAPIDOCR}/det/{_DET.name}", _REC.name: f"{_RAPIDOCR}/rec/{_REC.name}"}),
    ),
)

_JAPANESE_FILES = (
    File("SourceHanSansJP-Regular.ttf", 5_723_960, "sha3_256:722cfbdcc0fd83fe07a3d1b10e9e64343c924a351d02cfe8dbb6ec4c6bc38230"),
    File("SourceHanSansJP-Bold.ttf", 5_603_068, "sha3_256:fb05bd84d62e8064117ee357ab6a4481e1cde931e8e984c0553c8c4b09dc3938"),
    File("GoNotoKurrent-Bold.ttf", 15_303_772, "sha3_256:000b37f592477945b27b7702dcad39f73e23e140e66ddff9847eb34f32389566"),
)
JAPANESE_FONTS = Package(
    "font tiếng Nhật",
    _babeldoc("fonts"),
    _JAPANESE_FILES,
    (
        mirror(
            "https://raw.githubusercontent.com/funstory-ai/BabelDOC-Assets/1eeeec2a63b05fe6fe7a1f45f0955a8fa98793c4/fonts", _JAPANESE_FILES
        ),
        mirror(
            "https://huggingface.co/datasets/awwaawwa/BabelDOC-Assets/resolve/5f1a97ad776b502f1d967bfd9cc88860761e34fd/fonts",
            _JAPANESE_FILES,
        ),
    ),
)


def _valid(path: Path, file: File) -> bool:
    import pooch

    try:
        if path.stat().st_size != file.size:
            return False
    except OSError:
        return False
    algorithm, digest = file.hash.split(":")
    return pooch.file_hash(str(path), alg=algorithm) == digest


def missing(package: Package) -> list[File]:
    """The files of `package` that are not in its folder, or are there with the wrong content."""
    folder = package.folder()
    return [f for f in package.files if not _valid(folder / f.name, f)]


class _Meter:
    """The progress object pooch calls for each chunk of one transfer. `share` is what the whole transfer counts for in `package` bytes."""

    def __init__(self, size: int, base: int, share: int, total: int, report: ByteProgress | None, cancel: threading.Event | None):  # noqa: PLR0913
        self.size, self.base, self.share, self.goal = size, base, share, total
        self.report, self.cancel = report, cancel
        self.total = 0  # pooch writes the Content-Length here; the size is known, so it is not used
        self.got = 0

    def update(self, n: int) -> None:
        if self.cancel is not None and self.cancel.is_set():
            raise Cancelled()
        self.got += n
        if self.got > self.size + CHUNK_BYTES:  # pooch counts whole chunks, the last one is usually shorter
            raise _TooLarge()
        if self.report is not None:
            self.report(self.base + round(self.share * min(self.got / self.size, 1.0)), self.goal)

    def reset(self) -> None:
        self.got = 0

    def close(self) -> None:
        pass


def _fetch(url: str, name: str, hash_: str, folder: Path, meter: _Meter) -> Path:
    import pooch

    def download(address, output_file, owner) -> None:
        meter.reset()  # a retry starts from zero
        # pooch annotates `progressbar` as bool but documents an object with these methods
        transfer = pooch.HTTPDownloader(progressbar=cast(Any, meter), chunk_size=CHUNK_BYTES, timeout=(CONNECT_TIMEOUT, READ_TIMEOUT))
        transfer(address, output_file, owner)

    pooch.get_logger().setLevel("WARNING")  # the caller says what is downloaded
    store = pooch.create(path=folder, base_url="", registry={name: hash_}, urls={name: url}, retry_if_failed=RETRIES)
    return Path(store.fetch(name, downloader=cast(Any, download)))


def _from_source(
    source: Mirror | Archive, wanted: list[File], temp: Path, report: ByteProgress | None, cancel: threading.Event | None
) -> None:
    """Puts `wanted` into `temp`, checked."""
    total = sum(f.size for f in wanted)
    if isinstance(source, Archive):
        packed = _fetch(source.url, "archive.zip", source.hash, temp, _Meter(source.size, 0, total, total, report, cancel))
        with zipfile.ZipFile(packed) as z:
            for f in wanted:
                with z.open(source.members[f.name]) as src, open(temp / f.name, "wb") as dst:
                    shutil.copyfileobj(src, dst)
                if not _valid(temp / f.name, f):
                    raise ValueError(f"{f.name}: wrong content in the archive")
        return
    done = 0
    for f in wanted:
        _fetch(source.urls[f.name], f.name, f.hash, temp, _Meter(f.size, done, f.size, total, report, cancel))
        done += f.size


def _reason(error: Exception, source: Mirror | Archive) -> str:
    where = (source.url if isinstance(source, Archive) else next(iter(source.urls.values()))).split("/")[2]
    if isinstance(error, _TooLarge):
        return f"{where}: file lớn hơn kích thước đã ghi trong lõi"
    if isinstance(error, OSError):  # requests' errors, some of which are ValueError too
        return f"{where}: {type(error).__name__}: {error}"
    return f"{where}: file tải về không khớp mã kiểm tra đã ghi trong lõi"


def _failure(package: Package, wanted: list[File], reasons: list[str]) -> DownloadError:
    plain = [s for s in package.sources if isinstance(s, Mirror)]
    by_hand = "\n".join(f"  {plain[0].urls[f.name]}" for f in wanted) if plain else ""
    return DownloadError(
        f"chưa tải được {package.what} ({megabytes(wanted)} MB): {'; '.join(reasons)}. Kiểm tra mạng rồi thử lại"
        + (f", hoặc tải tay các file sau rồi đặt vào {package.folder()}:\n{by_hand}" if by_hand else "")
    )


def ensure(package: Package, progress: ByteProgress | None = None, cancel: threading.Event | None = None) -> Path:
    """The folder of `package` with every file in it and checked; downloads the missing or broken ones first.

    `progress` is called only when something is downloaded, with figures that never go back. Raises DownloadError when no address works,
    Cancelled, or OSError for a disk problem. Whatever happens, no partial file is left behind."""
    folder = package.folder()
    if not missing(package):
        return folder
    from requests.exceptions import RequestException

    high = 0

    def report(done: int, total: int) -> None:
        nonlocal high
        if progress is not None and done >= high:
            high = done
            progress(done, total)

    folder.mkdir(parents=True, exist_ok=True)
    with FileLock(folder / ".lock"):
        for stale in folder.glob(f"{TEMP_PREFIX}*"):  # left by a process killed midway; the lock means nobody is using it now
            shutil.rmtree(stale, ignore_errors=True)
        wanted = missing(package)  # another process may have downloaded them while this one waited
        reasons: list[str] = []
        for source in package.sources if wanted else ():
            with tempfile.TemporaryDirectory(prefix=TEMP_PREFIX, dir=folder) as temp:
                try:
                    _from_source(source, wanted, Path(temp), report, cancel)
                except (RequestException, _TooLarge, ValueError, KeyError, zipfile.BadZipFile) as e:
                    reasons.append(_reason(e, source))
                    continue
                for f in wanted:
                    os.replace(Path(temp) / f.name, folder / f.name)
                return folder
        if wanted:
            raise _failure(package, wanted, reasons)
    return folder
