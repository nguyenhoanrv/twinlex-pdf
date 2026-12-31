"""The core reads and writes intermediate files through types generated from the schema (`twinlex.contracts`,
`twinlex.contracts_io`).

  uv run pytest -q packages/core/tests/test_contracts_io.py

Checks:
  - `contracts_io.dump` keeps declaration order, absent keys and nulls; `translations.json` and `glossary-user.applied.json` (the two files
    written through models) read and written back match the corpus byte for byte;
  - every file in `packages/contracts/corpus/` goes through the Python model without losing any value;
  - the files still built as hand-made dicts (`runs.jsonl`, `review.jsonl`, `paragraphs.json`, the `--progress-json` stream) come out in the
    schema's shape;
  - readers drop each broken entry with the same reason as before: override (`override_rejected`), `annotate` highlights, translation memory
    entries;
  - how each core reader handles `corpus/*/readable/` and `corpus-invalid/` is locked exactly as it is today;
  - every AG-UI event of the assist corpus passes `ag_ui.core`, and the core's own builders write those lines exactly.
"""

import asyncio
import io
import json
import time
from pathlib import Path
from typing import get_args

from ag_ui.core import Event, RunErrorEvent, RunFinishedEvent, RunStartedEvent, TextMessageContentEvent
from pydantic import TypeAdapter

from support.paths import FIXTURES, REPO
from twinlex import annotate, assist, contracts_io, edits, parmap
from twinlex.contracts import (
    assist_event,
    assist_request,
    chat,
    glossary_user_applied,
    model_catalog,
    notes,
    overrides,
    paragraphs,
    progress_event,
    recents,
    result,
    review,
    runs,
    translations,
)
from twinlex.events import Progress
from twinlex.memory import TranslationMemory
from twinlex.review import ProxyState, override_problem
from twinlex.runs import Run

CONTRACTS = REPO / "packages" / "contracts"
CORPUS = CONTRACTS / "corpus"
INVALID = CONTRACTS / "corpus-invalid"
PDF = FIXTURES / "text.pdf"  # 2 pages
MODELS = {  # corpus directory -> model of one file (or of one line for .jsonl)
    "assist-event": assist_event.AssistEvent,
    "assist-request": assist_request.AssistRequest,
    "chat": chat.ChatFile,
    "glossary-user-applied": glossary_user_applied.AppliedGlossaryFile,
    "model-catalog": model_catalog.ModelCatalog,
    "notes": notes.NotesFile,
    "overrides": overrides.OverridesFile,
    "paragraphs": paragraphs.ParagraphMapFile,
    "progress-event": progress_event.TranslateEvent,
    "recents": recents.RecentsFile,
    "result": result.TranslateResult,
    "review": review.ReviewLine,
    "runs": runs.RunRecord,
    "translations": translations.TranslationMemoryFile,
}


def values(path: Path) -> list:
    text = path.read_text(encoding="utf-8")
    return [json.loads(line) for line in text.splitlines() if line.strip()] if path.suffix == ".jsonl" else [json.loads(text)]


def test_dump(check) -> None:
    data = {
        "version": 1,
        "model": None,
        "items": {"k": {"src": "a", "out": "b", "note": "khóa lạ"}},
    }
    m = translations.TranslationMemoryFile.model_validate(data)
    check(
        contracts_io.dump(m) == json.dumps(data, ensure_ascii=False),
        "dump: khóa theo thứ tự khai báo, null giữ null, khóa vắng (source_lang) vẫn vắng, khóa lạ giữ",
    )
    check(
        contracts_io.dump(m, indent=1) == json.dumps(data, ensure_ascii=False, indent=1),
        "dump: indent như json.dumps",
    )
    swapped = translations.TranslationMemoryFile.model_validate({"items": {}, "version": 1, "model": "m"})
    check(
        contracts_io.dump(swapped) == '{"version": 1, "model": "m", "items": {}}',
        "dump: khóa ra theo thứ tự khai báo trong schema (giới hạn đã ghi ở contracts_io)",
    )
    check(
        contracts_io.dump(runs.PassUsage.model_validate({"prompt_tokens": 0, "completion_tokens": 0, "calls": 0, "cost_usd": 0})).endswith(
            '"cost_usd": 0.0}'
        ),
        "dump: số nguyên ở trường số thực thành 0.0 (lý do runs.jsonl và luồng sự kiện vẫn dựng tay)",
    )
    check(
        contracts_io.valid(notes.Box4, [0, 0.5, 1, 1])
        and not contracts_io.valid(notes.Box4, [True, 0, 1, 1])
        and not contracts_io.valid(notes.Box4, [0, 0, 1]),
        "valid: hộp 4 số, không nhận bool, không nhận 3 số",
    )
    check(
        contracts_io.field_valid(assist_request.AskRequest, "paragraph_id", None)
        and not contracts_io.field_valid(assist_request.AskRequest, "out_dir", None),
        "field_valid: trường có thể vắng nhận None, trường bắt buộc thì không",
    )
    check(
        not contracts_io.field_valid(assist_request.AskRequest, "id", "")
        and not contracts_io.field_valid(assist_request.AskRequest, "id", "x" * 101)
        and contracts_io.field_valid(assist_request.AskRequest, "id", "x" * 100),
        "field_valid: giữ ràng buộc độ dài của trường",
    )


def test_run_result(check) -> None:
    r = contracts_io.RunResult.from_data({"version": "v", "status": "error", "pages": None, "foo": 1})
    timing: dict[str, float] = {}
    r.timing = timing
    r.cost_usd = 0
    r.status = "ok"
    r.discard("pages")
    r.discard("figures")  # not present yet: does nothing
    r.discard("foo")
    r.review_model = None
    timing["map_s"] = 1.5  # a step written into timing after it was assigned
    check(
        contracts_io.dump_result(r)
        == json.dumps(
            {
                "version": "v",
                "status": "ok",
                "timing": {"map_s": 1.5},
                "cost_usd": 0,
                "review_model": None,
            },
            ensure_ascii=False,
        ),
        "RunResult: khóa theo thứ tự gán như dict, gán lại giữ chỗ, discard "
        "bỏ khóa, None là null, số nguyên giữ, timing giữ cùng đối tượng",
    )
    check(
        "review_model" in r and "pages" not in r and r.pages is None and "foo" not in r and r.figures is None,
        "RunResult: `in` theo khóa của file, khóa đã bỏ đọc lại là mặc định",
    )
    r.pages = "1-2"
    check(
        list(contracts_io.result_data(r))[-1] == "pages" and contracts_io.result_data(r)["timing"] is timing,
        "RunResult: gán lại khóa đã bỏ thì ra cuối (như dict.pop rồi gán), result_data không chép giá trị",
    )
    files = sorted(CORPUS.glob("result/**/*.json")) + sorted((REPO / "tools" / "golden").glob("baseline-*/*/*/out/*.json"))
    files = [p for p in files if p.name in ("result.json", "last-run.json") or "result" in p.parts]
    for path in files:
        data = json.loads(path.read_text(encoding="utf-8"))
        rr = contracts_io.RunResult.from_data(data)
        check(
            contracts_io.dump_result(rr, indent=2) == json.dumps(data, ensure_ascii=False, indent=2),
            f"{path.relative_to(REPO)}: đọc vào RunResult rồi ghi lại đúng từng byte",
        )
    ok = json.loads((CORPUS / "result" / "ok.json").read_text(encoding="utf-8"))
    by_model, by_dict = io.StringIO(), io.StringIO()
    Progress(jsonl=True, out=by_model).done(contracts_io.RunResult.from_data(ok))
    Progress(jsonl=True, out=by_dict).done(ok)
    check(
        by_model.getvalue() == by_dict.getvalue() and contracts_io.valid(progress_event.TranslateEvent, json.loads(by_model.getvalue())),
        "sự kiện done của RunResult cùng byte với result.json, đúng hình dạng của schema",
    )


def test_corpus_read_without_loss(check) -> None:
    for name, model in MODELS.items():
        for path in sorted((CORPUS / name).glob("*.json*")):
            for i, value in enumerate(values(path)):
                try:
                    back = model.model_validate(value).model_dump(mode="json", exclude_unset=True)
                except ValueError as e:
                    check(False, f"{name}/{path.name}[{i}] qua model Python ({e})")
                    continue
                check(
                    back == value,
                    f"{name}/{path.name}[{i}] qua model Python, đọc lại đủ giá trị",
                )


def test_core_written_bytes(check, tmp_path: Path) -> None:
    for path in sorted((CORPUS / "translations").glob("*.json")):
        text = path.read_text(encoding="utf-8")
        check(
            contracts_io.dump(translations.TranslationMemoryFile.model_validate_json(text)) == text,
            f"translations/{path.name}: dump lại đúng từng byte",
        )
    mem_file = tmp_path / "translations.json"
    mem_file.write_bytes((CORPUS / "translations" / "current.json").read_bytes())
    mem = TranslationMemory(mem_file)
    check(mem.load() and len(mem) == 2, "bộ nhớ dịch của corpus nạp đủ mục")
    mem.save(force=True)
    check(
        mem_file.read_bytes() == (CORPUS / "translations" / "current.json").read_bytes(),
        "TranslationMemory.save ghi lại đúng từng byte",
    )

    for path in sorted((CORPUS / "glossary-user-applied").glob("*.json")):
        out = tmp_path / path.stem
        out.mkdir()
        (out / edits.APPLIED_FILE).write_bytes(path.read_bytes())
        edits.save_applied(out, edits.load_applied(out))
        check(
            (out / edits.APPLIED_FILE).read_bytes() == path.read_bytes(),
            f"glossary-user-applied/{path.name}: load_applied rồi save_applied đúng từng byte",
        )

    for path in sorted((CORPUS / "paragraphs").glob("*.json")):
        out = tmp_path / f"map-{path.stem}"
        out.mkdir()
        (out / parmap.FILE_NAME).write_bytes(path.read_bytes())
        data = parmap.read_map(out)
        parmap.write_map(
            out,
            data["source_pdf"],
            data["paragraphs"],
            time.time(),
            data.get("book_rev"),
        )
        written = json.loads((out / parmap.FILE_NAME).read_text(encoding="utf-8"))
        same = {
            **written,
            "run_started_at": data["run_started_at"],
            "generator": data["generator"],
        }  # these two keys follow the write
        check(
            json.dumps(same, ensure_ascii=False, indent=1) == path.read_text(encoding="utf-8"),
            f"paragraphs/{path.name}: read_map rồi write_map giữ từng byte (trừ mốc chạy, phiên bản)",
        )
        check(
            contracts_io.valid(paragraphs.ParagraphMapFile, written),
            f"paragraphs/{path.name}: write_map ra đúng hình dạng của schema",
        )


def test_hand_written_writers_match_schema(check, tmp_path: Path) -> None:
    run = Run(
        "rebuild",
        tmp_path,
        model="openai/m",
        started=True,
        pages="1-2",
        page_count=2,
        chars=10,
        download_s=3.04,  # so the line has every key
    )
    record = run.write("ok")
    check(
        record is not None and record["cost_usd"] == 0 and type(record["cost_usd"]) is int,
        "lần chạy không gọi LLM ghi cost_usd là số nguyên 0 (như trước)",
    )
    line = (tmp_path / "runs.jsonl").read_text(encoding="utf-8").splitlines()[-1]
    check(
        contracts_io.valid(runs.RunRecord, json.loads(line)),
        "dòng runs.jsonl đúng hình dạng của schema",
    )
    check(
        list(json.loads(line)) == list(runs.RunRecord.model_fields),
        "khóa của dòng runs.jsonl theo thứ tự của schema",
    )

    log = tmp_path / "review.jsonl"
    state = ProxyState(None, review=False, log_path=log, run_id="r1")
    state.log(
        {
            "ts": time.time(),
            "status": "changed",
            "source_key": "k",
            "draft": "a",
            "final": "b",
            "src_chars": 3,
        }
    )
    state.log(
        {
            "ts": time.time(),
            "status": "rejected",
            "reason": "mất số",
            "source_key": "k",
            "draft": "a",
            "edited": "c",
        }
    )
    state.log(
        {
            "ts": time.time(),
            "status": "items",
            "items": [{"src_chars": 3, "has_digit": False, "changed": True}],
        }
    )
    lines = [json.loads(x) for x in log.read_text(encoding="utf-8").splitlines()]
    check(
        len(lines) == 3 and all(contracts_io.valid(review.ReviewLine, x) for x in lines),
        "dòng review.jsonl đúng hình dạng của schema",
    )
    no_run = ProxyState(None, review=False, log_path=tmp_path / "proxy.jsonl")  # the `proxy` command: no run_id
    no_run.log(
        {
            "ts": time.time(),
            "status": "changed",
            "source_key": "k",
            "draft": "a",
            "final": "b",
        }
    )
    check(
        json.loads((tmp_path / "proxy.jsonl").read_text(encoding="utf-8"))["run_id"] is None,
        "lệnh proxy vẫn ghi được dòng có run_id null (lý do review.jsonl dựng tay)",
    )

    out = io.StringIO()
    progress = Progress(jsonl=True, out=out)
    progress.stage("translate", "Dịch")
    progress.progress("translate", 100, 3, 3)
    progress.callback("glossary")(1, 2)
    progress.error("lỗi", tmp_path / "run.log")
    progress.done(json.loads((CORPUS / "result" / "ok.json").read_text(encoding="utf-8")))
    events = [json.loads(x) for x in out.getvalue().splitlines()]
    check(
        len(events) == 5 and all(contracts_io.valid(progress_event.TranslateEvent, e) for e in events),
        "luồng --progress-json đúng hình dạng của schema",
    )
    check(
        type(events[0]["cost_usd"]) is float and type(events[1]["percent"]) is int,
        "sự kiện giữ kiểu số như trước (0.0 khi chưa có nguồn tiền, percent 100 nguyên)",
    )


def test_overrides_one_broken_item(check, tmp_path: Path) -> None:
    items = {
        "p1-01-aaaaaa": {
            "source_key": "k1",
            "src_text": "Alpha {v1}",
            "translation": " Anpha {v1} ",
        },
        "p1-02-bbbbbb": {"source_key": "k2", "src_text": "Beta"},  # missing translation
        "p1-03-cccccc": {
            "source_key": "k3",
            "translation": "Gamma",
        },  # missing src_text: the core does not use it, still applied
        "p1-04-dddddd": "không phải đối tượng",
        "p1-05-eeeeee": {"source_key": 5, "src_text": "x", "translation": "y"},
        "p1-06-ffffff": {
            "source_key": "k6",
            "src_text": "Delta {v1}",
            "translation": "Đenta",
        },  # lost placeholder: the guard rejects it
        "p1-07-gggggg": {
            "source_key": "k7",
            "src_text": "Eta",
            "translation": "Êta",
            "extra": True,
        },  # unknown key is ignored
    }
    (tmp_path / edits.OVERRIDES_FILE).write_text(json.dumps({"version": 1, "items": items}, ensure_ascii=False), encoding="utf-8")
    sources = {"k1": "Alpha {v1}", "k6": "Delta {v1}"}
    accepted, rejected = edits.load_overrides(tmp_path, sources)
    check(
        accepted == {"k1": "Anpha {v1}", "k3": "Gamma", "k7": "Êta"},
        f"các override khác vẫn được áp ({accepted})",
    )
    want = [
        {"id": "p1-02-bbbbbb", "reason": "mục sai dạng"},
        {"id": "p1-04-dddddd", "reason": "mục sai dạng"},
        {"id": "p1-05-eeeeee", "reason": "mục sai dạng"},
        {"id": "p1-06-ffffff", "reason": override_problem("Delta {v1}", "Đenta")},
    ]
    check(
        rejected == want and want[-1]["reason"],
        f"mục hỏng có trong override_rejected với lý do như trước ({rejected})",
    )
    check(
        edits.ids_by_key(tmp_path)
        == {
            "k1": "p1-01-aaaaaa",
            "k2": "p1-02-bbbbbb",
            "k3": "p1-03-cccccc",
            "k6": "p1-06-ffffff",
            "k7": "p1-07-gggggg",
        },
        "ids_by_key bỏ mục không có source_key chuỗi",
    )
    accepted, rejected = edits.load_overrides(tmp_path)
    check(
        "k6" in accepted and len(rejected) == 3,
        "không có chữ nguồn thì chỉ kiểm hình dạng, chốt chặn không chạy",
    )


def test_annotate_one_broken_highlight(check, tmp_path: Path) -> None:
    good = {
        "id": "h1",
        "paragraph_id": "",
        "side": "src",
        "page": 1,
        "color": "yellow",
        "rects": [[0.1, 0.1, 0.5, 0.2]],
        "text": "x",
        "offset": -1,
        "created_at": "2026-11-20T09:15:00.000Z",
    }
    highlights = [
        good,
        {**good, "id": "h2", "color": "pink"},
        {**good, "id": "h3", "page": True},
        "không phải đối tượng",
        {
            **good,
            "id": "h5",
            "page": 2,
            "text": 42,
            "note": "ghi chú",
            "rects": [[0.1, 0.1, 0.5], [0.2, 0.2, 0.6, 0.3]],
        },  # text has the wrong type (not read), one broken box
        {**good, "id": "h6", "color": None},
    ]
    notes_path = tmp_path / "notes.json"
    notes_path.write_text(
        json.dumps({"version": 2, "highlights": highlights}, ensure_ascii=False),
        encoding="utf-8",
    )
    report = annotate.annotate(PDF, notes_path, "src", tmp_path / "out.pdf")
    check(
        report["annotations"] == 2,
        f"highlight hỏng bị bỏ, các highlight khác vẫn được vẽ ({report})",
    )
    check(
        report["skipped"]
        == [
            {
                "id": "h2",
                "reason": "màu 'pink' không hợp lệ (cần yellow, blue, red, green)",
            },
            {"id": "h3", "reason": "trang True ngoài tài liệu"},
            {"id": "#3", "reason": "mục sai dạng"},
            {
                "id": "h6",
                "reason": "màu None không hợp lệ (cần yellow, blue, red, green)",
            },
        ],
        f"lý do bỏ như trước ({report['skipped']})",
    )
    check(
        set(annotate.COLORS) == set(get_args(notes.HighlightColor.model_fields["root"].annotation)),
        "màu của annotate đúng các màu của schema",
    )


def test_memory_drops_broken_items(check, tmp_path: Path) -> None:
    path = tmp_path / "translations.json"
    items = {
        "a": {"src": "A", "out": "Á"},
        "b": {"src": "B"},
        "c": "chuỗi",
        "d": {"src": 1, "out": "x"},
        "e": {"src": "E", "out": "Ê", "extra": [1]},
        "f": {"src": "F", "out": None},
    }
    path.write_text(
        json.dumps(
            {"version": 1, "model": "m", "source_lang": "en", "items": items},
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )
    mem = TranslationMemory(path)
    check(
        mem.load() and sorted(mem.sources()) == ["a", "e"] and mem.get("e") == "Ê",
        "bộ nhớ dịch bỏ từng mục hỏng, giữ mục đúng (kể cả mục có khóa lạ)",
    )
    mem.save(force=True)
    check(
        json.loads(path.read_text(encoding="utf-8"))["items"] == {"a": items["a"], "e": items["e"]},
        "ghi lại chỉ còn mục đúng, khóa lạ của mục được giữ",
    )
    broken = TranslationMemory(tmp_path / "x.json")
    broken.path.write_bytes((CORPUS / "translations" / "readable" / "one-broken-item.json").read_bytes())
    check(
        broken.load() and sorted(broken.sources()) == ["11aaaaaaaaaaaaaa", "12aaaaaaaaaaaaaa"],
        "corpus readable: mục hỏng bị bỏ, hai mục kia còn",
    )


def _assist_events(lines: list[str]) -> list[dict]:
    events: list[dict] = []

    async def emit(event: dict) -> None:
        events.append(event)

    async def go() -> None:
        a = assist.Assistant(emit)
        for line in lines:
            await a.handle_line(line)
            await asyncio.gather(*a.tasks.values(), return_exceptions=True)

    asyncio.run(go())
    return events


def test_readers_on_readable_and_invalid_corpus(check, tmp_path: Path) -> None:
    def overrides_of(path: Path):
        (tmp_path / edits.OVERRIDES_FILE).write_bytes(path.read_bytes())
        return edits.load_overrides(tmp_path)

    both = {
        "3f9a1c0d2b4e6f70": "Định tuyến thưa {v1} giảm chi phí.",
        "77ab02e1c3d5f709": "Kết quả",
    }
    check(
        overrides_of(CORPUS / "overrides/readable/one-broken-item.json")
        == (
            {"77ab02e1c3d5f709": "Kết quả"},
            [{"id": "p1-02-3f9a1c", "reason": "mục sai dạng"}],
        ),
        "overrides readable: mục thiếu translation bị từ chối, mục kia được áp",
    )
    check(
        overrides_of(INVALID / "overrides/items-array.json") == ({}, []),
        "overrides items là mảng: không có override",
    )
    for name in ("missing-src-text", "unknown-key", "version-string"):
        check(
            overrides_of(INVALID / f"overrides/{name}.json") == (both, []),
            f"overrides {name}: vẫn áp cả hai (lõi không kiểm src_text, khóa lạ, version)",
        )

    def applied_of(path: Path):
        (tmp_path / edits.APPLIED_FILE).write_bytes(path.read_bytes())
        return edits.load_applied(tmp_path)

    check(
        applied_of(CORPUS / "glossary-user-applied/readable/one-broken-item.json")
        == {
            "routing": ("routing", "định tuyến"),
            "sparse routing": ("Sparse routing", "định tuyến thưa"),
        },
        "glossary-user-applied readable: mục thiếu target bị bỏ",
    )
    check(
        applied_of(INVALID / "glossary-user-applied/array.json") == {}
        and applied_of(INVALID / "glossary-user-applied/item-string.json") == {},
        "glossary-user-applied sai dạng: rỗng",
    )
    (tmp_path / edits.APPLIED_FILE).write_text(json.dumps({"n": {"source": 7, "target": None}}), encoding="utf-8")
    check(
        edits.load_applied(tmp_path) == {"n": ("7", "None")},
        "load_applied vẫn nhận giá trị không phải chuỗi (đổi bằng str), không chặt hơn trước",
    )

    for name in ("items-array", "version-string"):
        mem = TranslationMemory(tmp_path / f"{name}.json")
        mem.path.write_bytes((INVALID / f"translations/{name}.json").read_bytes())
        check(not mem.load() and len(mem) == 0, f"translations {name}: cả file bị bỏ")

    def map_of(path: Path):
        (tmp_path / parmap.FILE_NAME).write_bytes(path.read_bytes())
        return parmap.read_map(tmp_path)

    check(
        map_of(CORPUS / "paragraphs/readable/one-broken-record.json") is not None,
        "paragraphs readable: read_map không kiểm từng đoạn",
    )
    for name, readable in (
        ("page-zero", True),
        ("unknown-kind", True),
        ("paragraphs-object", False),
        ("version-string", False),
    ):
        check(
            (map_of(INVALID / f"paragraphs/{name}.json") is not None) == readable,
            f"paragraphs {name}: read_map {'đọc' if readable else 'trả None'} như trước",
        )

    paragraph_map = CORPUS / "paragraphs/current.json"
    missing_rect = {"id": "h2", "reason": "không có hình chữ nhật hay đoạn tương ứng"}
    off_doc = [
        {"id": "h3", "reason": "trang 3 ngoài tài liệu"},
        {"id": "h4", "reason": "trang 3 ngoài tài liệu"},
    ]
    want = {
        "fractional-page": (0, [{"id": "h1", "reason": "trang 1.5 ngoài tài liệu"}]),
        "missing-created-at": (1, []),
        "negative-page": (0, [{"id": "h1", "reason": "trang -1 ngoài tài liệu"}]),
        "offset-below-minus-one": (1, []),
        "three-number-box": (
            0,
            [{"id": "h1", "reason": "không có hình chữ nhật hay đoạn tương ứng"}],
        ),
        "unknown-color": (
            0,
            [
                {
                    "id": "h1",
                    "reason": "màu 'purple' không hợp lệ (cần yellow, blue, red, green)",
                }
            ],
        ),
        "unknown-key": (1, []),
        "unknown-side": (
            0,
            [{"id": "h1", "reason": "không có hình chữ nhật hay đoạn tương ứng"}],
        ),
        "unknown-top-key": (1, []),
    }
    for name, (drawn, first) in want.items():
        report = annotate.annotate(
            PDF,
            INVALID / f"notes/{name}.json",
            "src",
            tmp_path / "a.pdf",
            map_path=paragraph_map,
        )
        check(
            report == {"annotations": drawn, "skipped": [*first, missing_rect, *off_doc]},
            f"notes {name}: annotate như trước ({report})",
        )
    report = annotate.annotate(
        PDF,
        CORPUS / "notes/readable/one-broken-item.json",
        "src",
        tmp_path / "a.pdf",
        map_path=paragraph_map,
    )
    check(
        report == {"annotations": 1, "skipped": [missing_rect, *off_doc]},
        "notes readable: text sai kiểu vẫn vẽ (annotate không đọc text)",
    )
    for path in (
        INVALID / "notes/version-string.json",
        CORPUS / "notes/readable/v1.json",
    ):
        try:
            annotate.annotate(PDF, path, "src", tmp_path / "a.pdf")
            check(False, f"notes {path.name}: annotate từ chối cả file")
        except annotate.AnnotateError:
            check(True, f"notes {path.name}: annotate từ chối cả file")

    def assist_of(path: Path) -> list[dict]:
        return _assist_events(path.read_text(encoding="utf-8").splitlines())

    check(
        assist_of(INVALID / "assist-request/id-too-long.jsonl") == [{"type": "error", "message": "Request thiếu id"}],
        "assist id quá 100 ký tự: lỗi thiếu id",
    )
    check(
        assist_of(INVALID / "assist-request/missing-id.jsonl") == [{"type": "error", "message": "Request thiếu id"}],
        "assist thiếu id: lỗi thiếu id",
    )
    started = {
        "id": "q1",
        "event": {"type": "RUN_STARTED", "threadId": assist.thread_id_of("/data/papers/sparse-routing-vi"), "runId": "q1"},
    }
    check(
        assist_of(INVALID / "assist-request/unknown-mode.jsonl")
        == [started, {"id": "q1", "event": {"type": "RUN_ERROR", "message": "mode phải là explain hoặc chat", "code": "bad_request"}}],
        "assist mode lạ: run mở rồi lỗi mode",
    )
    check(
        assist_of(INVALID / "assist-request/unknown-type.jsonl")
        == [{"id": "q1", "event": {"type": "RUN_ERROR", "message": "type phải là ask hoặc cancel", "code": "bad_request"}}],
        "assist type lạ: lỗi type, không mở run",
    )
    every = [
        e
        for name in ("id-too-long", "missing-id", "unknown-mode", "unknown-type")
        for e in assist_of(INVALID / f"assist-request/{name}.jsonl")
    ]
    check(
        all(contracts_io.valid(assist_event.AssistEvent, e) for e in every),
        "sự kiện lỗi của assist đúng hình dạng của schema",
    )
    check(
        all(type(AG_UI.validate_python(e["event"])).__name__ in ("RunStartedEvent", "RunErrorEvent") for e in every if "event" in e),
        "sự kiện của câu hỏi là sự kiện AG-UI hợp lệ",
    )


AG_UI = TypeAdapter(Event)


def test_assist_event_corpus_is_ag_ui(check) -> None:
    lines = [line for path in sorted((CORPUS / "assist-event").glob("*.jsonl")) for line in values(path)]
    runs = [line for line in lines if "event" in line]
    check(len(runs) > 5, "corpus có sự kiện của câu hỏi")
    for line in runs:
        try:
            AG_UI.validate_python(line["event"])
            check(True, f"{line['event']['type']} của {line['id']} qua ag_ui.core")
        except ValueError as e:
            check(False, f"{line} không qua ag_ui.core ({e})")
    thread = assist.thread_id_of("/data/papers/sparse-routing-vi")
    usage = {"prompt_tokens": 812, "completion_tokens": 96, "cost_usd": 0.00031, "billing": "api"}
    built = [
        assist.run_line("q1", RunStartedEvent(thread_id=thread, run_id="q1")),
        assist.run_line("q1", TextMessageContentEvent(message_id="q1.answer", delta="Định tuyến ")),
        assist.run_line("q1", RunFinishedEvent(thread_id=thread, run_id="q1", result={"usage": usage})),
        assist.run_error("q3", "Explain cần selection", assist.BAD_REQUEST),
        assist.run_line("q4", RunErrorEvent(message="Đã dừng theo yêu cầu", code=assist.CANCELLED)),
    ]
    for line in built:
        check(line in lines, f"core dựng đúng dòng corpus {json.dumps(line, ensure_ascii=False)[:80]}")
    invalid = [line for path in sorted((INVALID / "assist-event").glob("*.jsonl")) for line in values(path)]
    check(
        not any(contracts_io.valid(assist_event.AssistEvent, line) for line in invalid),
        "corpus-invalid/assist-event: phong bì sai bị schema từ chối",
    )


def test_assist_unknown_keys(check, tmp_path: Path) -> None:
    out = tmp_path / "doc-vi"
    out.mkdir()
    line = json.loads((CORPUS / "assist-request/unknown-key.jsonl").read_text(encoding="utf-8"))
    req = {
        **line,
        "out_dir": str(out),
        "mode": "chat",
        "messages": [{"role": "user", "content": "Hỏi?", "lạ": 1}],
    }
    messages = assist.build_messages(req)
    check(
        [m["role"] for m in messages] == ["system", "user"] and messages[1] == {"role": "user", "content": "Hỏi?"},
        "request và message có khóa lạ vẫn dựng được messages",
    )
    events = _assist_events(
        [
            json.dumps({"id": "z", "type": "cancel", "lạ": True}),
            json.dumps({**req, "id": "q6", "model": 5}),
        ]
    )
    check(
        [e["event"]["type"] for e in events] == ["RUN_STARTED", "RUN_ERROR"]
        and events[-1] == {"id": "q6", "event": {"type": "RUN_ERROR", "message": "model không hợp lệ", "code": "bad_request"}},
        f"cancel có khóa lạ không báo lỗi; request sau vẫn được xử lý ({events})",
    )
