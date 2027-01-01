"""Test the embedding model download (`embed_model.py`) against a local HTTP server serving small stand-in files.

  uv run pytest -q packages/core/tests/test_embed_model.py

The real files are never downloaded here: the Release URL, the cache folder and the expected sizes and sha256 are pointed at the stand-ins.
Checks: download with byte progress, once; a corrupted file (same size) or a wrong-sized one is downloaded again; a server sending the wrong
bytes or a 404 gives a Vietnamese error naming the URL and the folder; cancel. How the transfer itself behaves (retries, partial files, two
processes at once) is tested in test_downloads.py.
The ONNX session itself is only exercised by tools/eval/book-retrieval.py with the real model.
"""

from __future__ import annotations

import collections
import hashlib
import http.server
import json
import os
import threading
import time
from pathlib import Path

import pytest

from twinlex import downloads, embed_model as em


class Server:
    """Serves files from a folder; counts GET requests per path; `delay` slows every 64 KiB block so downloads overlap."""

    def __init__(self, root: Path, delay: float = 0.0):
        self.root, self.delay = root, delay
        self.hits: collections.Counter[str] = collections.Counter()
        self.override: dict[str, bytes] = {}
        outer = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):  # noqa: N802 - http.server API
                name = self.path.rsplit("/", 1)[-1]
                outer.hits[name] += 1
                path = outer.root / name
                if name not in outer.override and not path.is_file():
                    self.send_error(404)
                    return
                body = outer.override.get(name) or path.read_bytes()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                for start in range(0, len(body), 1 << 16):
                    self.wfile.write(body[start : start + (1 << 16)])
                    if outer.delay:
                        time.sleep(outer.delay)

            def log_message(self, *args):
                pass

        self.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.httpd.server_address[1]}/release"
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self.thread.start()

    def close(self):
        self.httpd.shutdown()
        self.httpd.server_close()


def spec_of(path: Path) -> em.File:
    data = path.read_bytes()
    return em.File(path.name, len(data), f"sha256:{hashlib.sha256(data).hexdigest()}")


@pytest.fixture
def release(tmp_path, monkeypatch):
    """Two stand-in files on a local server, with embed_model pointed at them and at an empty cache."""
    root = tmp_path / "served"
    root.mkdir()
    (root / "model-int8.onnx").write_bytes(os.urandom(300_000))
    (root / "tokenizer.json").write_bytes(json.dumps({"vocab": list(range(20_000))}).encode())
    model, tok = spec_of(root / "model-int8.onnx"), spec_of(root / "tokenizer.json")
    server = Server(root)
    monkeypatch.setattr(em, "BASE_URL", server.url)
    monkeypatch.setattr(em, "CACHE_ROOT", tmp_path / "cache")
    monkeypatch.setattr(em, "MODEL", model)
    monkeypatch.setattr(em, "TOKENIZER", tok)
    monkeypatch.setattr(em, "FILES", (model, tok))
    monkeypatch.setattr("pooch.core.time.sleep", lambda s: None)  # the pause between two attempts
    yield server
    server.close()


def files_in(folder: Path) -> list[str]:
    return sorted(p.name for p in folder.iterdir() if p.name != ".lock")  # filelock removes it on some systems


def intact(path: Path, spec: em.File) -> bool:
    return f"sha256:{hashlib.sha256(path.read_bytes()).hexdigest()}" == spec.hash


def test_download_and_reuse(release):
    seen: list[tuple[int, int]] = []
    folder = em.ensure_files(lambda done, total: seen.append((done, total)))
    total = sum(f.size for f in em.FILES)
    assert seen and seen[-1] == (total, total) and all(a[0] <= b[0] for a, b in zip(seen, seen[1:]))
    assert files_in(folder) == ["model-int8.onnx", "tokenizer.json"]
    for spec in em.FILES:
        assert intact(folder / spec.name, spec)
    assert dict(release.hits) == {"model-int8.onnx": 1, "tokenizer.json": 1}
    assert em.ensure_files() == folder and sum(release.hits.values()) == 2


def test_corrupted_files_are_downloaded_again(release):
    folder = em.ensure_files()
    model = folder / em.MODEL.name
    data = bytearray(model.read_bytes())
    data[100] ^= 0xFF
    model.write_bytes(bytes(data))  # same size
    (folder / em.TOKENIZER.name).write_bytes(b"short")
    em.ensure_files()
    assert dict(release.hits) == {"model-int8.onnx": 2, "tokenizer.json": 2}
    assert intact(model, em.MODEL)


def test_wrong_bytes_and_missing_file(release):
    release.override[em.MODEL.name] = os.urandom(em.MODEL.size)
    with pytest.raises(em.EmbedModelError, match="không khớp mã kiểm tra"):
        em.ensure_files()
    folder = em.model_dir()
    assert files_in(folder) == []

    release.override[em.MODEL.name] = os.urandom(em.MODEL.size + 2 * downloads.CHUNK_BYTES)
    with pytest.raises(em.EmbedModelError, match="lớn hơn"):
        em.ensure_files()

    del release.override[em.MODEL.name]
    (release.root / em.MODEL.name).unlink()
    with pytest.raises(em.EmbedModelError) as err:
        em.ensure_files()
    assert f"{release.url}/{em.MODEL.name}" in str(err.value) and str(folder) in str(err.value)
    assert files_in(folder) == []


def test_cancel_leaves_no_partial_file(release):
    cancel = threading.Event()
    with pytest.raises(em.Cancelled):
        em.ensure_files(lambda done, total: cancel.set(), cancel)
    folder = em.model_dir()
    assert files_in(folder) == []
    assert em.ensure_files() == folder  # a later attempt completes


def test_release_constants():
    assert em.BASE_URL == "https://github.com/nguyenhoanrv/twinlex-pdf/releases/download/models-e5-small-v1"
    assert em.MODEL == em.File("model-int8.onnx", 118_101_091, "sha256:8da4c9ba0ad59f58e8566839425d7fd6339d31414d0ce5cba2d7d0afb75dd8b6")
    assert em.TOKENIZER.size == 17_082_730
    assert 1 <= em.default_threads() <= 4
