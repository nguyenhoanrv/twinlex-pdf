"""`babeldoc_layout`: the layout model gives the same answers, is released after the last page, and a broken cache never stops a run."""

import subprocess
import sys
from types import SimpleNamespace

import pytest

from twinlex import babeldoc_layout


def test_released_session_comes_back_when_needed():
    made = []

    def create():
        made.append(SimpleNamespace(run=lambda: len(made)))
        return made[-1]

    session = babeldoc_layout._Session(create)
    assert session.run() == 1 and session.run() == 1
    session.release()
    assert len(made) == 1
    assert session.run() == 2


class FakeOnnxRuntime:
    """Records the Core ML options of every session; fails when a cache folder is asked for and `broken` is set."""

    __version__ = "9.9"

    def __init__(self, broken: bool = False):
        self.broken = broken
        self.options: list[dict] = []

    def InferenceSession(self, model, providers):  # noqa: N802 - onnxruntime's name
        options = providers[0][1]
        self.options.append(options)
        if self.broken and options:
            raise RuntimeError("bad cache")
        return SimpleNamespace(options=options)


@pytest.fixture
def owner():
    model = SimpleNamespace(SerializeToString=lambda: b"model")
    return SimpleNamespace(model_path="m.onnx", _FIXED_IMGSZ=1024, _make_static_model=lambda *_: model)


def load(runtime, owner):
    module = SimpleNamespace(onnxruntime=runtime, onnx=SimpleNamespace(load=lambda path: path))
    return babeldoc_layout._coreml_session(module, owner)


def test_compiled_model_is_kept_and_half_written_ones_are_dropped(tmp_path, monkeypatch, owner):
    monkeypatch.setattr(babeldoc_layout, "CACHE_ROOT", tmp_path)
    earlier = tmp_path / "babeldoc-0.1-onnxruntime-1.0"
    earlier.mkdir()
    runtime = FakeOnnxRuntime()
    folder = load(runtime, owner).options["ModelCacheDirectory"]
    [cache] = tmp_path.glob("babeldoc-*")
    assert folder == str(cache) and not earlier.exists() and (cache / "ready").is_file()

    (cache / "compiled").touch()
    load(runtime, owner)
    assert (cache / "compiled").is_file()  # used again

    (cache / "ready").unlink()  # as a killed run leaves it
    load(runtime, owner)
    assert not (cache / "compiled").exists() and (cache / "ready").is_file()


def test_unusable_cache_falls_back_to_compiling(tmp_path, monkeypatch, owner):
    monkeypatch.setattr(babeldoc_layout, "CACHE_ROOT", tmp_path)
    runtime = FakeOnnxRuntime(broken=True)
    assert load(runtime, owner).options == {} and len(runtime.options) == 2
    assert not list(tmp_path.glob("babeldoc-*"))


@pytest.mark.slow
def test_same_layout_as_babeldoc_on_cpu(monkeypatch):
    """On the CPU route the session is built differently (from the file, threads that sleep): the boxes must not change by a bit."""
    import numpy as np
    import onnxruntime
    from babeldoc.assets.assets import get_doclayout_onnx_model_path
    from babeldoc.docvision import doclayout

    monkeypatch.setattr(doclayout, "os_name", "Linux")
    model = doclayout.OnnxModel.from_pretrained()
    assert isinstance(model.model, babeldoc_layout._Session)
    image = np.random.default_rng(0).random((1, 3, 1024, 800), dtype=np.float32)
    plain = onnxruntime.InferenceSession(str(get_doclayout_onnx_model_path()), providers=["CPUExecutionProvider"])
    assert np.array_equal(model.model.run(None, {"images": image})[0], plain.run(None, {"images": image})[0])


def test_import_needs_no_home_directory():
    """The app and its tests run the core with an empty environment: on Windows no home directory can be found then."""
    code = (
        "import pathlib\n"
        "def no_home(self): raise RuntimeError('Could not determine home directory.')\n"
        "pathlib.Path.expanduser = no_home\n"
        "import twinlex\n"
    )
    result = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True)
    assert result.returncode == 0, result.stderr
