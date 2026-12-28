"""Merge batch requests that wait at the same time into one LLM call.

BabelDOC cuts its batches at about 200 tokens of source text, while every request carries about 1,700 tokens of rules: most of what is
sent is the same text again, and a provider that limits the number of requests is reached early. The proxy therefore holds a batch for a
moment, puts the paragraphs of a few batches into one array with new ids, and hands each request its own paragraphs back.

Only the text that differs between batches (hints, glossary rows, paragraphs) is merged; requests with other rules or parameters are never
mixed. A batch whose paragraphs are missing from the merged answer, or whose merged answer was cut at the length limit, is sent again on
its own, so merging cannot lose a paragraph.
"""

import json
import re
import threading
from collections.abc import Callable
from dataclasses import dataclass, field

from .llm import TRUNCATED, LLMError
from .review import BATCH_MARKER, GLOSSARY_HEADER, parse_json_array, split_batch

MAX_CHARS = 4500  # source characters of one merged call: a longer array makes weaker models skip paragraphs
WINDOW_S = 0.15  # how long the first batch waits for others; batches answered together also come back together

HINTS_TITLE = "## Contextual Hints for Better Translation"
TABLES_TITLE = "## Glossary Tables"
VARIABLE_RE = re.compile(rf"^(?:{re.escape(HINTS_TITLE)}|{re.escape(TABLES_TITLE)})\s*$", re.M)
HINT_RE = re.compile(r"^\d+\. (.+)$", re.M)
TABLE_NAME_RE = re.compile(r"^### Glossary: .+$", re.M)

Answer = tuple[str, str, dict]  # final text, review status, usage


@dataclass
class _Job:
    messages: list[dict]
    req: dict
    text: str
    at: int  # index of the message that holds the batch
    rules: str  # the text before the hints and glossary: the same in every batch of a run
    variable: str  # hints and glossary rows of this batch
    items: list[dict]
    tail: str
    answer: Answer | None = None
    error: Exception | None = None

    @property
    def chars(self) -> int:
        return sum(len(str(it.get("input", ""))) for it in self.items)

    @property
    def key(self) -> str:
        others = [m for i, m in enumerate(self.messages) if i != self.at]
        params = {k: v for k, v in self.req.items() if k != "messages"}
        return json.dumps([self.rules, self.tail, others, params], ensure_ascii=False, sort_keys=True, default=str)


@dataclass
class _Group:
    jobs: list[_Job]
    full: threading.Event = field(default_factory=threading.Event)
    done: threading.Event = field(default_factory=threading.Event)


def _parse(messages: list[dict], req: dict, text: str) -> _Job | None:
    for at, message in enumerate(messages):
        parts = split_batch(str(message.get("content", "")))
        if parts is not None:
            head, items, tail = parts
            start = VARIABLE_RE.search(head)
            cut = start.start() if start else head.index(BATCH_MARKER)
            return _Job(messages, req, text, at, head[:cut], head[cut:].split(BATCH_MARKER)[0], items, tail)
    return None


def merge_messages(jobs: list[_Job]) -> tuple[list[dict], list[list[int]]]:
    """The messages of the merged request, and for each job the new ids of its paragraphs."""
    hints: dict[str, None] = {}
    rows: dict[str, None] = {}
    names: dict[str, None] = {}
    items: list[dict] = []
    ids: list[list[int]] = []
    for job in jobs:
        hints.update(dict.fromkeys(HINT_RE.findall(job.variable)))
        names.update(dict.fromkeys(TABLE_NAME_RE.findall(job.variable)))
        table_rows = [line for line in job.variable.splitlines() if line.startswith("|") and line + "\n" not in GLOSSARY_HEADER]
        rows.update(dict.fromkeys(table_rows))
        ids.append(list(range(len(items), len(items) + len(job.items))))
        items += [{**it, "id": new} for it, new in zip(job.items, ids[-1], strict=True)]
    head = jobs[0].rules
    if hints:
        head += HINTS_TITLE + "\n" + "\n".join(f"{n}. {hint}" for n, hint in enumerate(hints, 1)) + "\n\n\n"
    if rows:
        head += f"{TABLES_TITLE}\n\n{next(iter(names), '### Glossary')}\n\n{GLOSSARY_HEADER}" + "\n".join(rows) + "\n\n\n"
    content = f"{head}{BATCH_MARKER}\n\n{json.dumps(items, ensure_ascii=False, indent=2)}{jobs[0].tail}"
    messages = list(jobs[0].messages)
    messages[jobs[0].at] = {**messages[jobs[0].at], "content": content}
    return messages, ids


class BatchMerger:
    """`submit` takes the place of `translate` (drafting and reviewing one batch) and blocks until that batch is answered. One call holds
    at most `max_requests` batches, and at most `parallel` calls run at once; batches that arrive while all of them are busy join the
    group that is waiting."""

    def __init__(self, translate: Callable[[list[dict], dict, str], Answer], parallel: int, max_requests: int):
        self.translate = translate
        self.max_requests = max_requests
        self.slots = threading.Semaphore(max(1, parallel))
        self.lock = threading.Lock()
        self.waiting: dict[str, _Group] = {}

    def submit(self, messages: list[dict], req: dict, text: str) -> Answer:
        job = _parse(messages, req, text)
        if job is None or self.max_requests <= 1:
            return self.translate(messages, req, text)
        key = job.key
        with self.lock:
            group = self.waiting.get(key)
            joined = group is not None and sum(j.chars for j in group.jobs) + job.chars <= MAX_CHARS
            if group is not None and joined:
                group.jobs.append(job)
                if len(group.jobs) == self.max_requests:
                    del self.waiting[key]
                    group.full.set()
            else:
                group = self.waiting[key] = _Group([job])
        if joined:
            group.done.wait()
        else:  # the first request of a group makes the call for all of them
            group.full.wait(WINDOW_S)
            with self.slots:
                with self.lock:
                    if self.waiting.get(key) is group:
                        del self.waiting[key]
                try:
                    self._answer(group.jobs)
                finally:
                    group.done.set()
        if job.answer is None:
            raise job.error or LLMError("lượt gọi gộp không trả lời")
        return job.answer

    def _answer(self, jobs: list[_Job]) -> None:
        try:
            left = self._answer_merged(jobs) if len(jobs) > 1 else jobs
        except LLMError as e:
            if e.code != TRUNCATED or len(jobs) == 1:
                for job in jobs:
                    job.error = e
                return
            left = jobs  # the answer of the merged call is longer than that of each batch alone
        for job in left:
            try:
                job.answer = self.translate(job.messages, job.req, job.text)
            except LLMError as e:
                job.error = e

    def _answer_merged(self, jobs: list[_Job]) -> list[_Job]:
        """Answers the jobs from one call. Returns those with paragraphs missing from the answer."""
        messages, ids = merge_messages(jobs)
        final, status, usage = self.translate(messages, jobs[0].req, "\n\n".join(str(m.get("content", "")) for m in messages))
        found = {
            str(it["id"]): str(it["output"])
            for it in (parse_json_array(final) or [])
            if isinstance(it, dict) and "id" in it and "output" in it
        }
        left = []
        for job, new_ids in zip(jobs, ids, strict=True):
            if all(str(new) in found for new in new_ids):
                outputs = [{"id": it["id"], "output": found[str(new)]} for it, new in zip(job.items, new_ids, strict=True)]
                job.answer = json.dumps(outputs, ensure_ascii=False), status, usage
            else:
                left.append(job)
        return left
