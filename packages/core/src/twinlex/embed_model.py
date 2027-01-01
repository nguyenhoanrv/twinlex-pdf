"""Embedding model for whole-book search: first-use download, integrity check and the ONNX session.

The model is a dynamic int8 quantization of intfloat/multilingual-e5-small (MIT, made by tools/eval/quantize-embedding-model.py), served
with its `tokenizer.json` from a Release of this repository. It is not bundled in the app: the first whole-book question downloads it
(about 135 MB) into ~/.cache/twinlex/embed/<release tag>/. Each file has its size and sha256 written here; a file that does not match is
deleted and downloaded again. Without network the user can put both files into that folder by hand.

The download itself (hash check, lock, cancelling) is `downloads.ensure`.
"""

from __future__ import annotations

import os
import threading
from pathlib import Path

import numpy as np

from . import downloads
from .downloads import ByteProgress, Cancelled, File, Package

__all__ = ["Cancelled", "EmbedModelError", "E5Embedder", "ensure_files", "load_embedder"]

RELEASE_TAG = "models-e5-small-v1"
BASE_URL = f"https://github.com/nguyenhoanrv/twinlex-pdf/releases/download/{RELEASE_TAG}"
CACHE_ROOT = Path("~/.cache/twinlex/embed").expanduser()
MODEL_ID = "e5-small-int8"  # changes whenever the vectors change: index folders and their metadata carry it
MAX_TOKENS = 512

MODEL = File("model-int8.onnx", 118_101_091, "sha256:8da4c9ba0ad59f58e8566839425d7fd6339d31414d0ce5cba2d7d0afb75dd8b6")
TOKENIZER = File("tokenizer.json", 17_082_730, "sha256:0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39")
FILES = (MODEL, TOKENIZER)


class EmbedModelError(RuntimeError):
    """The model cannot be made available; the message is meant for the user."""


def model_dir() -> Path:
    return CACHE_ROOT / RELEASE_TAG


def default_threads() -> int:
    """ONNX threads: at most 4 and half the cores, so indexing a book does not take the whole machine."""
    return max(1, min(4, (os.cpu_count() or 2) // 2))


def package() -> Package:
    return Package("model tìm kiếm", model_dir, FILES, (downloads.mirror(BASE_URL, FILES),))


def ensure_files(progress: ByteProgress | None = None, cancel: threading.Event | None = None) -> Path:
    """The folder holding checked copies of the model files, downloading the missing or broken ones first.

    Raises EmbedModelError (network, disk, wrong file) or Cancelled. A cancelled or failed download leaves no partial file."""
    try:
        return downloads.ensure(package(), progress, cancel)
    except downloads.DownloadError as e:
        raise EmbedModelError(str(e)) from e
    except OSError as e:
        raise EmbedModelError(f"không ghi được model tìm kiếm vào {model_dir()}: {e}") from e


class E5Embedder:
    """multilingual-e5-small through onnxruntime: mean pooling over the attention mask, L2-normalized float32 vectors. Inputs get the
    model's `query: ` / `passage: ` prefix. `InferenceSession.run` and `Tokenizer.encode_batch` are safe to call from several threads."""

    model_id = MODEL_ID

    def __init__(self, folder: Path, threads: int | None = None):
        import onnxruntime as ort
        from tokenizers import Tokenizer

        options = ort.SessionOptions()
        options.intra_op_num_threads = threads or default_threads()
        try:
            self.session = ort.InferenceSession(str(folder / MODEL.name), options, providers=["CPUExecutionProvider"])
            self.tokenizer = Tokenizer.from_file(str(folder / TOKENIZER.name))
        except Exception as e:  # onnxruntime and tokenizers raise their own exception types for unreadable files
            raise EmbedModelError(f"không nạp được model tìm kiếm trong {folder}: {e}") from e
        self.tokenizer.enable_truncation(MAX_TOKENS)
        self.tokenizer.enable_padding()
        self.inputs = {i.name for i in self.session.get_inputs()}

    def embed(self, texts: list[str], kind: str) -> np.ndarray:
        """One normalized vector per text; `kind` is "query" or "passage"."""
        if kind not in ("query", "passage"):
            raise ValueError(f"kind must be query or passage, not {kind!r}")
        encoded = self.tokenizer.encode_batch([f"{kind}: {t}" for t in texts])
        ids = np.array([e.ids for e in encoded], dtype=np.int64)
        mask = np.array([e.attention_mask for e in encoded], dtype=np.int64)
        feed = {"input_ids": ids, "attention_mask": mask}
        if "token_type_ids" in self.inputs:
            feed["token_type_ids"] = np.zeros_like(ids)
        hidden = np.asarray(self.session.run(None, feed)[0], dtype=np.float32)
        weights = mask[:, :, None].astype(np.float32)
        pooled = (hidden * weights).sum(1) / np.maximum(weights.sum(1), 1.0)
        return pooled / np.maximum(np.linalg.norm(pooled, axis=1, keepdims=True), 1e-12)


def load_embedder(progress: ByteProgress | None = None, cancel: threading.Event | None = None) -> E5Embedder:
    """Download the model when needed (size and hash are checked on every load), then open the ONNX session."""
    folder = ensure_files(progress, cancel)
    if cancel is not None and cancel.is_set():
        raise Cancelled()
    return E5Embedder(folder)
