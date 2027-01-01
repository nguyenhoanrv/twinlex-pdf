"""Runs the example programs of the Rust engine (packages/engine/examples), which ask models and search books as the app does."""

import json
import shutil
import subprocess
import sys
from pathlib import Path

ENGINE = Path(__file__).resolve().parents[2] / "packages" / "engine"


def cargo(*args: str) -> list[str]:
    return [shutil.which("cargo") or "cargo", *args]


def run_example(name: str, args: list, rows: list[dict]) -> list[dict]:
    """The JSON lines that the example prints for `rows`. Its log and errors go to stderr; an error ends this program too."""
    command = cargo("run", "--release", "--locked", "--quiet", "--example", name, "--", *map(str, args))
    asked = "".join(json.dumps(row, ensure_ascii=False) + "\n" for row in rows)
    done = subprocess.run(command, cwd=ENGINE, input=asked, stdout=subprocess.PIPE, encoding="utf-8")
    if done.returncode:
        sys.exit(f"Lỗi: {name} thoát mã {done.returncode}")
    return [json.loads(line) for line in done.stdout.splitlines()]


def ask_model(rows: list[dict], model: str | None, *args: str) -> tuple[list[dict], dict]:
    """The answers to `rows` and `{"model", "usage"}`, with the key and the model of .env in the current folder."""
    chosen = ["--model", model] if model else []
    *answers, about = run_example("ask_model", ["--env-file", Path(".env").resolve(), *chosen, *args], rows)
    return answers, about
