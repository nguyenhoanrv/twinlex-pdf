"""Run one shard of the core's Python tests, as each CI job does. The shards are declared in packages/core/tests/shards.toml.

  uv run python tools/run-test-shards.py --shard edits -- -v --durations=20   # one shard; arguments after `--` go to pytest
  python3 tools/run-test-shards.py --list                                     # shard names as JSON (the CI job matrix)
  python3 tools/run-test-shards.py --needed-since COMMIT                      # true or false: do the shards have to run again

There is no command that runs every shard at once: each one starts the whole translation pipeline many times, and
several side by side overload a dev machine. Before running `rest` the script collects the full suite and every pytest
shard, and stops unless each test is in exactly one shard.

`--needed-since` compares HEAD with a commit whose tests passed. It prints `false` only when every changed file is listed as
unrelated in shards.toml; an unknown commit counts as a change. Stdlib only, so it runs without the project environment.
"""
from __future__ import annotations

import argparse
import collections
import json
import subprocess
import sys
import tomllib
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
SHARDS_FILE = REPO / "packages" / "core" / "tests" / "shards.toml"
PYTEST = ["-m", "pytest"]


def shard_commands(config: dict) -> tuple[list[str], dict[str, list[str]]]:
    """(pytest command of the full suite, shard name -> arguments for the core's Python); `rest` deselects every listed test."""
    base = [*PYTEST, *config["pytest-args"]]
    shards: dict[str, list[str]] = {}
    for shard in config["shards"]:
        shards[shard["name"]] = list(shard["command"]) if "command" in shard else [*base, *shard["tests"]]
    listed = [test for shard in config["shards"] for test in shard.get("tests", [])]
    shards["rest"] = [*base, *(f"--deselect={test}" for test in listed)]
    return base, shards


def is_pytest(argv: list[str]) -> bool:
    return argv[:2] == PYTEST


def verify(base: list[str], shards: dict[str, list[str]]) -> None:
    """Every test of the full collection is in exactly one shard; also catches a listed node id that no longer exists."""
    jobs = {name: argv for name, argv in shards.items() if is_pytest(argv)} | {"(full suite)": base}
    procs = {name: subprocess.Popen([sys.executable, *argv, "--collect-only", "-q", "-p", "no:cacheprovider"], cwd=REPO, text=True,
                                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT) for name, argv in jobs.items()}
    ids = {}
    for name, proc in procs.items():
        out = proc.communicate()[0]
        if proc.returncode != 0:
            sys.exit(f"collecting {name} failed:\n{out[-3000:]}")
        ids[name] = [line for line in out.splitlines() if "::" in line]
    full = set(ids.pop("(full suite)"))
    runs = collections.Counter(test for tests in ids.values() for test in tests)
    missing, twice, unknown = sorted(full - set(runs)), sorted(t for t, n in runs.items() if n > 1), sorted(set(runs) - full)
    if missing or twice or unknown:
        sys.exit(f"shards do not cover the suite exactly once: missing {missing}, more than once {twice}, not in the suite {unknown}")
    print(f"shards cover the suite: {sum(runs.values())} tests in {len(ids)} pytest shards, {len(full)} collected", flush=True)


def matches(path: str, names: list[str]) -> bool:
    return any(path.startswith(name) if name.endswith("/") else path == name for name in names)


def related_files(paths: list[str], config: dict) -> list[str]:
    """The changed files that can change a test result of the core."""
    return [p for p in paths if matches(p, config["related"]) or not matches(p, config["unrelated"])]


def needed_since(commit: str, config: dict) -> bool:
    # --no-renames: a file moved out of the core shows up under its old path too
    diff = subprocess.run(["git", "diff", "--name-only", "--no-renames", "-z", commit, "HEAD", "--"], cwd=REPO, capture_output=True, text=True)
    if diff.returncode != 0:
        print(f"cannot compare with {commit}: {diff.stderr.strip()}", file=sys.stderr)
        return True
    changed = [p for p in diff.stdout.split("\0") if p]
    related = related_files(changed, config)
    print(f"{len(changed)} files changed since {commit}, {len(related)} related to the core: {related[:20]}", file=sys.stderr)
    return bool(related)


def main() -> int:
    argv = sys.argv[1:]
    cut = argv.index("--") if "--" in argv else len(argv)
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--shard", help="run this shard, its output streamed")
    action.add_argument("--list", action="store_true", help="print the shard names as a JSON list")
    action.add_argument("--needed-since", metavar="COMMIT", help="print true when a file the core's tests read changed since COMMIT, else false")
    args, extra = parser.parse_args(argv[:cut]), argv[cut + 1:]
    with SHARDS_FILE.open("rb") as f:
        config = tomllib.load(f)
    if args.needed_since:
        print("true" if needed_since(args.needed_since, config) else "false")
        return 0
    base, shards = shard_commands(config)
    if args.list:
        print(json.dumps(list(shards)))
        return 0
    if args.shard not in shards:
        sys.exit(f"no shard {args.shard!r}: {', '.join(shards)}")
    if args.shard == "rest":
        verify(base, shards)
    command = shards[args.shard]
    return subprocess.run([sys.executable, *command, *(extra if is_pytest(command) else [])], cwd=REPO).returncode


if __name__ == "__main__":
    sys.exit(main())
