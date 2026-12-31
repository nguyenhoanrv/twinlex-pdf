"""Fail when committed test data contains absolute user paths or the name of the person running it.

  uv run python tools/check-no-personal-data.py [path ...]

Default paths (whichever exist): tools/golden/, the contracts package's schemas, corpora, fixtures and generated TS, and
the generated Python and Rust types. Every file is read as bytes, so PDFs and other binaries are checked too (their
uncompressed parts: metadata, file names).

Blocked: the path prefixes `/Users/`, `/home/`, `/private/`, `C:\\Users` (any case, either slash), the login name
of the current user and of $HOME, and git's user.name and user.email when they are set. Generic CI account names
(runner, root, ...) are not treated as personal; their home paths are still caught by the prefixes.

Exit 0 when clean, 1 with one line per hit otherwise, 2 on a usage error.
"""
from __future__ import annotations

import functools
import getpass
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_PATHS = (
    "tools/golden",
    "packages/contracts/schema",
    "packages/contracts/corpus",
    "packages/contracts/corpus-invalid",
    "packages/contracts/fixtures",
    "packages/contracts/gen",
    "packages/core/src/twinlex/contracts",
    "packages/desktop-core/src/contracts",
)
PATH_PATTERN = re.compile(rb"/Users/|/home/|/private/|C:[\\/]+Users", re.IGNORECASE)
GENERIC_NAMES = {"runner", "root", "user", "admin", "ubuntu", "vscode", "codespace", "docker", "build"}
SKIPPED_DIRS = {"__pycache__", ".pytest_cache"}
MIN_NAME_LEN = 4


def git_config(key: str) -> str:
    try:
        proc = subprocess.run(["git", "config", "--get", key], capture_output=True, text=True, cwd=ROOT, timeout=10)
    except (OSError, subprocess.SubprocessError):
        return ""
    return proc.stdout.strip() if proc.returncode == 0 else ""


def personal_names() -> list[str]:
    names = set()
    try:
        names.add(getpass.getuser())
    except (OSError, KeyError):  # no login name (some containers): the other sources still apply
        pass
    home = os.environ.get("HOME")
    if home:
        names.add(Path(home).name)
    names.update({git_config("user.name"), git_config("user.email")})
    return sorted(n for n in names if len(n) >= MIN_NAME_LEN and n.lower() not in GENERIC_NAMES)


@functools.lru_cache(maxsize=1)
def markers() -> tuple[re.Pattern[bytes], list[bytes]]:
    """The path pattern and the personal names (UTF-8), for other tools that check text before writing it."""
    return PATH_PATTERN, [n.encode("utf-8") for n in personal_names()]


def find_hits(data: bytes) -> list[str]:
    pattern, names = markers()
    hits = [m.group().decode("utf-8", "replace") for m in pattern.finditer(data)]
    lowered = data.lower()
    hits += [n.decode("utf-8") for n in names if n.lower() in lowered]
    return hits


def files_under(path: Path):
    if path.is_file():
        yield path
        return
    for p in sorted(path.rglob("*")):
        if p.is_file() and not SKIPPED_DIRS.intersection(p.relative_to(path).parts):
            yield p


def main(argv: list[str]) -> int:
    if any(a in ("-h", "--help") for a in argv):
        print(__doc__)
        return 0
    targets = [Path(a) for a in argv] if argv else [ROOT / p for p in DEFAULT_PATHS if (ROOT / p).exists()]
    missing = [str(t) for t in targets if not t.exists()]
    if missing:
        print(f"no such path: {', '.join(missing)}", file=sys.stderr)
        return 2
    problems = 0
    checked = 0
    for target in targets:
        for path in files_under(target):
            checked += 1
            try:
                data = path.read_bytes()
            except OSError as e:
                print(f"{path}: cannot read ({e})")
                problems += 1
                continue
            hits = sorted(set(find_hits(data)))
            if hits:
                shown = path.relative_to(ROOT) if path.is_relative_to(ROOT) else path
                print(f"{shown}: {', '.join(hits)}")
                problems += 1
    if problems:
        print(f"{problems} file(s) contain personal paths or names")
        return 1
    print(f"no personal data in {checked} file(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
