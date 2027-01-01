"""Reference run for the engine probe: Python BabelDOC 0.8.2 with Twinlex's own changes (fonts, layout model, list splitting).

  python translate.py SOURCE.pdf OUT_DIR TRANSLATIONS.json

The translations are ready made (`TRANSLATIONS.json`: source text with placeholders → translation), so no model is called. OUT_DIR gets the
translated PDF, the IR of every stage, the prepared input, the layout boxes, the tracking file and the timings.
"""

import json
import logging
import re
import sys
import time
from pathlib import Path

START = time.monotonic()
sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "packages/core/src"))

import twinlex  # noqa: E402, F401 - registers Twinlex's changes to BabelDOC
from twinlex import babeldoc_layout  # noqa: E402

source, out, table = Path(sys.argv[1]), Path(sys.argv[2]), json.loads(Path(sys.argv[3]).read_text(encoding="utf-8"))
out.mkdir(parents=True, exist_ok=True)
# never the cache of the installed app: this module deletes the folders of other versions
babeldoc_layout.CACHE_ROOT = Path(__file__).resolve().parents[4] / "probe-work" / "coreml-python"

from babeldoc.docvision.base_doclayout import DocLayoutModel  # noqa: E402
from babeldoc.format.pdf import high_level  # noqa: E402
from babeldoc.format.pdf.translation_config import TranslationConfig, WatermarkOutputMode  # noqa: E402
from babeldoc.progress_monitor import ProgressMonitor  # noqa: E402
from babeldoc.rust_layout_service import LayoutService  # noqa: E402

logging.basicConfig(level=logging.WARNING)
if "--cpu" in sys.argv:  # what the core does on Windows and Linux
    import onnxruntime

    onnxruntime.get_available_providers = lambda: ["CPUExecutionProvider"]
UNKNOWN = "Bản dịch thử: "
counts = {"found": 0, "unknown": 0}
stages: dict[str, float] = {}


def lookup(text: str) -> str:
    found = table.get(text.strip())
    counts["found" if found else "unknown"] += 1
    return found or UNKNOWN + text


class ReadyTranslator:
    """Answers BabelDOC's prompts from the table. Same placeholders as its OpenAI translator."""

    name, model, lang_in, lang_out, ignore_cache = "ready", "ready", "en", "vi", True

    def do_llm_translate(self, text, rate_limit_params=None):
        return None

    def llm_translate(self, prompt, ignore_cache=False, rate_limit_params=None):
        if "## Here is the input:" in prompt:
            items = json.loads(prompt.rsplit("## Here is the input:", 1)[1])
            return json.dumps([{"id": i["id"], "output": lookup(i["input"])} for i in items], ensure_ascii=False)
        return lookup(prompt.rsplit("Now translate the following text:", 1)[1])

    translate = llm_translate

    def get_formular_placeholder(self, n):
        return "{v" + str(n) + "}", f"{{\\s*v\\s*{n}\\s*}}"

    def get_rich_text_left_placeholder(self, n):
        return f"<style id='{n}'>", f"<\\s*style\\s*id\\s*=\\s*'\\s*{n}\\s*'\\s*>"

    def get_rich_text_right_placeholder(self, n):
        return "</style>", r"<\s*\/\s*style\s*>"


layouts = []
next_page = LayoutService.next_page


def recording_next_page(self):
    answer = next_page(self)
    if answer is not None:
        layouts.append(answer)
    return answer


LayoutService.next_page = recording_next_page

began: dict[str, float] = {}


def progress(**event):
    name = event.get("stage")
    if event.get("type") == "progress_start":
        began[name] = time.monotonic()
    elif event.get("type") == "progress_end":
        stages[name] = round(time.monotonic() - began[name], 3)


if __name__ == "__main__":  # BabelDOC starts children that import this file again: nothing heavy above this line
    loading = time.monotonic()
    model = DocLayoutModel.load_available()
    config = TranslationConfig(
        translator=ReadyTranslator(),
        input_file=str(source),
        lang_in="en",
        lang_out="vi",
        doc_layout_model=model,
        output_dir=str(out),
        working_dir=str(out / "work"),
        no_dual=True,
        watermark_output_mode=WatermarkOutputMode.NoWatermark,
        auto_extract_glossary=False,
        remove_non_formula_lines=True,
        pool_max_workers=4,
        qps=100,
        capture_stages="--no-capture" not in sys.argv,
        capture_dir=str(out / "stages"),
        save_auto_extracted_glossary=False,
    )
    ready = time.monotonic()
    with ProgressMonitor(high_level.get_translation_stage(config), progress_change_callback=progress, report_interval=0.05) as monitor:
        result = high_level.do_translate(monitor, config)
    done = time.monotonic()
    Path(result.mono_pdf_path).replace(out / "translated.pdf")
    (out / "layouts.json").write_text(json.dumps(layouts))
    peak = 0
    if sys.platform != "win32":
        import resource

        peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss / (1e6 if sys.platform == "darwin" else 1e3)
    report = {
        "import_s": round(loading - START, 2),
        "load_model_s": round(ready - loading, 2),
        "translate_s": round(done - ready, 2),
        "peak_rss_mb": round(peak),
        "stages_s": stages,
        **counts,
    }
    (out / "timing.json").write_text(json.dumps(report, indent=1))
    print(json.dumps(report))
