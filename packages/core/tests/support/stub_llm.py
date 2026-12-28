"""Fake OpenAI-compatible server for running the whole pipeline without spending money on the API.

Recognizes each kind of twinlex prompt and returns an answer in the right format:
  - BabelDOC translation requests (JSON array or a single paragraph): return the source paragraph verbatim, prefixed with "[VI] "
  - review pass (draft attached): return exactly the draft
  - pass 0 (summary / glossary extraction / glossary review): empty JSON or a fixed summary
  - `--tag-file FILE`: every request rereads this file; if it has text, the translation is "[VI] <tag> <source>" and glossary
    translations get "-<tag>" appended, so a test can tell which run produced a paragraph or a term (the test writes a new tag before each
    run; letters only, no digits)
  - `--terms a,b,c`: when pass 0 extracts terms from a text block, return every term of the list that occurs in that block ("[VI] a" or
    "a-<tag>")
  - `--no-cost`: do not write `cost` in usage (a provider that reports no price)
  - `--truncate WORD`: a translation request whose source holds WORD is answered with the first half only and `finish_reason` "length"
    (a model that ran into its output limit)
  - `--delay S`: wait S seconds before answering each request (so a test has time to cancel midway)
  - `--models a,b,c`: `GET /v1/models` (and `/models`) lists these ids as an OpenAI-compatible server does (default: llama3.2 and an
    embedding model); the request is logged with its Authorization header like every other one
  - `--fail401-after N`: the first N requests are answered normally, from request N+1 on it returns 401 (a mid-run error that has cost
    money)
  - `--fail402-after N`: the same with 402 "Insufficient credits" (the account ran out of money midway)
  - `--fail503-after N`: the same with 503 (the provider has an outage)

Usage:  uv run python packages/core/tests/support/stub_llm.py --port 9911
Then:   OPENAI_API_KEY=stub uv run twinlex translate <pdf> --model openai/stub --api-base http://127.0.0.1:9911/v1
`--port 0` lets the OS pick a free port; the first stdout line always carries the real URL (packages/core/tests/support/pytest_plugin.py
reads it).
"""

import argparse
import json
import socket
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from twinlex.review import BATCH_MARKER, SINGLE_MARKER, parse_json_array, source_of_single, sources_of_batch

ASSIST_MARKER = "TRỢ LÝ ĐỌC TÀI LIỆU"


TAG_FILE: str | None = None
TERMS: list[str] = []


def current_tag() -> str:
    try:
        return Path(TAG_FILE).read_text(encoding="utf-8").strip() if TAG_FILE else ""
    except OSError:
        return ""


def answer(text: str) -> str:
    tag = current_tag()
    mark = f"{tag} " if tag else ""
    if ASSIST_MARKER in text:  # assist command: test answer, with a marker so the test can see the right part of the context was sent
        last = text.rsplit("\n\n", 1)[-1].strip().splitlines()[-1] if text.strip() else ""
        return "Trả lời thử nghiệm cho: " + last[:80] + ". " + " ".join(f"ý{i}" for i in range(1, 9))
    if "=== BẢN NHÁP (JSON) ===" in text or "=== BẢN NHÁP ===" in text:
        return text.rsplit("===", 1)[1].strip()
    if BATCH_MARKER in text:
        return json.dumps(
            [{"id": int(k) if k.isdigit() else k, "output": "[VI] " + mark + v} for k, v in sources_of_batch(text).items()],
            ensure_ascii=False,
        )
    if SINGLE_MARKER in text:
        return "[VI] " + mark + source_of_single(text)
    if TERMS and "Output ONLY a valid JSON array of objects" in text:  # pass 0 glossary extraction
        chunk = text.rsplit("Text:\n```\n", 1)[-1].lower()
        return json.dumps([{"src": t, "tgt": f"{t}-{tag}" if tag else f"vi {t}"} for t in TERMS if t.lower() in chunk], ensure_ascii=False)
    if "Phần đầu tài liệu:" in text:
        return json.dumps({"domain": "thử nghiệm", "summary": "Tài liệu thử nghiệm."}, ensure_ascii=False)
    if "Bảng cần soát (JSON):" in text:
        entries = parse_json_array(text.split("Bảng cần soát (JSON):", 1)[1]) or []
        return json.dumps([{**e, "action": "keep"} for e in entries if isinstance(e, dict)], ensure_ascii=False)
    return "[]"


FAIL401_ALL = False  # --fail401: every request reports 401 containing the key
FAIL401_AFTER: int | None = None  # --fail401-after N
FAIL402_AFTER: int | None = None  # --fail402-after N
FAIL503_AFTER: int | None = None  # --fail503-after N
DELAY = 0.0  # --delay S
TRUNCATE: str | None = None  # --truncate WORD
MODELS = ["llama3.2", "nomic-embed-text"]  # --models
NO_COST = False  # --no-cost
SERVED = 0
SERVED_LOCK = threading.Lock()
LOG_PATH: str | None = None  # --log: write every request received (one JSON line) so tests can inspect its content


def cut_at_limit(text: str) -> bool:
    """Whether `--truncate` applies: a translation request (not a review of one) with the word in its source."""
    if not TRUNCATE or "=== BẢN NHÁP" in text:
        return False
    sources = sources_of_batch(text).values() if BATCH_MARKER in text else [source_of_single(text)]
    return any(TRUNCATE in source for source in sources)


def usage_of(text: str, content: str) -> dict:
    usage = {"prompt_tokens": len(text) // 4, "completion_tokens": len(content) // 4, "total_tokens": (len(text) + len(content)) // 4}
    if not NO_COST:
        usage["cost"] = (len(text) * 0.28 + len(content) * 0.42) / 4e6  # fake per-token price: offline tests take the cost branch
    return usage


def sse(handler, req: dict, text: str, content: str, finish: str) -> None:
    """Streaming answer (text/event-stream). "[SLOW]" in the request makes each chunk 0.3 s slower; "[CUT]" drops the connection midway."""
    handler.send_response(200)
    handler.send_header("Content-Type", "text/event-stream")
    handler.send_header("Transfer-Encoding", "chunked")
    handler.end_headers()
    words = content.split(" ")
    delay = 0.3 if "[SLOW]" in text else 0.0

    def send(obj):
        data = ("data: " + json.dumps(obj, ensure_ascii=False) + "\n\n").encode("utf-8")
        handler.wfile.write(f"{len(data):X}\r\n".encode() + data + b"\r\n")
        handler.wfile.flush()

    base = {"id": "chatcmpl-stub", "object": "chat.completion.chunk", "created": int(time.time()), "model": "stub"}
    try:
        for i, w in enumerate(words):
            send({**base, "choices": [{"index": 0, "delta": {"content": w + (" " if i < len(words) - 1 else "")}, "finish_reason": None}]})
            if "[CUT]" in text and i == 2:
                handler.wfile.flush()
                handler.connection.shutdown(
                    socket.SHUT_RDWR
                )  # drop the connection for real (a plain close is not enough because rfile and wfile still hold references)
                return
            if delay:
                time.sleep(delay)
        send({**base, "choices": [{"index": 0, "delta": {}, "finish_reason": finish}]})
        if (req.get("stream_options") or {}).get("include_usage"):
            send({**base, "choices": [], "usage": usage_of(text, content)})
        done = b"data: [DONE]\n\n"
        handler.wfile.write(f"{len(done):X}\r\n".encode() + done + b"\r\n0\r\n\r\n")
        handler.wfile.flush()
    except (BrokenPipeError, ConnectionResetError):
        if LOG_PATH:
            with open(LOG_PATH, "a", encoding="utf-8") as f:
                f.write(json.dumps({"event": "client-disconnected"}) + "\n")


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        pass

    def _json(self, status: int, payload: dict):
        body = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if LOG_PATH:
            with open(LOG_PATH, "a", encoding="utf-8") as f:
                f.write(json.dumps({"event": "get", "path": self.path, "auth": self.headers.get("Authorization", "")}) + "\n")
        if self.path.split("?")[0].rstrip("/") == "/v1/models":
            body = json.dumps({"object": "list", "data": [{"id": m, "object": "model"} for m in MODELS]}).encode()
            self.send_response(200)
        else:
            body = b"{}"
            self.send_response(404)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers.get("Content-Length", "0"))))
        text = "\n\n".join(str(m.get("content", "")) for m in req.get("messages", []))
        if LOG_PATH:
            with open(LOG_PATH, "a", encoding="utf-8") as f:
                f.write(
                    json.dumps({"event": "request", "auth": self.headers.get("Authorization", ""), "body": req}, ensure_ascii=False) + "\n"
                )
        global SERVED
        with SERVED_LOCK:
            SERVED += 1
            late = FAIL401_AFTER is not None and SERVED > FAIL401_AFTER
            broke = FAIL402_AFTER is not None and SERVED > FAIL402_AFTER
            down = FAIL503_AFTER is not None and SERVED > FAIL503_AFTER
        if DELAY:
            time.sleep(DELAY)
        if broke:
            self._json(402, {"error": {"message": "Insufficient credits. Add more at https://example.test/credits.", "code": 402}})
            return
        if down:
            self._json(503, {"error": {"message": "Service temporarily unavailable", "code": 503}})
            return
        if FAIL401_ALL or late or "[FAIL401]" in text:  # authentication error containing the key, as real providers do
            key = self.headers.get("Authorization", "").replace("Bearer ", "")
            body = json.dumps(
                {
                    "error": {
                        "message": f"Incorrect API key provided: {key}. You can find your API key at https://example.test/keys.",
                        "type": "invalid_request_error",
                        "code": "invalid_api_key",
                    }
                }
            ).encode()
            self.send_response(401)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        content, finish = answer(text), "stop"
        if cut_at_limit(text):
            content, finish = content[: len(content) // 2], "length"
        if req.get("stream"):
            sse(self, req, text, content, finish)
            return
        body = json.dumps(
            {
                "id": "chatcmpl-stub",
                "object": "chat.completion",
                "created": int(time.time()),
                "model": "stub",
                "choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": finish}],
                "usage": usage_of(text, content),
            }
        ).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--port", type=int, default=9911)
    ap.add_argument("--fail401", action="store_true", help="mọi request trả 401 kèm key (để test che key)")
    ap.add_argument("--log", help="ghi mỗi request nhận được vào file này (JSONL)")
    ap.add_argument("--tag-file", help="file chứa mã của lần chạy hiện tại, đọc lại ở mỗi request")
    ap.add_argument("--no-cost", action="store_true", help="không báo giá trong usage")
    ap.add_argument("--truncate", help="cắt đôi bản dịch của request có từ này trong chữ nguồn, finish_reason length")
    ap.add_argument("--delay", type=float, default=0.0, help="chờ ngần này giây trước khi trả lời mỗi request")
    ap.add_argument("--fail401-after", type=int, help="trả 401 cho mọi request sau N request đầu")
    ap.add_argument("--fail402-after", type=int, help="trả 402 (hết tiền) cho mọi request sau N request đầu")
    ap.add_argument("--fail503-after", type=int, help="trả 503 (nhà cung cấp hỏng) cho mọi request sau N request đầu")
    ap.add_argument("--models", help="các id model cách nhau dấu phẩy mà GET /v1/models trả về")
    ap.add_argument("--terms", help="các thuật ngữ cách nhau dấu phẩy mà lượt 0 rút ra khi chúng có trong khối chữ")
    args = ap.parse_args()
    TAG_FILE = args.tag_file
    TERMS = [t.strip() for t in (args.terms or "").split(",") if t.strip()]
    LOG_PATH = args.log
    if args.models:
        MODELS = [m.strip() for m in args.models.split(",") if m.strip()]
    FAIL401_ALL = args.fail401
    FAIL401_AFTER = args.fail401_after
    FAIL402_AFTER = args.fail402_after
    FAIL503_AFTER = args.fail503_after
    DELAY = args.delay
    TRUNCATE = args.truncate
    NO_COST = args.no_cost
    server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    print(f"stub LLM tại http://127.0.0.1:{server.server_address[1]}/v1", flush=True)
    server.serve_forever()
