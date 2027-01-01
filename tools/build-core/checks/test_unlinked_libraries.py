"""Which shared libraries build-core.py removes, with the version links a Linux Python has.

  uv run pytest -q tools/build-core/checks/test_unlinked_libraries.py
"""
import importlib.util
import sys
from pathlib import Path
from types import SimpleNamespace

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "build-core.py"

pytestmark = pytest.mark.skipif(sys.platform == "win32", reason="Windows removes one fixed file")


@pytest.fixture
def build_core(monkeypatch: pytest.MonkeyPatch):
    spec = importlib.util.spec_from_file_location("build_core", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    monkeypatch.setitem(sys.modules, "build_core", module)  # dataclasses look their module up
    spec.loader.exec_module(module)
    return module


ALL = ["libpython3.12.so", "libpython3.12.so.1.0", "libpython3.so"]


@pytest.mark.parametrize(
    ("needed_by_python", "left"),
    [
        (set(), []),
        ({"libpython3.12.so.1.0"}, ALL[:2]),
        ({"libpython3.12.so"}, ALL[:2]),
        ({"libpython3.so"}, ALL),  # which needs the other one in turn
    ],
)
def test_libraries_nobody_links_to_go_with_their_version_links(
    build_core, monkeypatch, tmp_path: Path, needed_by_python: set[str], left: list[str]
) -> None:
    root = tmp_path / "python"
    lib = root / "lib"
    lib.mkdir(parents=True)
    for name in ("python3.12", "lib/libpython3.12.so.1.0", "lib/libpython3.so"):
        (root / name).write_bytes(b"binary")
    (lib / "libpython3.12.so").symlink_to("libpython3.12.so.1.0")
    needs = {"python3.12": needed_by_python, "libpython3.so": {"libpython3.12.so.1.0"}}
    monkeypatch.setattr(build_core, "linked_names", lambda f: needs.get(f.name, set()))
    build_core.drop_unlinked_libraries(SimpleNamespace(root=root), tmp_path / "site-packages")
    assert sorted(p.name for p in lib.iterdir()) == left
