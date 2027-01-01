"""Ask every address of the files the core downloads (packages/core/src/twinlex/downloads.py, embed_model.py) whether it still serves them.

  uv run python tools/check-downloads.py            # sizes only, a few seconds
  uv run python tools/check-downloads.py --full     # download each package from each address and check the hashes (about 600 MB)

Exits 1 when an address fails. .github/workflows/check-downloads.yml runs the first form every week.
"""

import argparse
import dataclasses
import sys
import tempfile
import time
from pathlib import Path

import requests

from twinlex import downloads, embed_model
from twinlex.downloads import Archive, Mirror, Package

PACKAGES = (downloads.LAYOUT_MODEL, downloads.OCR_MODELS, downloads.JAPANESE_FONTS, embed_model.package())
ATTEMPTS = 3


def served_size(url: str) -> int:
    """Size of the file, asking for its first byte only (some of these hosts answer HEAD without a length)."""
    for attempt in range(ATTEMPTS):
        try:
            with requests.get(url, headers={"Range": "bytes=0-0", "Accept-Encoding": "identity"}, stream=True, timeout=30) as r:
                r.raise_for_status()
                whole = r.headers.get("Content-Range", "").rpartition("/")[2]
                return int(whole or r.headers["Content-Length"])
        except requests.RequestException:
            if attempt == ATTEMPTS - 1:
                raise
            time.sleep(5 * (attempt + 1))
    raise AssertionError("unreachable")


def expected(package: Package, source: Mirror | Archive) -> dict[str, int]:
    if isinstance(source, Archive):
        return {source.url: source.size}
    return {source.urls[f.name]: f.size for f in package.files}


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--full", action="store_true", help="tải trọn từng gói từ từng nguồn và kiểm mã")
    args = ap.parse_args()
    failed = 0
    for package in PACKAGES:
        for source in package.sources:
            for url, size in expected(package, source).items():
                try:
                    got = served_size(url)
                    problem = "" if got == size else f"size {got}, expected {size}"
                except (requests.RequestException, KeyError, ValueError) as e:
                    problem = f"{type(e).__name__}: {e}"
                failed += bool(problem)
                print(f"{'FAIL' if problem else 'ok  '} {url} {problem}", flush=True)
            if args.full:
                started = time.monotonic()
                with tempfile.TemporaryDirectory() as folder:
                    alone = dataclasses.replace(package, folder=lambda: Path(folder), sources=(source,))  # noqa: B023 - used right here
                    try:
                        downloads.ensure(alone)
                        print(f"ok   {package.what}: hashes match ({time.monotonic() - started:.0f}s)", flush=True)
                    except downloads.DownloadError as e:
                        failed += 1
                        print(f"FAIL {e}", flush=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
