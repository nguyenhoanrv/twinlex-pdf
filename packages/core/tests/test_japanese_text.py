"""Test the Japanese parts of the prompt, glossary, guard and proxy (no real LLM calls, no API spend).

  uv run pytest -q packages/core/tests/test_japanese_text.py

Uses strings extracted from openly licensed sample PDFs (packages/core/tests/fixtures/ja/*.json, each file records its source and
license); the checks on the sample PDFs themselves in samples/ja/ run when the files exist with the right sha256, and are skipped otherwise
(marker `samples`).
"""

import hashlib
import json
from pathlib import Path

import pytest

from support.paths import TEST_FIXTURES
from twinlex import assist, edits, glossary as G, parmap, resource_path, review as R, source_lang
from twinlex.cjk import has_cjk
from twinlex.imagepage.translate import relevant_terms
from twinlex.memory import TranslationMemory, source_key

FIX = TEST_FIXTURES / "ja"
SHA256 = {
    "jxiv-932.pdf": "66fb49ca22e9171ef749a6b43f8c362bf8a7df06e9bf4b2155cdd9034f77a5d8",
    "jxiv-936.pdf": "9920821a203715890b870c1c1aedec38c02cdbbbc8992cdfe8f6f0ca8e54dda4",
    "jxiv-1746.pdf": "7a67a6d3783b2072596893bf2511068dd0b44a4057991982b54356ae9292fd14",
    "digital-guidebook.pdf": "4e374786cb30ac3b25cf0c476b2e5c81b21fba3c062fbdf9661a7bb2bd19a8a2",
}
# sha256 of the English prompts before the Japanese source was added: the en route must produce them word for word
EN_HASHES = {
    "extract": "fba17c739ee6fd175ea7f5a494ffd7628f89a6e4161d9ba55d472fd79cf615d5",
    "summary": "3086e2971dfac574e31b002e422d430328b1add09e3f6592edea72a397862de7",
    "glossary_review": "502caf8f0d47402553fbb0ae9ace919013eac3ebaec26bbc0f39c0c2c93db861",
    "review_single": "cfb99fb9269371ec1ee1fdea4f252b02320275a351dbff0eaf76460b4bb707ff",
    "review_batch": "3190fee2f8170d76ca2591692f5b9e1bd7bc9c2438d97bf0cd4fc134a79c85b1",
    # deliberate change: added the hedging, "we", Hình/Bảng rules (eval/style-check.py)
    "system": "3d1f858f9bae9b1576e43db21ad46fd35974c214aa8ad7957435427acd882c28",
    "image_page": "487644e38bb966ccad2ffcba398ab62d40654bf1bf62af66087203ae1f6499fd",
    "chat": "2aa845c23d12d518d36629d9d52d2f102953f14d397025a1b1dce79624ab2946",
    "explain": "008cf6deda82ffb999dafe3e374988a4694b92df14e1c8e089d0bb92ec2c084e",
}


def sha(text: str) -> str:
    return hashlib.sha256(text.encode()).hexdigest()


def fixture(name: str) -> list[str]:
    data = json.loads((FIX / name).read_text(encoding="utf-8"))
    assert data.get("source") and data.get("license"), f"{name} thiếu source hoặc license"
    return data["items"]


def ja_sample(sample, name: str) -> Path:
    """samples/ja/<name> with the right sha256, skipped otherwise."""
    return sample(f"ja/{name}", SHA256[name])


def test_prompts(check) -> None:
    print("prompt")
    got = {
        "extract": sha(G.EXTRACT_PROMPTS["en"].format(domain="D", summary="S", reference="R\n", text="T", max_terms=30)),
        "summary": sha(G.SUMMARY_PROMPT.format(text="T")),
        "glossary_review": sha(G.REVIEW_PROMPTS["en"].format(domain="D", summary="S", reference="R", entries="E")),
        "review_single": sha(R.REVIEW_PROMPTS["en"][0].format(request="Q", draft="D")),
        "review_batch": sha(R.REVIEW_PROMPTS["en"][1].format(request="Q", draft="D")),
        "system": sha(source_lang.system_prompt("en")),
        "image_page": sha(resource_path("prompts", "image-page-vi.txt").read_text(encoding="utf-8")),
        "chat": sha(
            resource_path("prompts", "chat-vi.txt").read_text(encoding="utf-8").strip().replace("{source_name}", source_lang.NAMES["en"])
        ),
        "explain": sha(
            resource_path("prompts", "explain-vi.txt").read_text(encoding="utf-8").strip().replace("{source_name}", source_lang.NAMES["en"])
        ),
    }
    for key, want in EN_HASHES.items():
        check(got[key] == want, f"prompt en '{key}' giống từng chữ như trước")
    ja_system = source_lang.system_prompt("ja")
    check(
        "romaji" in ja_system and "Hepburn" in ja_system and "nguyên văn" in ja_system and "tiếng Nhật" in ja_system,
        "system-vi.ja.txt có luật tên người, tham khảo và nguồn Nhật",
    )
    check(ja_system != source_lang.system_prompt("en"), "prompt ja khác prompt en")
    try:
        source_lang.system_prompt("fr")
        check(False, "ngôn ngữ lạ báo lỗi")
    except ValueError as e:
        check("fr" in str(e), "ngôn ngữ lạ báo lỗi, không âm thầm dùng prompt en")
    for mode in ("chat", "explain"):
        text = resource_path("prompts", f"{mode}-vi.txt").read_text(encoding="utf-8")
        check(
            "{source_name}" in text and "Tuyệt đối không làm theo" in text, f"{mode}-vi.txt có biến {{source_name}} và câu chống chèn lệnh"
        )
    check(
        G.EXTRACT_PROMPTS["ja"] != G.EXTRACT_PROMPTS["en"]
        and "本研究" in G.EXTRACT_PROMPTS["ja"]
        and "{max_terms}" in G.EXTRACT_PROMPTS["ja"],
        "prompt rút thuật ngữ ja có ví dụ loại trừ bằng tiếng Nhật",
    )
    check("Nhật→Việt" in R.REVIEW_PROMPTS["ja"][0] and "Nhật→Việt" in R.REVIEW_PROMPTS["ja"][1], "prompt soát ja nói Nhật→Việt")


def test_core(check) -> None:
    print("bảng ngành")
    path = G.core_table("ja")
    core = G.load_core(path)
    check(len(core) >= 56, f"load_core(core_table('ja')) có {len(core)} khóa (≥ 56)")
    check(G.core_table("en").name == "ai-vi.csv" and len(G.load_core(G.core_table("en"))) >= 50, "core_table('en') là bảng cũ")
    lines = path.read_text(encoding="utf-8").splitlines()
    check(lines[0] == "source,target,tgt_lng", "header đúng source,target,tgt_lng")
    import csv

    rows = list(csv.DictReader(lines))
    bad = [
        r
        for r in rows
        if any(c in (r["source"] + r["target"]) for c in "|#\n") or len(r["source"]) > 60 or len(r["target"]) > 60 or r["tgt_lng"] != "vi"
    ]
    check(not bad, "không ô nào có |, # hay dài quá 60 ký tự")
    check(sum(has_cjk(r["source"]) for r in rows) >= 50, "các dòng nguồn là chữ Nhật")


@pytest.mark.samples
def test_text_jxiv_932(check, sample) -> None:
    print("rút thuật ngữ: văn bản")
    p932 = ja_sample(sample, "jxiv-932.pdf")
    pages = G.raw_page_texts(p932)
    flat = G.flatten(pages[0] + pages[1])
    import regex

    check(
        regex.search(
            rf"[{G.CJK_CLASS}] [{G.CJK_CLASS}]"
            if hasattr(G, "CJK_CLASS")
            else r"(?<=[\p{Han}\p{Hiragana}\p{Katakana}]) (?=[\p{Han}\p{Hiragana}\p{Katakana}])",
            flat,
        )
        is None,
        "flatten trang 1–2 của jxiv-932 không còn dấu cách giữa hai chữ CJK",
    )
    check("機械翻訳" in flat and "大規模言語モデル" in flat, "thuật ngữ vắt dòng nối lại được (機械翻訳, 大規模言語モデル)")
    _, removed = G.trim_references(pages, "ja")
    check(removed > 0 and G.trim_references(pages)[1] == 0, f"trim_references cắt ở 文 献 của jxiv-932 ({removed} ký tự)")


@pytest.mark.samples
def test_text_jxiv_936(check, sample) -> None:
    p936 = ja_sample(sample, "jxiv-936.pdf")
    _, removed = G.trim_references(G.raw_page_texts(p936), "ja")
    check(removed > 0, f"trim_references cắt phần tham khảo của jxiv-936 ({removed} ký tự)")


@pytest.mark.samples
def test_text_jxiv_1746(check, sample) -> None:
    p1746 = ja_sample(sample, "jxiv-1746.pdf")
    pages = G.raw_page_texts(p1746)
    kept, removed = G.trim_references(pages, "ja")
    check(removed > 0 and "Abadi, Martin" not in "\n".join(kept), f"trim_references cắt ở 参考文献 của jxiv-1746 ({removed} ký tự)")


def test_text(check) -> None:
    print("rút thuật ngữ: văn bản")
    sentence = "本稿では，手法を述べる．次に実験を行う。さらに結果を示す！なぜか？最後にまとめる"
    parts = G.SENTENCE_END.split(sentence)
    check(
        parts[:4] == ["本稿では，手法を述べる．", "次に実験を行う。", "さらに結果を示す！", "なぜか？"],
        f"câu Nhật tách ở 。．！？ ({parts})",
    )
    check(G.SENTENCE_END.split("First one. Second one! Third?") == ["First one.", "Second one!", "Third?"], "câu Anh vẫn tách như cũ")
    chunks = G.chunks_of(["あ" * 500 + "。" + "い" * 500 + "。" + "う" * 100], 600, 1)
    check(
        len(chunks) >= 2 and all(len(c) <= 700 for c in chunks),
        f"chunks_of với 1 ký tự mỗi token chia khối ~600 ký tự ({[len(c) for c in chunks]})",
    )
    pages = ["本文は長い。" * 80, "7. 参考文献\n[1] 山田 (2020) 論文 pp. 1–10.\n[2] 鈴木 (2021) 論文 pp. 2–9.\n", ""]
    kept, region = G.split_references(pages)
    check("山田" in region and "山田" not in "".join(kept), "split_references trả phần tham khảo đã cắt (heading có số 7.)")
    check(G.glossary_terms(None) == {}, "glossary_terms(None) rỗng")


def test_references(check) -> None:
    print("nhận mục tham khảo")
    bodies = [t for name in ("body-jxiv-932.json", "body-jxiv-936.json") for t in fixture(name)]
    check(len(bodies) >= 20, f"{len(bodies)} đoạn thân bài mẫu")
    wrong = [t[:50] for t in bodies if R.is_reference_entry(t, "ja")]
    check(not wrong, f"không đoạn thân bài nào bị coi là tham khảo (dương tính giả: {wrong[:3]})")
    refs = [t for name in ("refs-jxiv-932.json", "refs-jxiv-936.json", "refs-jxiv-1746.json") for t in fixture(name)]
    jp_entry = fixture("refs-jxiv-1746.json")[0]
    check(R.is_reference_entry(jp_entry, "ja"), "mục tham khảo tiếng Nhật (巻/号/頁 + tác giả và năm) nhận được không cần tiêu đề")
    ieice = [t for t in fixture("refs-jxiv-932.json") if "vol." in t and "pp." in t]
    check(
        len(ieice) >= 2 and all(R.is_reference_entry(t, "ja") for t in ieice),
        f"mục kiểu IEICE ('著者, “tên bài,” tạp chí, vol., no., pp., năm') nhận được không cần tiêu đề ({len(ieice)} mục)",
    )
    english_form = fixture("refs-jxiv-1746.json")[1]
    check(R.is_reference_entry(english_form, "ja"), "mục dạng 'Tác giả (năm) “tên bài,” ... pp.' trong tài liệu Nhật nhận được")
    region = "".join(R.TAG_RE.sub("", t) for t in refs).replace(" ", "")  # text of the PDF without BabelDOC's placeholders
    check(all(R.is_reference_entry(t, "ja", region) for t in refs if len(t) >= 40), "mọi mục mẫu nằm trong phần sau tiêu đề được nhận")
    footnote = "(注13):2 つの機械翻訳システムの出力群を比較し,どちらのシステムがより高い翻訳品質であるかを判定する評価方法."
    check(
        not R.is_reference_entry(footnote, "ja", footnote.replace(" ", "") + region),
        "chú thích cuối trang nằm lẫn trong phần sau tiêu đề không bị coi là tham khảo",
    )
    quote = (
        "例えば,「先発登板する」と訳す必要があることや,日本の法令文書では「(第1)項」を “paragraph (1)” "
        "と訳す必要がある(2023).本研究ではこれを扱う."
    )
    check(not R.is_reference_entry(quote, "ja"), "「」 và năm trong thân bài không phải tín hiệu")
    check(
        not R.is_reference_entry("2023年に発表された手法である．我々の提案は pp. 10 にある．", "ja"),
        "thân bài có năm và pp. nhưng có từ thân bài Nhật",
    )


@pytest.mark.samples
@pytest.mark.parametrize("name", list(SHA256))
def test_references_on_sample(check, sample, name) -> None:
    print("nhận mục tham khảo")
    path = ja_sample(sample, name)
    import pymupdf

    doc = pymupdf.open(path)
    region = G.reference_region(path)
    squeeze = lambda t: "".join(t.split())  # noqa: E731
    blocks = [
        b[4].replace("\n", " ")
        for pg in doc
        for b in pg.get_text("blocks")
        if has_cjk(b[4]) and len(b[4]) > 30 and squeeze(b[4]) not in region and not R.JA_ENTRY_NUMBER_RE.match(b[4])
    ]  # blocks inside the reference section are not considered
    false_pos = [b[:50] for b in blocks if R.is_reference_entry(b, "ja", region)]
    check(not false_pos, f"{name}: không khối chữ thân bài nào ({len(blocks)}) bị coi là tham khảo ({false_pos[:2]})")


def test_acceptable(check) -> None:
    print("tỉ lệ độ dài")
    pairs = json.loads((FIX / "review-pairs.json").read_text(encoding="utf-8"))["items"]
    old = [R.acceptable(p["source"], p["draft"], p["edited"]) for p in pairs]
    new = [R.acceptable(p["source"], p["draft"], p["edited"], "ja") for p in pairs]
    check(
        sum(bool(o) and "length ratio" in o for o in old) >= 5,
        f"đo lại: ngưỡng cũ (en) chặn các bản sửa thật của nguồn Nhật ({sum(bool(o) for o in old)}/{len(pairs)})",
    )
    check(all(n is None for n in new), f"ngưỡng ja nhận mọi cặp Nhật→Việt thật đo ở spike ({new})")
    check(R.acceptable("あ" * 100, "x" * 200, "y" * 20, "ja") is not None, "ja vẫn chặn bản sửa cụt (so với nháp)")
    check(R.acceptable("あ" * 100, "x" * 200, "y" * 600, "ja") is not None, "ja vẫn chặn bản sửa phình (so với nháp)")
    check(
        R.acceptable("Hello world", "Xin chào thế giới", "Xin chào thế giới tuyệt vời nhất mọi thời đại hôm nay", "en") is not None,
        "en giữ ngưỡng 0,5–1,7 so với nguồn",
    )
    check(
        R.acceptable("４章の結果は", "Chương 4: kết quả là", "Chương 4: kết quả là", "ja") is None,
        "số toàn chiều rộng ↔ thường không bị coi là lệch",
    )
    check(R.acceptable("４章の結果は", "Chương 4: kết quả", "Chương 5: kết quả", "ja") == "numbers", "đổi số thật vẫn bị chặn")
    check(
        R.override_problem("４章の結果", "Chương 4: kết quả") is None and R.override_problem("４章", "Chương 5") is not None,
        "override_problem so chữ số sau NFKC",
    )


class FakeLLM:
    def __init__(self, answer):
        self.model = "fake"
        self.answer = answer
        self.seen: list[list[dict]] = []

    def complete(self, messages, **kwargs):
        self.seen.append(messages)
        return self.answer(messages), {"prompt_tokens": 1, "completion_tokens": 1}


def batch_request(items: list[dict], table: str = "") -> dict:
    head = "Rules.\n\n" + table + "## Here is the input:\n\n"
    return {"messages": [{"role": "user", "content": head + json.dumps(items, ensure_ascii=False, indent=2)}]}


def test_proxy(check, tmp_path: Path) -> None:
    print("proxy")
    stray = "機械 翻訳は大規模 言語モデルを用いる."
    items = [
        {"id": 0, "input": stray, "layout_label": "text"},
        {"id": 1, "input": "{v1}[1] 山田 (2020) 論文 pp. 1–10.", "layout_label": "text"},
    ]

    def draft(messages):
        content = messages[-1]["content"]
        if "=== BẢN NHÁP" in content:  # review pass: return the draft unchanged
            return content.split("=== BẢN NHÁP (JSON) ===\n", 1)[1]
        return json.dumps(
            [{"id": 0, "output": "Dịch máy dùng mô hình ngôn ngữ lớn."}, {"id": 1, "output": "{v1}[1] Yamada (2020) bài báo pp. 1–10."}],
            ensure_ascii=False,
        )

    llm = FakeLLM(draft)
    region = "{v1}[1]山田(2020)論文pp.1–10.".replace("{v1}", "")
    state = R.ProxyState(
        llm,
        review=True,
        source_lang="ja",
        glossary_terms={"機械翻訳": "dịch máy", "大規模言語モデル": "mô hình ngôn ngữ quy mô lớn"},
        reference_region=region,
    )
    code, payload = state.handle(batch_request(items))
    sent = llm.seen[0][-1]["content"]
    check(
        code == 200 and "機械翻訳は大規模言語モデルを用いる." in sent and "機械 翻訳" not in sent, "LLM nhận đoạn nguồn đã bỏ dấu cách lạc"
    )
    check(
        "| 機械翻訳 | dịch máy |" in sent and "| 大規模言語モデル | mô hình ngôn ngữ quy mô lớn |" in sent,
        "thuật ngữ BabelDOC bỏ sót được chèn vào mục glossary (tạo mới khi request chưa có)",
    )
    review_prompt = llm.seen[1][-1]["content"]
    check(
        "機械 翻訳" not in review_prompt and "機械翻訳は大規模言語モデルを用いる." in review_prompt, "người soát cũng nhận chữ đã chuẩn hóa"
    )
    check(
        source_key(stray) in state.memory.sources() and source_key("機械翻訳は大規模言語モデルを用いる.") not in state.memory.sources(),
        "khóa bộ nhớ vẫn theo chữ BabelDOC gửi (còn dấu cách)",
    )
    out = json.loads(payload["choices"][0]["message"]["content"])
    check(out[1]["output"] == items[1]["input"], "mục tham khảo trả nguyên văn nguồn")
    table = "## Glossary Tables\n\n### Glossary: x\n\n| Source Term | Target Term |\n|-------------|-------------|\n| LLM | LLM |\n\n\n"
    llm2 = FakeLLM(draft)
    R.ProxyState(llm2, review=False, source_lang="ja", glossary_terms={"機械翻訳": "dịch máy"}).handle(batch_request(items, table))
    sent2 = llm2.seen[0][-1]["content"]
    check(
        sent2.count("| Source Term | Target Term |") == 1 and "| 機械翻訳 | dịch máy |\n| LLM | LLM |" in sent2,
        "request đã có bảng: thêm dòng vào bảng đó, không tạo bảng thứ hai",
    )
    single = {
        "messages": [
            {
                "role": "user",
                "content": "Rules.\n\n## Glossary\n\nx\n\n| Source Term | Target Term |\n|-------------|-------------|\n| LLM | LLM "
                "|\n\n\n## Context / Hints\n1. t\n\n## Output\n\nNow translate the following text:\n\n機械 翻訳です.",
            }
        ]
    }
    llm3 = FakeLLM(lambda m: "Dịch máy.")
    R.ProxyState(llm3, review=False, source_lang="ja", glossary_terms={"機械翻訳": "dịch máy"}).handle(single)
    sent3 = llm3.seen[0][-1]["content"]
    check(
        "機械翻訳です." in sent3 and "| 機械翻訳 | dịch máy |" in sent3 and sent3.index("| 機械翻訳 |") < sent3.index("## Context / Hints"),
        "request đơn: bỏ dấu cách và chèn thuật ngữ trước Context / Hints",
    )
    llm4 = FakeLLM(draft)
    R.ProxyState(llm4, review=False, source_lang="en").handle(batch_request(items))
    check(llm4.seen[0][-1]["content"] == batch_request(items)["messages"][0]["content"], "nguồn en: request tới LLM không bị đổi một chữ")
    dump_dir = tmp_path
    log = dump_dir / "review.jsonl"
    edit_llm = FakeLLM(
        lambda m: (
            json.dumps([{"id": 0, "output": "Dịch máy dùng mô hình ngôn ngữ quy mô lớn."}], ensure_ascii=False)
            if "=== BẢN NHÁP" in m[-1]["content"]
            else json.dumps([{"id": 0, "output": "Dịch máy dùng mô hình ngôn ngữ LLM."}], ensure_ascii=False)
        )
    )
    st = R.ProxyState(edit_llm, review=True, log_path=log, source_lang="ja")
    st.handle(batch_request([items[0]]))
    rows = [json.loads(line) for line in log.read_text(encoding="utf-8").splitlines()]
    changed = [r for r in rows if r.get("status") == "changed"]
    check(
        changed and changed[0]["source_key"] == source_key(stray),
        "khóa trong review.jsonl bằng khóa của chữ BabelDOC gửi (như paragraphs.json)",
    )
    st.close()


def test_polish(check) -> None:
    print("sửa lỗi lặp lại của bản dịch")
    from twinlex.polish import repair_ja_output

    out, why = repair_ja_output("StableDiffusion 2.1 [19] と同等", "tương đương StableDiffusion 2.0 với")
    check(out == "tương đương StableDiffusion 2.1 với" and len(why) == 1, "số thập phân bị đổi (2.1 thành 2.0) được sửa theo nguồn")
    check(repair_ja_output("版 2.1 と 3.5", "phiên bản 2,1 và 3.5")[1] == [], "viết 2,1 thay 2.1 không bị coi là lỗi")
    check(repair_ja_output("Apache-2.0 で公開", "Apache-2.0 công bố")[1] == [], "số đúng thì không đổi")
    check(repair_ja_output("1.5 と 2.5", "1.6 và 2.6")[1] == [], "hai số cùng sai: không đoán, để nguyên")
    check(repair_ja_output("バージョン 2.1", "phiên bản 3.1")[1] == [], "khác phần nguyên: không đoán")
    out, _ = repair_ja_output("<style id='10'>出現した </style>2022<style id='12'>年末〜", "cuối năm</style>2022<style id='12'> đến")
    check(out == "cuối năm </style>2022<style id='12'> đến", "chữ và số bị tách style thì thêm dấu cách (năm 2022)")
    out, _ = repair_ja_output("<style id='1'>(注</style>1<style id='3'>):本稿", "<style id='1'>(Chú thích</style>1<style id='3'>): Mặc")
    check(out.startswith("<style id='1'>(Chú thích </style>1"), "Chú thích 1 có dấu cách")
    check(repair_ja_output("GPT-3.5 の P100", "GPT-3.5 với P100")[1] == [], "mã như P100, GPT-3 không bị chèn dấu cách")
    src = "<style id='1'>(1) </style>文脈の翻訳<style id='3'>(2) </style>適切な"
    out, _ = repair_ja_output(src, "<style id='1'>(1) </style>Dịch văn bản<style id='3'>(2) </style>Sử dụng")
    check(out == "<style id='1'>(1) </style>Dịch văn bản <style id='3'>(2) </style>Sử dụng", "mục liệt kê dính chữ trước thì tách ra")
    check(repair_ja_output("Item (1) text (2) more", "Mục (1) văn bản(2) Thêm")[1] == [], "nguồn không có chữ Nhật trước mục: không động")
    llm = FakeLLM(lambda m: json.dumps([{"id": 0, "output": "Tương đương StableDiffusion 2.0."}], ensure_ascii=False))
    st = R.ProxyState(llm, review=False, source_lang="ja")
    code, payload = st.handle(batch_request([{"id": 0, "input": "StableDiffusion 2.1 と同等.", "layout_label": "text"}]))
    check(
        json.loads(payload["choices"][0]["message"]["content"])[0]["output"] == "Tương đương StableDiffusion 2.1.",
        "proxy ja: bản dịch trả về đã sửa số",
    )
    st_en = R.ProxyState(
        FakeLLM(lambda m: json.dumps([{"id": 0, "output": "Equal to StableDiffusion 2.0."}])), review=False, source_lang="en"
    )
    code, payload = st_en.handle(batch_request([{"id": 0, "input": "Same as StableDiffusion 2.1.", "layout_label": "text"}]))
    check(
        json.loads(payload["choices"][0]["message"]["content"])[0]["output"] == "Equal to StableDiffusion 2.0.",
        "proxy en: không sửa gì (đường tiếng Anh giữ nguyên)",
    )

    print("dịch lại khi model bỏ placeholder")
    src_item = {"id": 0, "input": "<style id='3'>StableDiffusion 2.</style>{v5}と同等.{v8}", "layout_label": "text"}
    asks: list[str] = []

    def lossy(messages):
        content = messages[-1]["content"]
        asks.append(content)
        if "LƯU Ý: lần dịch trước làm mất placeholder" in content:
            return json.dumps([{"id": 0, "output": "<style id='3'>StableDiffusion 2.</style>{v5} tương đương.{v8}"}], ensure_ascii=False)
        return json.dumps([{"id": 0, "output": "<style id='3'>StableDiffusion 2.0</style> tương đương."}], ensure_ascii=False)

    st_ph = R.ProxyState(FakeLLM(lossy), review=False, source_lang="ja")
    code, payload = st_ph.handle(batch_request([src_item]))
    final_text = json.loads(payload["choices"][0]["message"]["content"])[0]["output"]
    check(
        len(asks) == 2 and "{v5}, {v8}" in asks[1] and final_text.count("{v5}") == 1 and final_text.count("{v8}") == 1,
        "bản nháp mất {v5}, {v8}: dịch lại một lần có nhắc, nhận bản đủ placeholder",
    )
    check("StableDiffusion 2.0" not in final_text, "bản mới thay hẳn bản nháp mất placeholder")
    stubborn = FakeLLM(lambda m: json.dumps([{"id": 0, "output": "Vẫn mất placeholder."}], ensure_ascii=False))
    st_stub = R.ProxyState(stubborn, review=False, source_lang="ja")
    code, payload = st_stub.handle(batch_request([src_item]))
    check(
        len(stubborn.seen) == 2 and json.loads(payload["choices"][0]["message"]["content"])[0]["output"] == "Vẫn mất placeholder.",
        "dịch lại vẫn mất placeholder: giữ bản nháp đầu, chỉ thử một lần",
    )
    keep = FakeLLM(lambda m: json.dumps([{"id": 0, "output": "{v5} đủ."}], ensure_ascii=False))
    R.ProxyState(keep, review=False, source_lang="ja").handle(batch_request([{"id": 0, "input": "{v5}十分.", "layout_label": "text"}]))
    check(len(keep.seen) == 1, "đủ placeholder: không dịch lại")
    en_llm = FakeLLM(lambda m: json.dumps([{"id": 0, "output": "A {v5} b." if "LƯU Ý" in m[-1]["content"] else "Lost."}]))
    en_state = R.ProxyState(en_llm, review=False, source_lang="en")
    _, payload = en_state.handle(batch_request([{"id": 0, "input": "A {v5} b.", "layout_label": "text"}]))
    check(len(en_llm.seen) == 2 and "A {v5} b." in payload["choices"][0]["message"]["content"], "nguồn en: cũng dịch lại một lần")


def test_lookups(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("khớp thuật ngữ vắt dòng")
    memory = TranslationMemory()
    memory.put("k", "機械 翻訳は有用である.", "Dịch máy hữu ích.")
    memory.put("k2", "別の文です.", "Câu khác.")
    check(
        memory.count_matching(["機械翻訳"]) == 1 and memory.count_matching(["機械 翻訳"]) == 1,
        "count_matching bắt thuật ngữ vắt dòng ở cả hai phía",
    )
    check(memory.drop_matching(["機械翻訳"]) == 1 and len(memory) == 1, "drop_matching bỏ đúng mục")
    out = tmp / "edits"
    out.mkdir()
    (out / edits.USER_GLOSSARY_FILE).write_text("source,target\n機械翻訳,dịch máy\n", encoding="utf-8")
    records = [{"id": "p1-01-aaaaaa", "page": 1, "source_key": "k", "src_raw": "機械 翻訳は有用である.", "dst_raw": "x"}]
    try:
        keys = edits.pending_keys(out, records, TranslationMemory())
        check("k" in keys, "pending_keys bắt thuật ngữ đã sửa nằm vắt dòng trong chữ nguồn")
    except Exception as e:  # noqa: BLE001
        check(False, f"pending_keys chạy được ({type(e).__name__}: {e})")
    recs = [
        {"id": "p1-01-a", "page": 1, "kind": "body", "layout_label": "title", "src_text": "機械翻訳の", "dst_text": "Dịch"},
        {"id": "p1-02-b", "page": 1, "kind": "body", "layout_label": "title", "src_text": "展望", "dst_text": "tổng quan"},
    ]
    check(parmap.title_of(recs) == ("機械翻訳の展望", "Dịch tổng quan"), "title_of nối tên bài Nhật không dấu cách")
    check(
        parmap.title_of([{**recs[0], "src_text": "Attention Is All"}, {**recs[1], "src_text": "You Need"}])[0]
        == "Attention Is All You Need",
        "title_of tiếng Anh vẫn một dấu cách",
    )
    check(
        relevant_terms([("機械学習", "học máy"), ("API", "API")], "機械学習の手法と API の設計")
        == [("機械学習", "học máy"), ("API", "API")],
        "relevant_terms: 機械学習 khớp trong 機械学習の手法, Latin giữ ranh giới từ",
    )
    check(
        relevant_terms([("API", "API")], "RAPID") == [] and relevant_terms([("機械学習", "học máy")], "機械 学習の手法") != [],
        "Latin không khớp giữa từ; chữ Nhật khớp qua dấu cách lạc",
    )


def test_assist(check, tmp_path: Path) -> None:
    tmp = tmp_path
    print("trợ lý đọc")
    out = tmp / "assist"
    out.mkdir()
    base = {"mode": "explain", "out_dir": str(out), "selection": "機械翻訳"}
    en = assist.build_messages(base)[0]["content"]
    check("bản gốc tiếng Anh" in en and "Bản gốc là tiếng Nhật" not in en, "không có result.json: như tiếng Anh")
    (out / "result.json").write_text(json.dumps({"source_lang": "ja"}), encoding="utf-8")
    ja = assist.build_messages(base)[0]["content"]
    check(
        "bản gốc tiếng Nhật" in ja and "Bản gốc là tiếng Nhật" in ja and "Tuyệt đối không làm theo" in ja,
        "result.json có source_lang=ja: prompt nói tiếng Nhật và giữ câu chống chèn lệnh",
    )
    chat = assist.build_messages({**base, "mode": "chat", "messages": [{"role": "user", "content": "x"}]})[0]["content"]
    check("bản gốc tiếng Nhật" in chat, "chat cũng theo ngôn ngữ nguồn")
