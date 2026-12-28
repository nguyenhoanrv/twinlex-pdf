"""Load BabelDOC's page layout model faster and with less memory.

- macOS: Core ML compiles the model every time it is loaded (about 5 s). The compiled model is kept in `CACHE_ROOT` (about 180 MB), so
  only the first translation on a machine waits for it.
- Elsewhere (CPU): BabelDOC reads the model into Python and hands onnxruntime a copy of the bytes; here onnxruntime opens the file
  itself (about 230 MB less at the peak). Its threads also sleep between two pages instead of spinning.
- The model is released once the last page has been read: the run then waits minutes for the LLM and does not need it.
- Its answer is the one thing changed: a box that holds a numbered list is cut by item (layout_split.py).

BabelDOC also measures the memory of all its processes ten times a second for one log line; once a second is enough.

`install()` is called from `twinlex/__init__.py`, see after_import.py.
"""

import ast
import logging
import shutil
from pathlib import Path

from .after_import import after_import
from .layout_split import split_result

LAYOUT_MODULE = "babeldoc.docvision.doclayout"
RUN_MODULE = "babeldoc.format.pdf.high_level"
# expanded at use: `import twinlex` must work where there is no home directory (Windows with an empty environment)
CACHE_ROOT = Path("~/.cache/twinlex/coreml")
MONITOR_INTERVAL_S = 1.0

log = logging.getLogger(__name__)


class _Session:
    """An onnxruntime session that can be released, and comes back if it is needed again."""

    def __init__(self, create):
        self._create = create
        self._session = create()

    def __getattr__(self, name):
        if self._session is None:
            self._session = self._create()
        return getattr(self._session, name)

    def release(self) -> None:
        self._session = None


def _cpu_session(module, owner):
    options = module.onnxruntime.SessionOptions()
    options.add_session_config_entry("session.intra_op.allow_spinning", "0")
    return module.onnxruntime.InferenceSession(str(owner.model_path), options, providers=["CPUExecutionProvider"])


def _coreml_session(module, owner):
    """A Core ML session whose compiled model is kept in `CACHE_ROOT`. Without a usable cache it is compiled for this run only."""
    import babeldoc
    from filelock import FileLock

    # BabelDOC fixes the input size of the model for Core ML
    model = owner._make_static_model(module.onnx.load(owner.model_path), owner._FIXED_IMGSZ).SerializeToString()

    def create(options: dict):
        return module.onnxruntime.InferenceSession(model, providers=[("CoreMLExecutionProvider", options), "CPUExecutionProvider"])

    # Core ML's own key does not depend on the weights: one folder per version of the packages that decide the model
    root = CACHE_ROOT.expanduser()
    cache = root / f"babeldoc-{babeldoc.__version__}-onnxruntime-{module.onnxruntime.__version__}"
    ready = cache / "ready"  # written last: without it the folder may hold half a model from a killed run
    try:
        root.mkdir(parents=True, exist_ok=True)
        with FileLock(root / ".lock"):
            if not ready.is_file():
                for old in root.glob("babeldoc-*"):  # this folder, and those of earlier versions
                    shutil.rmtree(old, ignore_errors=True)
                cache.mkdir()
            session = create({"ModelCacheDirectory": str(cache)})
            ready.touch()
        return session
    except Exception as e:  # noqa: BLE001 - a cache is never a reason to fail a translation
        log.warning("Core ML cache %s: %s: %s", cache, type(e).__name__, e)
        shutil.rmtree(cache, ignore_errors=True)
        return create({})


def _patch_layout(module) -> None:
    model_class = module.OnnxModel
    read_pages = model_class.handle_document

    def __init__(self, model_path):
        self.model_path = model_path
        self.lock = module.threading.Lock()
        coreml = module.os_name == "Darwin" and "CoreMLExecutionProvider" in module.onnxruntime.get_available_providers()
        self.model = _Session(lambda: _coreml_session(module, self) if coreml else _cpu_session(module, self))
        metadata = self.model.get_modelmeta().custom_metadata_map
        self._stride = ast.literal_eval(metadata["stride"])
        self._names = ast.literal_eval(metadata["names"])

    def handle_document(self, pages, mupdf_doc, *args, **kwargs):
        try:
            for page, result in read_pages(self, pages, mupdf_doc, *args, **kwargs):
                try:
                    split_result(result, mupdf_doc[page.page_number])
                except Exception as e:  # noqa: BLE001 - the page translates without it, lists only stay run together
                    log.warning("không tách được danh sách ở trang %d: %s", page.page_number + 1, e)
                yield page, result
        finally:
            self.model.release()

    model_class.__init__ = __init__
    model_class.handle_document = handle_document


def _patch_run(module) -> None:
    module.MemoryMonitor.__init__.__defaults__ = (MONITOR_INTERVAL_S,)


def install() -> None:
    after_import(LAYOUT_MODULE, _patch_layout)
    after_import(RUN_MODULE, _patch_run)
