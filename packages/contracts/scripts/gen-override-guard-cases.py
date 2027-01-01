"""Generates the cross-check cases for the app's manual-edit guard (`problem` of `apps/desktop-gpui/src/edits/guard.rs`).

Runs the core's own `override_problem` (packages/core/src/twinlex/review.py) on each case and writes the results to
`packages/contracts/fixtures/override-guard-cases.json`; the app's test reads this file and requires its own version to return exactly that.

  uv run python packages/contracts/scripts/gen-override-guard-cases.py

Note: the core checks the translation AFTER `strip()` (`edits.load_overrides`), so each case is checked with both the raw and the
stripped text.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]  # packages/contracts/scripts/ -> repository root
sys.path.insert(0, str(ROOT / "packages" / "core" / "src"))
from twinlex.review import override_problem  # noqa: E402

SRC_PH = "{v1}Value is 3.5 <style id='2'>here</style>"

CASES: list[tuple[str | None, str, str]] = [
    # (source text, edited text, description)
    (SRC_PH, "{v1}Giá trị 3,5 <style id='2'>đây</style>", "giữ placeholder, đổi dấu thập phân (packages/core/tests/test_parmap.py)"),
    (SRC_PH, "Giá trị 3,5 <style id='2'>đây</style>", "mất placeholder (packages/core/tests/test_parmap.py)"),
    (SRC_PH, "{v1}Giá trị 4 <style id='2'>đây</style>", "đổi chữ số (packages/core/tests/test_parmap.py)"),
    ("Giá 3.5 và 1,000", "Giá 3,5 và 1.000", "đổi dấu phân cách (packages/core/tests/test_rebuild.py)"),
    ("a 3 b", "a 4 b", "đổi chữ số (packages/core/tests/test_rebuild.py)"),
    ("Hello world", "   ", "bản dịch chỉ có khoảng trắng"),
    ("Hello world", "", "bản dịch rỗng"),
    (None, "", "không có chữ nguồn, bản dịch rỗng"),
    (None, "bất kỳ {v9} 123", "không có chữ nguồn: nhận, chưa kiểm"),
    ("", "Xin chào", "chữ nguồn rỗng (không placeholder, không số)"),
    ("", "Xin chào 5", "chữ nguồn rỗng nhưng bản sửa thêm số"),
    ("{v1} and {v2}", "{v2} và {v1}", "đổi thứ tự placeholder"),
    ("{v1} and {v2}", "{v1} và {v1}", "lặp một placeholder, mất cái kia"),
    ("{v1} and {v2}", "{v1} và {v2} {v2}", "thêm một placeholder thừa"),
    ("{v1}", "{V1}", "placeholder viết hoa"),
    ("{v1}", "{ v1 }", "placeholder có khoảng trắng"),
    ("{12}", "{12} x", "placeholder dạng {N} không có v"),
    ("{v12} cats", "{v12} con mèo", "số trong placeholder không tính là số"),
    ("{v12} cats", "{v1}2 con mèo", "tách placeholder"),
    ("<style id='2'>bold</style>", "<style id='2'>đậm</style>", "giữ thẻ"),
    ("<style id='2'>bold</style>", "<style id=\"2\">đậm</style>", "đổi nháy của thuộc tính thẻ"),
    ("<style id='2'>bold</style>", "đậm</style>", "mất thẻ mở"),
    ("<style id='2'>bold</style>", "<style id='2'>đậm", "mất thẻ đóng"),
    ("<b>x</b>", "<b>y</b>", "thẻ bất kỳ"),
    ("x < 3 > y", "x < 3 > y dịch", "dấu so sánh tạo thành 'thẻ'"),
    ("x < 3 > y", "x nhỏ hơn 3, lớn hơn y", "bỏ dấu so sánh"),
    ("[[ref1]] text", "[[ref1]] chữ", "giữ [[...]]"),
    ("[[ref1]] text", "[[ref 1]] chữ", "đổi [[...]]"),
    ("%%f1%% text", "%%f1%% chữ", "giữ %%...%%"),
    ("%%f1%% text", "chữ", "mất %%...%%"),
    ("[[a\nb]] t", "[[a\nb]] t", "[[...]] xuống dòng (không phải token)"),
    ("Price 1,000,000 USD", "Giá 1.000.000 USD", "số nhiều nhóm nghìn"),
    ("Price 1,000,000 USD", "Giá 1000000 USD", "bỏ dấu nghìn"),
    ("Value 3.5", "Giá trị 35", "bỏ dấu thập phân: chữ số giữ nguyên"),
    ("Value 3.5", "Giá trị 3 . 5", "tách số bằng khoảng trắng"),
    ("Values 1 and 2", "Giá trị 2 và 1", "đổi thứ tự số"),
    ("Values 1 and 2", "Giá trị 1", "mất một số"),
    ("Values 1 and 2", "Giá trị 1 và 2 và 3", "thêm một số"),
    ("Version 2.0.1", "Phiên bản 2,0,1", "số phiên bản"),
    ("3.14159", "3,14159", "số thập phân dài"),
    ("1.5e10", "1,5e10", "số mũ"),
    ("-5", "−5", "đổi dấu trừ"),
    ("50%", "50 %", "phần trăm"),
    ("Arabic-Indic ٣", "số ٣", "chữ số Ả Rập (Unicode Nd)"),
    ("Arabic-Indic ٣", "số 3", "chữ số Ả Rập đổi thành 3"),
    ("Fullwidth ３", "số ３", "chữ số toàn khổ"),
    ("４章の結果", "Chương 4: kết quả", "chữ số toàn chiều rộng đổi thành thường (NFKC)"),
    ("第１２章", "Chương 12", "số hai chữ số toàn chiều rộng"),
    ("４章", "Chương 5", "đổi chữ số toàn chiều rộng"),
    ("Section 4", "Mục ４", "chữ số thường đổi thành toàn chiều rộng"),
    ("３.５倍", "gấp 3,5 lần", "số thập phân toàn chiều rộng và dấu chấm thường"),
    ("Superscript x²", "x²", "chỉ số trên (không phải Nd)"),
    ("abc", "\x1c", "chỉ có ký tự tách (Python coi là khoảng trắng)"),
    ("abc", "  ", "chỉ có khoảng trắng Unicode"),
    ("abc", "﻿", "chỉ có BOM (Python không coi là khoảng trắng)"),
    ("abc", "​", "chỉ có zero-width space (không phải khoảng trắng)"),
    ("abc", "\x85", "chỉ có NEL (Python coi là khoảng trắng)"),
    ("Tiếng Việt 10,5 {v3}", "  Tiếng Việt 10.5 {v3}\n", "khoảng trắng hai đầu"),
    ("{v1}{v2}{v3}", "{v3}{v2}{v1}", "chỉ có placeholder"),
    ("A 1.2.3.4", "B 1,2,3,4", "nhiều dấu chấm"),
    ("<style id='1'>{v1}</style> 7", "<style id='1'>{v1}</style> bảy", "đổi số thành chữ"),
    ("Mục 2", "Mục 02", "thêm số 0 đầu"),
    ("x", "y {v1}", "thêm placeholder không có trong nguồn"),
]


def run_cases() -> list[dict]:
    out = []
    for source, text, what in CASES:
        out.append({"what": what, "source": source, "text": text, "raw": override_problem(source, text), "stripped": override_problem(source, text.strip()), "strip": text.strip()})
    return out


def main() -> None:
    target = ROOT / "packages/contracts/fixtures/override-guard-cases.json"
    target.parent.mkdir(parents=True, exist_ok=True)
    payload = {"generated_by": "packages/contracts/scripts/gen-override-guard-cases.py", "cases": run_cases()}
    target.write_text(json.dumps(payload, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"{len(payload['cases'])} ca -> {target}")


if __name__ == "__main__":
    main()
