"""Run a function on a module right after it is imported, without importing it now.

pdf2zh_next runs BabelDOC in a `multiprocessing` child process, and the child re-imports `twinlex`. So a change to BabelDOC that must also
hold in the child is registered from `twinlex/__init__.py`, and costs nothing in commands that never load BabelDOC. This relies on the main
module importing `twinlex` (true for `python -m twinlex.cli` and the `twinlex` command); when the pipeline is called from `python -c` or a
REPL, the spawned child does not re-run the main module and gets an unchanged BabelDOC.
"""

import importlib.abc
import sys
from collections.abc import Callable
from types import ModuleType

Patch = Callable[[ModuleType], None]


class _PatchingLoader(importlib.abc.Loader):
    def __init__(self, inner, patches: list[Patch]):
        self.inner = inner
        self.patches = patches

    def create_module(self, spec):
        return self.inner.create_module(spec)

    def exec_module(self, module):
        self.inner.exec_module(module)
        for patch in self.patches:
            patch(module)


class _Finder(importlib.abc.MetaPathFinder):
    """Finds the registered modules through the remaining finders and wraps their loader."""

    def __init__(self):
        self.patches: dict[str, list[Patch]] = {}

    def find_spec(self, fullname, path, target=None):
        if fullname not in self.patches:
            return None
        for finder in sys.meta_path:
            if finder is self or not hasattr(finder, "find_spec"):
                continue
            spec = finder.find_spec(fullname, path, target)
            if spec is not None and spec.loader is not None:
                spec.loader = _PatchingLoader(spec.loader, self.patches[fullname])
                return spec
        return None


_finder = _Finder()


def after_import(name: str, patch: Patch) -> None:
    """Calls `patch(module)` once module `name` has been imported; right away if it already is."""
    if name in sys.modules:
        patch(sys.modules[name])
        return
    patches = _finder.patches.setdefault(name, [])
    if patch not in patches:
        patches.append(patch)
    if _finder not in sys.meta_path:
        sys.meta_path.insert(0, _finder)
