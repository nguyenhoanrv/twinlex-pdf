"""The model gateway `twinlex-gateway`: finds the executable, asks it for the provider table, and keeps it running for this process.

The gateway (packages/gateway, contract in its README.md) is one local executable that calls every model provider. `connect` starts its
`serve` command at the first model call and returns the address and the token; it runs until this process ends, however it ends: it exits
as soon as its stdin closes, and that pipe is open only in this process. Calls that need other keys or another self-chosen server get a
second gateway, because a gateway reads its environment once.

Keys travel only through the gateway's environment. It ignores every provider variable that is not named in TWINLEX_GATEWAY_ENV, and
with a self-chosen server (`api_base`) no provider variable is passed at all, only the key meant for that server.
"""

import atexit
import functools
import json
import os
import subprocess
import sys
import threading
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from .config import CUSTOM_KEY_VAR, SECRET_NAME_RE, custom_endpoint_key, real_value, redact, register_secret

PATH_VAR = "TWINLEX_GATEWAY"
NAMED_VARS = "TWINLEX_GATEWAY_ENV"
TIMEOUT_VAR = "TWINLEX_GATEWAY_TIMEOUT_S"
# Settings the gateway reads besides the provider variables: another value needs another gateway
SETTINGS = (NAMED_VARS, CUSTOM_KEY_VAR, TIMEOUT_VAR, "TWINLEX_PROVIDER_SORT", "TWINLEX_ACCOUNTS_FILE")
EXECUTABLE = "twinlex-gateway.exe" if sys.platform == "win32" else "twinlex-gateway"
START_TIMEOUT_S = 60  # the first start after an install can wait for a virus scanner
COMMAND_TIMEOUT_S = 60  # `catalog --live` gives up by itself after 10 s
STOP_TIMEOUT_S = 2


class GatewayError(RuntimeError):
    """The gateway cannot be found, does not start, or one of its commands failed; the message is meant for the user."""


def executable() -> Path:
    """TWINLEX_GATEWAY, else the one shipped with the bundled core (`gateway/` next to its `python/`), else this repository's build."""
    chosen = os.environ.get(PATH_VAR, "").strip()
    if chosen:
        if Path(chosen).is_file():
            return Path(chosen)
        raise GatewayError(f"không có file {chosen} (biến {PATH_VAR})")
    found = [Path(sys.prefix).parent / "gateway" / EXECUTABLE]
    parents = Path(__file__).resolve().parents
    if len(parents) > 3:  # <repo>/packages/core/src/twinlex/gateway.py
        found.append(parents[3] / "gateway" / "dist" / EXECUTABLE)
    for path in found:
        if path.is_file():
            return path
    raise GatewayError(
        f"không tìm thấy {EXECUTABLE}: cài lại ứng dụng, hoặc trong repo chạy `npm run build --workspace @twinlex/gateway`, "
        f"hoặc đặt {PATH_VAR} trỏ tới file"
    )


def _spawn(*args: str, env: dict[str, str]) -> subprocess.Popen:
    try:
        return subprocess.Popen(
            [str(executable()), *args],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            env=env,
            text=True,
            encoding="utf-8",
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except OSError as e:
        raise GatewayError(f"không chạy được {EXECUTABLE}: {e}") from e


def _parse(line: str) -> dict[str, Any] | None:
    try:
        data = json.loads(line)
    except ValueError:
        return None
    return data if isinstance(data, dict) else None


def _error_text(answer: dict[str, Any] | None) -> str | None:
    error = (answer or {}).get("error")
    return redact(str(error["message"])) if isinstance(error, dict) and error.get("message") else None


def _system_environment() -> dict[str, str]:
    """This process's environment without secrets and without the gateway settings that `environment` decides on."""
    dropped = {NAMED_VARS, CUSTOM_KEY_VAR}
    return {k: v for k, v in os.environ.items() if k not in dropped and not SECRET_NAME_RE.search(k)}


def run_command(*args: str, env: dict[str, str] | None = None) -> dict[str, Any]:
    """Runs a gateway command that answers with one JSON line (`catalog`, `accounts`)."""
    process = _spawn(*args, env=_system_environment() if env is None else env)
    try:
        out, _ = process.communicate(timeout=COMMAND_TIMEOUT_S)
    except subprocess.TimeoutExpired as e:
        raise GatewayError(f"`{EXECUTABLE} {args[0]}` không trả lời trong {COMMAND_TIMEOUT_S} giây") from e
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
    answer = _parse(out)
    if process.returncode != 0 or answer is None:
        raise GatewayError(_error_text(answer) or f"`{EXECUTABLE} {args[0]}` thoát mã {process.returncode}")
    return answer


@functools.cache
def providers() -> tuple[dict[str, Any], ...]:
    """The provider table (`ProviderInfo` of model-catalog.schema.json): the only list of providers, kept by the gateway."""
    return tuple(run_command("catalog")["providers"])


def provider_by_prefix(prefix: str) -> dict[str, Any] | None:
    """The provider of a model prefix; None for one the table does not show (another spelling the gateway accepts, or none at all)."""
    return next((p for p in providers() if p["prefix"] == prefix), None)


def account(account_id: str) -> dict[str, Any] | None:
    """State of a sign-in: {id, label, billing, signed_in, expired}. Asked anew each time: the app signs in and out while the core runs."""
    return next((a for a in run_command("accounts")["accounts"] if a["id"] == account_id), None)


def environment(model: str = "", api_base: str | None = None) -> dict[str, str]:
    """The gateway's environment for calls of `model`: the variables of every configured provider, or, with `api_base`, only the key for
    that server."""
    env = _system_environment()
    variables = {f["name"] for p in providers() for f in p["fields"]}
    for name in variables:
        env.pop(name, None)
    if api_base:
        env[NAMED_VARS] = ""
        env[CUSTOM_KEY_VAR] = custom_endpoint_key(model)
        return env
    named = {name: value for name in sorted(variables - {CUSTOM_KEY_VAR}) if (value := real_value(name))}
    return {**env, **named, NAMED_VARS: ",".join(named)}


@dataclass
class Gateway:
    process: subprocess.Popen = field(repr=False)
    base_url: str
    token: str = field(repr=False)

    def close(self) -> None:
        """Closing stdin is the request to exit."""
        if self.process.stdin:
            try:
                self.process.stdin.close()
            except OSError:  # it is already gone
                pass
        try:
            self.process.wait(STOP_TIMEOUT_S)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        if self.process.stdout:
            self.process.stdout.close()


_lock = threading.Lock()
_running: dict[tuple, Gateway] = {}


def connect(model: str, api_base: str | None = None) -> Gateway:
    """The running gateway for `model`, started at the first call and started again if it died. Safe to call from many threads."""
    env = environment(model, api_base)
    names = {*SETTINGS, *env[NAMED_VARS].split(",")}
    key = (os.environ.get(PATH_VAR), *sorted((k, env[k]) for k in names if k in env))
    with _lock:
        gateway = _running.get(key)
        if gateway is None or gateway.process.poll() is not None:
            gateway = _running[key] = _start(env)
        return gateway


def _start(env: dict[str, str]) -> Gateway:
    process = _spawn("serve", env=env)
    first: list[str] = []
    assert process.stdout is not None
    reader = threading.Thread(target=lambda: first.append(process.stdout.readline()), daemon=True)  # pyright: ignore[reportOptionalMemberAccess] - checked above
    reader.start()
    reader.join(START_TIMEOUT_S)
    answer = _parse(first[0]) if first else None
    if answer is None or not isinstance(answer.get("port"), int) or not isinstance(answer.get("token"), str):
        process.kill()
        process.wait()
        raise GatewayError(_error_text(answer) or f"{EXECUTABLE} không khởi động được (mã {process.returncode})")
    register_secret(answer["token"])
    return Gateway(process, f"http://127.0.0.1:{answer['port']}", answer["token"])


def close_all() -> None:
    with _lock:
        gateways = list(_running.values())
        _running.clear()
    for gateway in gateways:
        gateway.close()


atexit.register(close_all)
