// Stands in for the Rust side and the Tauri plugins so the app renders in a plain browser. All data is synthetic (the PDFs are the golden
// fixtures): CI publishes these screenshots. A command this file does not know throws, so a new command cannot silently render empty.
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { getDocument } from "pdfjs-dist";
import registry from "../../../../../packages/contracts/corpus/model-catalog/registry.json";
import jaUrl from "../../../../../tools/golden/fixtures/ja.pdf?url";
import slidesUrl from "../../../../../tools/golden/fixtures/slides.pdf?url";
import textUrl from "../../../../../tools/golden/fixtures/text.pdf?url";
import tocUrl from "../../../../../tools/golden/fixtures/toc.pdf?url";
import { PDFJS_ASSETS } from "../../pdf/pdfjs-assets";
import { DOC_TITLE, type Scene } from "./scenes";

type Args = Record<string, unknown>;

const DIR = "/data/papers";
const MODEL = "anthropic/claude-haiku-4-5";
const MODEL_FILE = "/data/config/models.conf";
const at = (days: number, hour = 9) => {
  const d = new Date();
  d.setDate(d.getDate() - days);
  d.setHours(hour, 0, 0, 0);
  return d.toISOString();
};

interface Book {
  name: string;
  url: string;
  title: string | null;
  titleVi: string | null;
  status: "ok" | "new" | "needs_retranslate";
  pages: number;
  lastPage: number | null;
  translated: string | null;
  days: number;
  missing?: boolean;
}

const BOOKS: Book[] = [
  {
    name: "sparse-routing",
    url: textUrl,
    title: "Sparse Routing for Efficient Document Translation",
    titleVi: DOC_TITLE,
    status: "ok",
    pages: 12,
    lastPage: 1,
    translated: null,
    days: 0,
  },
  {
    name: "toc-book",
    url: tocUrl,
    title: "Database Query Optimization",
    titleVi: "Tối ưu truy vấn cơ sở dữ liệu",
    status: "ok",
    pages: 40,
    lastPage: 3,
    translated: "1-12",
    days: 1,
  },
  {
    name: "ja-manual",
    url: jaUrl,
    title: "分散システム設計の手引き",
    titleVi: "Cẩm nang thiết kế hệ phân tán, ấn bản mở rộng dành cho người vận hành",
    status: "ok",
    pages: 8,
    lastPage: null,
    translated: null,
    days: 3,
  },
  {
    name: "slides",
    url: slidesUrl,
    title: "Quarterly Review Slides",
    titleVi: null,
    status: "new",
    pages: 16,
    lastPage: null,
    translated: null,
    days: 6,
  },
  {
    name: "old-report",
    url: textUrl,
    title: "An Older Technical Report",
    titleVi: null,
    status: "needs_retranslate",
    pages: 24,
    lastPage: 7,
    translated: null,
    days: 20,
  },
  {
    name: "moved-paper",
    url: textUrl,
    title: "A Paper That Was Moved",
    titleVi: "Bài báo đã bị chuyển chỗ",
    status: "ok",
    pages: 9,
    lastPage: 2,
    translated: null,
    days: 40,
    missing: true,
  },
];

const pdfOf = (b: Book) => `${DIR}/${b.name}.pdf`;
const outOf = (b: Book) => `${DIR}/${b.name}-vi`;
const monoOf = (b: Book) => `${outOf(b)}/${b.name}.vi.mono.pdf`;
const bookOfPath = (path: string) => BOOKS.find((b) => path === pdfOf(b) || path === outOf(b) || path === monoOf(b));

const recentOf = (b: Book) => ({
  pdf: pdfOf(b),
  out_dir: outOf(b),
  date: at(b.days),
  opened_at: at(b.days, 10),
  added_at: at(b.days + 2),
  status: b.status,
  pages: b.translated,
  total_pages: b.pages,
  model: b.status === "new" ? null : MODEL,
  title: b.title,
  title_vi: b.titleVi,
  last_page: b.lastPage,
  last_read_at: b.lastPage ? at(b.days, 11) : null,
  pdf_exists: !b.missing,
  outputs_exist: b.status !== "new" && !b.missing,
});

const resultOf = (b: Book) => ({
  version: "0.4.4",
  status: "ok",
  input: pdfOf(b),
  out_dir: outOf(b),
  pages: b.translated,
  total_pages: b.pages,
  model: MODEL,
  review_model: b.name === "toc-book" ? MODEL : null,
  source_lang: b.name === "ja-manual" ? "ja" : "en",
  run_id: "20260101T090000-000000",
  run_ids: ["20260101T090000-000000"],
  finished_at: at(b.days),
  elapsed_s: 94,
  cost_usd: 0.0214,
  proxy_stats: { override: 2, memory: 61, llm_items: 79, reviewed_items: 140, changed_items: 19 },
  outputs: [monoOf(b)],
  title: b.title,
  title_vi: b.titleVi,
});

async function bytesOf(path: string): Promise<ArrayBuffer> {
  const book = bookOfPath(path);
  if (!book) throw new Error(`Không có file ${path}`);
  return await (await fetch(book.url)).arrayBuffer();
}

/** Paragraphs taken from the fixture's own text layer, so highlights and hover boxes sit on real lines. The "translation" is the same file. */
async function paragraphsOf(book: Book) {
  const task = getDocument({ data: await bytesOf(pdfOf(book)), ...PDFJS_ASSETS });
  const pdf = await task.promise;
  const paragraphs: Record<string, unknown>[] = [];
  for (let n = 1; n <= pdf.numPages; n++) {
    const page = await pdf.getPage(n);
    const view = page.getViewport({ scale: 1 });
    const items = (await page.getTextContent()).items.flatMap((it) => ("str" in it && it.str.trim() ? [it] : []));
    let group: typeof items = [];
    const flush = () => {
      if (!group.length) return;
      const xs = group.flatMap((it) => [it.transform[4], it.transform[4] + it.width]);
      const ys = group.flatMap((it) => [it.transform[5] - 2, it.transform[5] + it.height]);
      const box = [
        Math.min(...xs) / view.width,
        1 - Math.max(...ys) / view.height,
        Math.max(...xs) / view.width,
        1 - Math.min(...ys) / view.height,
      ];
      const src = group.map((it) => it.str).join(" ");
      const id = `p${n}-${String(paragraphs.length + 1).padStart(2, "0")}-abc`;
      paragraphs.push({
        id,
        page: n,
        kind: "body",
        layout_label: null,
        src_box: box,
        dst_boxes: [box],
        src_text: src,
        dst_text: `Bản dịch mẫu của đoạn: ${src}`,
        source_key: `k${paragraphs.length}`.padEnd(16, "0"),
      });
      group = [];
    };
    for (const it of items) {
      const prev = group[group.length - 1];
      if (prev && Math.abs(prev.transform[5] - it.transform[5]) > Math.max(prev.height, 8) * 1.9) flush();
      group.push(it);
    }
    flush();
  }
  await task.destroy();
  return { version: 1, source_pdf: `${book.name}.pdf`, run_started_at: at(book.days), book_rev: 0, paragraphs };
}

const notes = new Map<string, unknown>();
function notesOf(outDir: string) {
  const book = bookOfPath(outDir);
  if (notes.has(outDir)) return notes.get(outDir);
  if (book?.name !== "sparse-routing" && book?.name !== "toc-book") return { version: 2, highlights: [] };
  return {
    version: 2,
    highlights: [
      {
        id: `${book.name}-h1`,
        paragraph_id: "p1-01-abc",
        side: "dst",
        page: 1,
        color: "yellow",
        rects: [[0.12, 0.1, 0.8, 0.125]],
        text: "Định tuyến thưa giảm chi phí dịch trên những tài liệu dài",
        offset: 0,
        note: "Ý chính của cả bài.",
        created_at: at(1),
      },
      {
        id: `${book.name}-h2`,
        paragraph_id: "p1-02-abc",
        side: "src",
        page: 1,
        color: "blue",
        rects: [[0.12, 0.2, 0.7, 0.225]],
        text: "The cost grows with the length of the document",
        offset: 0,
        created_at: at(2),
      },
    ],
  };
}

const runs = () =>
  BOOKS.filter((b) => b.status === "ok")
    .flatMap((b, i) =>
      [0, 35].map((ago, j) => ({
        pdf: pdfOf(b),
        out_dir: outOf(b),
        run_id: `2026010${i}T09000${j}-000000`,
        kind: "translate",
        status: "ok",
        source_lang: "en",
        started_at: at(ago + i),
        finished_at: new Date(Date.parse(at(ago + i)) + 96_000).toISOString(),
        model: j ? "openai/gpt-5-mini" : MODEL,
        review_model: null,
        pages: `1-${b.pages}`,
        page_count: b.pages,
        chars: b.pages * 3200,
        usage: {
          glossary: { prompt_tokens: 3000, completion_tokens: 120, calls: 4, cost_usd: 0.001 * (i + 1), billing: "api" },
          draft: { prompt_tokens: 9000, completion_tokens: 900, calls: 7, cost_usd: 0.012 * (i + 1), billing: "api" },
          review:
            b.name === "toc-book"
              ? { prompt_tokens: 11000, completion_tokens: 1000, calls: 6, cost_usd: 0.016, billing: "api" }
              : { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0, billing: "api" },
        },
        cost_usd: 0.013 * (i + 1) + (b.name === "toc-book" ? 0.016 : 0),
        reviewed_items: b.name === "toc-book" ? 140 : 0,
        changed_items: b.name === "toc-book" ? 19 : 0,
        billing: "api",
        timing: { ocr_s: null, glossary_s: 12, translate_s: 80, map_s: 4 },
      })),
    )
    .map((r) => (r.pdf.endsWith("ja-manual.pdf") ? paidByPlan(r) : r));

/** The same run paid by a Claude plan: calls and tokens, no price. */
function paidByPlan<R extends { usage: Record<string, { calls: number }> }>(run: R) {
  const usage = Object.fromEntries(
    Object.entries(run.usage).map(([pass, u]) => [pass, u.calls > 0 ? { ...u, cost_usd: null, billing: "plan" } : u]),
  );
  return { ...run, model: "claude/claude-haiku-5-5", usage, cost_usd: null, billing: "plan" };
}

function settingsFor(data: Scene["data"], theme: string): Record<string, unknown> {
  if (data === "fresh") return { theme };
  return { theme, envFile: MODEL_FILE, model: MODEL, provider: "anthropic" };
}

export function installFakeBackend(data: NonNullable<Scene["data"]>, theme: string): void {
  const stores = new Map<number, Map<string, unknown>>();
  const paths: string[] = [];
  const storeRid = (path: string) => {
    let rid = paths.indexOf(path);
    if (rid < 0) {
      rid = paths.push(path) - 1;
      stores.set(rid, new Map(path === "settings.json" ? Object.entries(settingsFor(data, theme)) : []));
    }
    return rid;
  };
  const books = data === "empty" || data === "fresh" ? [] : BOOKS;
  const provider = (a: Args) => (a.request as Args | undefined)?.provider ?? null;

  const handlers: Record<string, (args: Args) => unknown> = {
    probe_translation: (a) => {
      const book = bookOfPath(String(a.pdfPath));
      return book && book.status === "ok" && !book.missing ? { result: resultOf(book), out_dir: outOf(book), mono: monoOf(book) } : null;
    },
    list_recents: () => books.map(recentOf),
    add_recent: () => null,
    remove_recent: () => null,
    set_last_page: () => true,
    relink_recent: (a) => (a.untranslated ? "done" : "no_translation"),
    core_info: () => ({
      command: { source: "installed", program: "twinlex", prefix: [], cwd: null, display: "twinlex" },
      version: "0.4.4",
      skipped: [],
    }),
    check_env_file: (a) => ({
      model: a.model ?? MODEL,
      fileModel: null,
      reviewModel: null,
      glossaryModel: null,
      customApiBase: false,
      missing: [],
      signedOut: [],
      keyVarsPresent: ["ANTHROPIC_API_KEY"],
      unverified: [],
    }),
    model_config_path: () => ({ path: MODEL_FILE, exists: data !== "fresh" }),
    save_model_config: () => ({ path: MODEL_FILE }),
    clear_model_key: () => ({ path: MODEL_FILE }),
    fetch_catalog: (a) => ({
      ...registry,
      provider: provider(a),
      models: provider(a) ? registry.models : null,
      source: provider(a) ? "registry" : null,
    }),
    list_accounts: () => [{ id: "claude", label: "Claude", billing: "plan", signed_in: false, expired: false }],
    sample_pdf: () => `${DIR}/slides.pdf`,
    check_connection: () => ({ ok: true, model: MODEL, latency_s: 0.8, price_known: true, error: null }),
    assist_configure: () => null,
    assist_cancel: () => null,
    assist_ask: (a) => {
      const id = String(a.id);
      const messageId = "m1";
      window.setTimeout(async () => {
        const send = (event: unknown) => emit("assist://event", { id, event });
        await send({ type: "TEXT_MESSAGE_START", messageId, role: "assistant" });
        await send({
          type: "TEXT_MESSAGE_CONTENT",
          messageId,
          delta: "Đoạn này nói cách **định tuyến thưa** chọn mô hình nhỏ cho đoạn dễ, nên chi phí không tăng theo độ dài tài liệu.",
        });
        await send({ type: "TEXT_MESSAGE_END", messageId });
        await send({ type: "RUN_FINISHED", threadId: id, runId: id, result: { usage: { cost_usd: 0.0012 } } });
      }, 100);
      return null;
    },
    load_notes: (a) => notesOf(String(a.outDir)),
    save_notes: (a) => void notes.set(String(a.outDir), a.notes),
    load_chat: () => ({ version: 2, messages: [] }),
    save_chat: () => null,
    load_overrides: () => ({ version: 1, items: {} }),
    save_overrides: () => null,
    load_user_glossary: () => [{ source: "routing", target: "định tuyến" }],
    save_user_glossary: () => null,
    load_paragraph_map: async (a) => {
      const book = bookOfPath(String(a.outDir));
      if (!book) return null;
      const map = await paragraphsOf(book);
      // the layout checks compare the text layer with these boxes
      window.__paragraphs = map.paragraphs;
      return map;
    },
    load_rebuild_baseline: () => ({ applied: null, memory: null }),
    load_review: () => [],
    list_all_notes: () =>
      books
        .filter((b) => b.name === "sparse-routing" || b.name === "toc-book")
        .map((b) => {
          const outDir = outOf(b);
          return { pdf: pdfOf(b), out_dir: outDir, highlights: (notesOf(outDir) as { highlights: unknown[] }).highlights, error: null };
        }),
    search_library: (a) =>
      books.slice(0, 3).map((b, i) => ({
        pdf: pdfOf(b),
        page: 1,
        paragraph_id: "p1-01-abc",
        side: "dst",
        before: "… chi phí của ",
        hit: String(a.query),
        after: ` tăng theo độ dài tài liệu, nên bộ định tuyến chọn mô hình nhỏ cho đoạn dễ (${i + 1}).`,
      })),
    list_run_stats: () => ({ runs: books.length ? runs() : [], skipped: 0 }),
    exit_after_flush: () => null,
    update_support: () => ({ supported: true, reason: null }),
    cached_update: () => false,
    clear_update_packages: () => null,
    start_translate: (a) => {
      const id = String(a.jobId);
      const send = (event: unknown) => emit("translate://event", { job_id: id, event });
      window.setTimeout(async () => {
        if (data === "download") {
          const message = "Đang tải phần nhận diện bố cục (75 MB, chỉ một lần)";
          await send({ type: "stage", stage: "prepare", message, cost_usd: 0 });
          await send({ type: "progress", stage: "prepare", percent: 42, message, cost_usd: 0 });
          return;
        }
        await send({ type: "stage", stage: "glossary", cost_usd: 0.001 });
        await send({ type: "stage", stage: "translate", cost_usd: 0.002 });
        await send({ type: "progress", stage: "translate", percent: 62, cost_usd: 0.011 });
        if (data === "failed") {
          await send({ type: "error", code: "auth", message: "401 invalid x-api-key", log_path: null });
          await emit("translate://exit", { job_id: id, code: 1, cancelled: false });
        }
      }, 200);
      return null;
    },
    cancel_translate: () => null,
    "plugin:store|load": (a) => storeRid(String(a.path)),
    "plugin:store|get_store": (a) => storeRid(String(a.path)),
    "plugin:store|get": (a) => {
      const store = stores.get(a.rid as number);
      return [store?.get(String(a.key)) ?? null, !!store?.has(String(a.key))];
    },
    "plugin:store|set": (a) => void stores.get(a.rid as number)?.set(String(a.key), a.value),
    "plugin:store|save": () => null,
    "plugin:fs|stat": () => ({
      isFile: true,
      isDirectory: false,
      isSymlink: false,
      size: 100_000,
      mtime: 1_700_000_000_000,
      atime: null,
      birthtime: null,
      readonly: false,
    }),
    "plugin:fs|exists": (a) => !bookOfPath(String(a.path))?.missing,
    "plugin:dialog|open": () => "/books/khac/moved-paper.pdf",
    "plugin:dialog|save": () => null,
    "plugin:app|version": () => "0.4.4",
    "plugin:notification|is_permission_granted": () => false,
    "plugin:notification|request_permission": () => "denied",
    "plugin:updater|check": () => null,
  };

  mockWindows("main");
  mockIPC(
    (cmd, payload) => {
      if (cmd === "plugin:fs|read_file") return bytesOf(String((payload as Args).path));
      const handler = handlers[cmd];
      if (handler) return handler((payload ?? {}) as Args);
      if (/^plugin:(window|webview|opener|process)\|/.test(cmd)) return null;
      window.__errors.push(`fake-backend: lệnh lạ ${cmd}`);
      throw new Error(`fake-backend: lệnh lạ ${cmd}`);
    },
    { shouldMockEvents: true },
  );
}
