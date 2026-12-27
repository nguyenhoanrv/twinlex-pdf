// @vitest-environment happy-dom
// Controller flows with a fake Tauri: the queue runs jobs one by one, events with a stray job_id are dropped, rebuilds jump to the front, a finished job
// for a document that is not open goes into the library, a failed rebuild keeps the old version, cancel then run the next job.
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { TranslateEvent, TranslateResult } from "../translate/client";

const tauri = vi.hoisted(() => {
  type Handler = (e: { payload: unknown }) => void;
  const listeners = new Map<string, Set<Handler>>();
  const calls: { cmd: string; args: Record<string, unknown> }[] = [];
  const probes = new Map<string, unknown>();
  const recents: Record<string, unknown>[] = [];
  let startError: string | null = null;
  let saved: string | null = null;
  // A notes.json write that hangs (the test closes/reopens the document mid-write).
  let notesGate: Promise<void> | null = null;
  // The managed model file Rust reports; the saved settings name it, so the app counts as configured.
  let managed = "/x/stub.settings";
  const invoke = async (cmd: string, args: Record<string, unknown> = {}) => {
    calls.push({ cmd, args });
    switch (cmd) {
      case "model_config_path":
        return { path: managed, exists: true };
      case "check_env_file":
        return {
          status: "ok",
          message: null,
          model: "openai/stub",
          fileModel: null,
          reviewModel: null,
          glossaryModel: null,
          customApiBase: true,
          missing: [],
          signedOut: [],
          unverified: [],
        };
      case "core_info":
        return { command: { source: "repo", program: "uv", prefix: [], cwd: null, display: "uv" }, version: "t", skipped: [] };
      case "probe_translation":
        return probes.get(String(args.pdfPath)) ?? null;
      case "list_recents":
        return recents;
      case "list_run_stats":
        return { runs: [], skipped: 0 };
      case "set_last_page":
        return true;
      case "load_paragraph_map":
        return null;
      case "load_notes":
        return { version: 2, highlights: [] };
      case "load_chat":
        return { version: 1, messages: [] };
      case "load_overrides":
        return { version: 1, items: {} };
      case "load_user_glossary":
        return [];
      case "load_rebuild_baseline":
        return { applied: [], memory: {} };
      case "start_translate":
        if (startError) {
          const e = startError;
          startError = null;
          throw e;
        }
        return undefined;
      case "save_notes":
        if (notesGate) await notesGate;
        return undefined;
      case "export_notes":
        return { annotations: 2, skipped: [], out_path: saved };
      default:
        return undefined;
    }
  };
  return {
    calls,
    probes,
    recents,
    failNextStart: (m: string) => (startError = m),
    setSaved: (p: string | null) => (saved = p),
    holdNotesSave: (gate: Promise<void> | null) => (notesGate = gate),
    setManaged: (p: string) => (managed = p),
    invoke: vi.fn(invoke),
    listen: vi.fn(async (name: string, fn: Handler) => {
      if (!listeners.has(name)) listeners.set(name, new Set());
      listeners.get(name)!.add(fn);
      return () => listeners.get(name)!.delete(fn);
    }),
    emit(name: string, payload: unknown) {
      listeners.get(name)?.forEach((fn) => fn({ payload }));
    },
    reset() {
      calls.length = 0;
      probes.clear();
      recents.length = 0;
      startError = null;
      notesGate = null;
      managed = "/x/stub.settings";
    },
  };
});

vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: tauri.listen }));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => tauri.setSaved("/x/ghi-chu.pdf") ?? "/x/ghi-chu.pdf"),
}));
vi.mock("@tauri-apps/plugin-store", () => ({
  load: async () => ({
    get: async (k: string) => ({ envFile: "/x/stub.settings", provider: "openai", model: "openai/stub" })[k],
    set: async () => undefined,
  }),
}));

import { useController } from "./controller";
import { activeJob } from "./queue";

const flush = async () => {
  for (let i = 0; i < 8; i++) await act(async () => await new Promise((r) => setTimeout(r, 0)));
};
const result = (pdf: string, extra: Partial<TranslateResult> = {}): TranslateResult => {
  const dir = pdf.replace(/\.pdf$/, "-vi");
  const stem = pdf
    .split("/")
    .pop()!
    .replace(/\.pdf$/, "");
  return {
    status: "ok",
    input: pdf,
    out_dir: dir,
    outputs: [`${dir}/${stem}.vi.mono.pdf`],
    finished_at: "lần 1",
    model: "openai/stub",
    total_pages: 3,
    run_id: "r1",
    run_ids: ["r1"],
    title: "Tên bài",
    title_vi: "Tên bài tiếng Việt",
    ...extra,
  };
};
const recentCalls = () =>
  tauri.calls.filter((c) => c.cmd === "add_recent").map((c) => c.args.entry as { pdf: string; status: string; title: string | null });
const starts = () =>
  tauri.calls
    .filter((c) => c.cmd === "start_translate")
    .map((c) => c.args as { jobId: string; input: string; options: Record<string, unknown> });
const event = (jobId: string, e: TranslateEvent) => act(() => tauri.emit("translate://event", { job_id: jobId, event: e }));
const exit = (jobId: string, code: number | null = 0, cancelled = false) =>
  act(() => tauri.emit("translate://exit", { job_id: jobId, code, cancelled }));
const finish = async (jobId: string, r: TranslateResult) => {
  await event(jobId, { type: "done", result: r });
  await exit(jobId, 0);
  await flush();
};

async function setup() {
  const hook = renderHook(() => useController());
  await flush();
  return hook;
}

/** Open each document and press Translate (every translation goes through the open document). */
async function queueDocs(h: { current: ReturnType<typeof useController> }, pdfs: string[]) {
  for (const pdf of pdfs) {
    await act(async () => h.current.openPdf(pdf));
    await act(async () => void (await h.current.translate()));
  }
  await flush();
}

beforeEach(() => tauri.reset());
afterEach(cleanup);

describe("controller: mở tài liệu", () => {
  it("mở lại tài liệu đang mở thì không nạp lại", async () => {
    const { result: h } = await setup();
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await flush();
    const doc = h.current.state.doc;
    const calls = tauri.calls.length;
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await flush();
    expect(h.current.state.doc).toBe(doc);
    expect(tauri.calls.length).toBe(calls);
  });
});

describe("controller: file cấu hình", () => {
  const envFilesSent = (cmd: string) =>
    tauri.calls
      .filter((c) => c.cmd === cmd)
      .map((c) => (cmd === "assist_configure" ? (c.args.config as { envFile: unknown }).envFile : c.args.envFile));

  it("chỉ file được quản lý tới Rust và lõi; file .env cũ còn trong cài đặt bị bỏ qua và chặn dịch", async () => {
    tauri.setManaged("/cfg/secrets/model.settings"); // the saved settings still name the user's old file
    const { result: h } = await setup();
    expect(envFilesSent("check_env_file").length).toBeGreaterThan(0);
    expect(new Set(envFilesSent("check_env_file"))).toEqual(new Set([null]));
    expect(new Set(envFilesSent("assist_configure"))).toEqual(new Set([null]));
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await act(async () => void (await h.current.translate()));
    await flush();
    expect(starts()).toEqual([]);
    expect(h.current.state.queue.jobs).toEqual([]);
    expect(h.current.state.error?.message).toContain("không dùng file .env bạn chọn trước đây nữa");
    expect(JSON.stringify(tauri.calls)).not.toContain("/x/stub.settings");
  });

  it("file được quản lý được gửi nguyên cho kiểm tra, trợ lý và lần dịch", async () => {
    const { result: h } = await setup();
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await act(async () => void (await h.current.translate()));
    await flush();
    expect(new Set(envFilesSent("check_env_file"))).toEqual(new Set(["/x/stub.settings"]));
    expect(new Set(envFilesSent("assist_configure"))).toEqual(new Set(["/x/stub.settings"]));
    expect(starts()[0].options).toMatchObject({ envFile: "/x/stub.settings", model: "openai/stub" });
  });
});

describe("controller: hàng đợi", () => {
  it("dịch tài liệu đang mở: start_translate mang job_id; sự kiện lạc bị bỏ; xong thì mở bản dịch và vào thư viện", async () => {
    const { result: h } = await setup();
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await act(async () => h.current.translate());
    await flush();
    const [s] = starts();
    expect(s.input).toBe("/d/a.pdf");
    expect(s.jobId).toMatch(/^[A-Za-z0-9_-]+$/);
    expect(s.options).toMatchObject({ envFile: "/x/stub.settings", rebuild: false, out: null });
    expect(activeJob(h.current.state.queue)?.phase).toBe("running");
    // events of another job, or a payload without job_id: ignored
    await event("job-la", { type: "done", result: result("/d/lạ.pdf") });
    await act(() => tauri.emit("translate://event", { event: { type: "stage", stage: "ocr", message: "lạ" } }));
    await act(() => tauri.emit("translate://exit", { code: 0, cancelled: false }));
    await exit("job-la");
    expect(activeJob(h.current.state.queue)?.stage).toBeNull();
    await event(s.jobId, { type: "stage", stage: "translate", message: "Dịch", cost_usd: 0.01 });
    await act(() => tauri.emit("translate://stderr", { job_id: s.jobId, line: "một dòng" }));
    expect(activeJob(h.current.state.queue)).toMatchObject({ stage: "translate", stderr: ["một dòng"], costUsd: 0.01 });
    await finish(s.jobId, result("/d/a.pdf"));
    expect(h.current.state.translation?.mono).toBe("/d/a-vi/a.vi.mono.pdf");
    expect(recentCalls().find((e) => e.pdf === "/d/a.pdf" && e.status === "ok")).toMatchObject({ title: "Tên bài" });
    expect(h.current.overrides).not.toBeNull();
    expect(h.current.userGlossary).not.toBeNull();
  });

  it("nhiều file: chạy lần lượt; file dịch nền xong không thay bản đang đọc nhưng vào thư viện", async () => {
    tauri.probes.set("/d/doc.pdf", {
      result: result("/d/doc.pdf", { finished_at: "cũ" }),
      out_dir: "/d/doc-vi",
      mono: "/d/doc-vi/doc.vi.mono.pdf",
    });
    const { result: h } = await setup();
    await queueDocs(h, ["/d/b.pdf", "/d/c.pdf"]);
    expect(h.current.state.queue.jobs.map((j) => j.pdf)).toEqual(["/d/b.pdf", "/d/c.pdf"]);
    expect(h.current.state.notice).toContain("Đã thêm vào hàng đợi");
    expect(starts().map((s) => s.input)).toEqual(["/d/b.pdf"]);
    // retranslating a pending file reports it and adds no job
    await act(async () => void (await h.current.translate()));
    expect(h.current.state.notice).toContain("đã có trong hàng đợi");
    await queueDocs(h, ["/d/e.pdf"]);
    expect(h.current.state.queue.jobs.map((j) => j.pdf)).toEqual(["/d/b.pdf", "/d/c.pdf", "/d/e.pdf"]);
    await act(async () => h.current.openPdf("/d/doc.pdf"));
    await flush();
    expect(h.current.state.translation?.date).toBe("cũ");
    await finish(starts()[0].jobId, result("/d/b.pdf"));
    expect(h.current.state.translation?.date).toBe("cũ");
    expect(tauri.calls.some((c) => c.cmd === "add_recent" && (c.args.entry as { pdf: string }).pdf === "/d/b.pdf")).toBe(true);
    expect(starts().map((s) => s.input)).toEqual(["/d/b.pdf", "/d/c.pdf"]);
  });

  it("hủy file đang dịch: cancel_translate đúng job_id, rồi file kế chạy; bỏ file đang chờ không gọi Rust", async () => {
    const { result: h } = await setup();
    await queueDocs(h, ["/d/a.pdf", "/d/b.pdf", "/d/c.pdf"]);
    const [a] = starts();
    const c = h.current.state.queue.jobs[2];
    let removed: Awaited<ReturnType<typeof h.current.cancelJob>> = null;
    await act(async () => void (removed = await h.current.cancelJob(c.id)));
    expect(removed).toMatchObject({ index: 2, job: { id: c.id } });
    expect(h.current.state.queue.jobs.map((j) => j.pdf)).toEqual(["/d/a.pdf", "/d/b.pdf"]);
    expect(tauri.calls.filter((x) => x.cmd === "cancel_translate")).toHaveLength(0);
    await act(async () => h.current.cancelJob(a.jobId));
    expect(tauri.calls.find((x) => x.cmd === "cancel_translate")?.args).toEqual({ jobId: a.jobId });
    expect(starts()).toHaveLength(1);
    await exit(a.jobId, 130, true);
    await flush();
    expect(h.current.state.queue.jobs[0].phase).toBe("cancelled");
    expect(starts().map((s) => s.input)).toEqual(["/d/a.pdf", "/d/b.pdf"]);
  });

  it("không spawn được lõi: job lỗi, giữ lỗi để xem, job kế vẫn chạy", async () => {
    const { result: h } = await setup();
    tauri.failNextStart("Không tìm thấy lõi dịch");
    await queueDocs(h, ["/d/a.pdf", "/d/b.pdf"]);
    expect(h.current.state.queue.jobs[0]).toMatchObject({ phase: "error", error: { message: "Không tìm thấy lõi dịch" } });
    expect(activeJob(h.current.state.queue)?.pdf).toBe("/d/b.pdf");
  });
});

describe("controller: kéo thả và Thư viện", () => {
  it("thả một file thì mở nó, kể cả khi đang dịch file khác; không thêm job", async () => {
    const { result: h } = await setup();
    await queueDocs(h, ["/d/a.pdf"]);
    expect(starts()).toHaveLength(1);
    tauri.probes.set("/d/doneb.pdf", { result: result("/d/doneb.pdf"), out_dir: "/d/doneb-vi", mono: "/d/doneb-vi/doneb.vi.mono.pdf" });
    await act(async () => h.current.openOrAdd(["/d/doneb.pdf"]));
    await flush();
    expect(h.current.state.doc?.path).toBe("/d/doneb.pdf");
    expect(h.current.state.translation).not.toBeNull();
    await act(async () => h.current.openOrAdd(["/d/chua.pdf", "/d/chua.pdf"]));
    await flush();
    expect(h.current.state.doc?.path).toBe("/d/chua.pdf");
    expect(h.current.state.queue.jobs.map((j) => j.pdf)).toEqual(["/d/a.pdf"]);
  });

  it("thả nhiều file chỉ thêm vào Thư viện, không vào hàng đợi: có bản dịch thì ok, chưa có thì chưa dịch", async () => {
    const { result: h } = await setup();
    tauri.probes.set("/d/xong.pdf", { result: result("/d/xong.pdf"), out_dir: "/d/xong-vi", mono: "/d/xong-vi/xong.vi.mono.pdf" });
    await act(async () => h.current.openOrAdd(["/d/xong.pdf", "/d/moi.pdf", "/d/moi.pdf", "/d/khong.txt"]));
    await flush();
    expect(h.current.state.queue.jobs).toEqual([]);
    expect(starts()).toEqual([]);
    expect(h.current.state.doc).toBeNull();
    expect(recentCalls().map((e) => [e.pdf, e.status])).toEqual([
      ["/d/xong.pdf", "ok"],
      ["/d/moi.pdf", "new"],
    ]);
    expect(
      tauri.calls.find((c) => c.cmd === "add_recent" && (c.args.entry as { pdf: string }).pdf === "/d/moi.pdf")?.args.entry,
    ).toMatchObject({ out_dir: "/d/moi-vi", last_page: null });
    expect(h.current.state.notice).toContain("Đã thêm 2 file vào Thư viện");
    await act(async () => h.current.openOrAdd(["/d/khong.txt"]));
    expect(h.current.state.error?.message).toContain("Chỉ mở được file PDF");
  });

  it("mở PDF chưa dịch thì vào Thư viện là chưa dịch; mục đã có thì giữ trạng thái, chỉ đổi lần mở", async () => {
    tauri.recents.push({
      pdf: "/d/cu.pdf",
      out_dir: "/d/cu-vi",
      date: "d",
      total_pages: 9,
      model: "m",
      pages: null,
      status: "needs_retranslate",
      opened_at: "o",
      last_page: 4,
      last_read_at: "t",
      title: "Cũ",
      title_vi: null,
      pdf_exists: true,
      outputs_exist: false,
    });
    const { result: h } = await setup();
    await act(async () => h.current.openPdf("/d/moi.pdf"));
    await flush();
    await act(async () => h.current.openPdf("/d/cu.pdf"));
    await flush();
    const calls = tauri.calls.filter((c) => c.cmd === "add_recent").map((c) => c.args.entry as Record<string, unknown>);
    expect(calls[0]).toMatchObject({ pdf: "/d/moi.pdf", status: "new" });
    expect(calls[1]).toMatchObject({ pdf: "/d/cu.pdf", status: "needs_retranslate", title: "Cũ", total_pages: 9 });
    expect(calls[1]).not.toHaveProperty("pdf_exists");
    expect(calls[1].opened_at).not.toBe("o");
    // The current reading page in the list may be stale: not sent again; Rust keeps the page saved via set_last_page.
    expect(calls[1]).toMatchObject({ last_page: null, last_read_at: null });
  });

  it("lần dịch đầu hỏng: mục thư viện báo lỗi; sổ lần chạy được đọc lại", async () => {
    const { result: h } = await setup();
    const statsLoads = () => tauri.calls.filter((c) => c.cmd === "list_run_stats").length;
    const before = statsLoads();
    await queueDocs(h, ["/d/hong.pdf"]);
    const [s] = starts();
    await event(s.jobId, { type: "error", message: "thiếu key", log_path: null });
    await exit(s.jobId, 1);
    await flush();
    expect(recentCalls().map((e) => [e.pdf, e.status])).toEqual([
      ["/d/hong.pdf", "new"],
      ["/d/hong.pdf", "error"],
    ]);
    expect(statsLoads()).toBeGreaterThan(before);
  });

  it("lần dịch đầu hỏng của mục đã có trang đang đọc: không gửi lại trang cũ trong danh sách", async () => {
    tauri.recents.push({
      pdf: "/d/doc.pdf",
      out_dir: "/d/doc-vi",
      date: "d",
      total_pages: 30,
      model: null,
      pages: null,
      status: "new",
      opened_at: "o",
      last_page: 3,
      last_read_at: "t",
      title: null,
      title_vi: null,
      pdf_exists: true,
      outputs_exist: false,
    });
    const { result: h } = await setup();
    await queueDocs(h, ["/d/doc.pdf"]);
    const [s] = starts();
    await event(s.jobId, { type: "error", message: "thiếu key", log_path: null });
    await exit(s.jobId, 1);
    await flush();
    const failed = recentCalls().filter((e) => e.status === "error");
    expect(failed).toHaveLength(1);
    expect(failed[0]).toMatchObject({ pdf: "/d/doc.pdf", last_page: null, last_read_at: null });
  });

  it("trang đang đọc ghi vào Thư viện 1 giây sau lần đổi cuối; đóng tài liệu thì ghi ngay", async () => {
    const { result: h } = await setup();
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await flush();
    act(() => {
      h.current.reportPage(2);
      h.current.reportPage(3);
    });
    expect(tauri.calls.filter((c) => c.cmd === "set_last_page")).toHaveLength(0);
    await act(async () => await new Promise((r) => setTimeout(r, 1100)));
    expect(tauri.calls.filter((c) => c.cmd === "set_last_page").map((c) => c.args)).toEqual([{ pdf: "/d/a.pdf", page: 3 }]);
    act(() => h.current.reportPage(5));
    await act(async () => h.current.closeDoc());
    await flush();
    expect(tauri.calls.filter((c) => c.cmd === "set_last_page").map((c) => c.args)).toEqual([
      { pdf: "/d/a.pdf", page: 3 },
      { pdf: "/d/a.pdf", page: 5 },
    ]);
  });
});

describe("controller: lựa chọn của job, Thử lại, Hoàn tác", () => {
  it("lựa chọn của hộp thoại Dịch (lượt soát, dịch lại từ đầu, dải trang) đè Cài đặt cho đúng lần đó, không ghi vào Cài đặt", async () => {
    const { result: h } = await setup();
    await act(async () => h.current.changeSettings({ pages: "9-10", noReview: false, ignoreCache: false }));
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await flush();
    let ok = false;
    await act(async () => void (ok = await h.current.translate(null, { review: false, fresh: true, pages: null })));
    await flush();
    expect(ok).toBe(true);
    expect(starts()[0].options).toMatchObject({ pages: null, noReview: true, ignoreCache: true });
    expect(h.current.state.settings).toMatchObject({ pages: "9-10", noReview: false, ignoreCache: false });
  });

  it("dịch nhiều file: mỗi bài một job dịch cả tài liệu với cùng lựa chọn; bài đã có trong hàng đợi bị bỏ", async () => {
    const { result: h } = await setup();
    await queueDocs(h, ["/d/a.pdf"]);
    let added = 0;
    await act(
      async () =>
        void (added = await h.current.translateFiles(
          [
            { pdf: "/d/a.pdf", estimate: null },
            { pdf: "/d/b.pdf", estimate: null },
            { pdf: "/d/c.pdf", estimate: null },
            { pdf: "/d/b.pdf", estimate: null },
          ],
          { review: true, fresh: false },
        )),
    );
    expect(added).toBe(2);
    expect(h.current.state.queue.jobs.map((j) => [j.pdf, j.pages, j.options.noReview])).toEqual([
      ["/d/a.pdf", null, true],
      ["/d/b.pdf", null, false],
      ["/d/c.pdf", null, false],
    ]);
    expect(h.current.state.notice).toContain("Đã thêm 2 bài vào hàng đợi");
    expect(h.current.state.notice).toContain("1 bài đã có trong hàng đợi");
  });

  it("job dịch thường giữ lựa chọn lúc xếp hàng dù Cài đặt đổi sau đó", async () => {
    const { result: h } = await setup();
    await queueDocs(h, ["/d/a.pdf"]);
    await act(async () => h.current.changeSettings({ pages: "9-10", model: "openai/gpt-4o", noReview: false, ignoreCache: true }));
    await queueDocs(h, ["/d/b.pdf"]); // enqueued while a is running
    await act(async () => h.current.changeSettings({ pages: "1-2", model: "openai/gpt-4o-mini", noReview: true, ignoreCache: false }));
    await finish(starts()[0].jobId, result("/d/a.pdf"));
    expect(starts()[0].options).toMatchObject({ pages: null, model: "openai/stub", noReview: true, ignoreCache: false });
    expect(starts()[1].input).toBe("/d/b.pdf");
    expect(starts()[1].options).toMatchObject({ pages: "9-10", model: "openai/gpt-4o", noReview: false, ignoreCache: true, append: false });
  });

  it("Thử lại job lỗi: cùng loại, trang và model, không bỏ cache", async () => {
    const { result: h } = await setup();
    await act(async () => h.current.changeSettings({ pages: "3-4", model: "openai/gpt-4o", ignoreCache: true }));
    await queueDocs(h, ["/d/a.pdf"]);
    const [s] = starts();
    await event(s.jobId, { type: "error", message: "mạng", log_path: null });
    await exit(s.jobId, 1);
    await flush();
    await act(async () => h.current.changeSettings({ pages: "", model: "openai/gpt-4o-mini" }));
    await act(async () => h.current.retryJob(s.jobId));
    await flush();
    const again = starts()[1];
    expect(again.jobId).not.toBe(s.jobId);
    expect(again.options).toMatchObject({ pages: "3-4", model: "openai/gpt-4o", ignoreCache: false, rebuild: false, append: false });
    expect(h.current.state.queue.jobs.map((j) => j.id)).toEqual([again.jobId]);
  });

  it("bỏ job đang chờ rồi Hoàn tác: về đúng chỗ cũ và vẫn chạy; tài liệu đã có job khác thì không đặt lại được", async () => {
    const { result: h } = await setup();
    await queueDocs(h, ["/d/a.pdf", "/d/b.pdf", "/d/c.pdf"]);
    let removed: ReturnType<typeof h.current.removeJob> = null;
    act(() => void (removed = h.current.removeJob(h.current.state.queue.jobs[1].id)));
    expect(removed).toMatchObject({ index: 1 });
    expect(h.current.state.queue.jobs.map((j) => j.pdf)).toEqual(["/d/a.pdf", "/d/c.pdf"]);
    let ok = false;
    act(() => void (ok = h.current.restoreJob(removed!)));
    expect(ok).toBe(true);
    expect(h.current.state.queue.jobs.map((j) => j.pdf)).toEqual(["/d/a.pdf", "/d/b.pdf", "/d/c.pdf"]);
    await finish(starts()[0].jobId, result("/d/a.pdf"));
    expect(starts().map((s) => s.input)).toEqual(["/d/a.pdf", "/d/b.pdf"]);
    // drop c (pending, via Stop), enqueue c again, then Undo the earlier drop: not restored (c already has a pending job)
    let cancelled: Awaited<ReturnType<typeof h.current.cancelJob>> = null;
    await act(async () => void (cancelled = await h.current.cancelJob(h.current.state.queue.jobs.find((j) => j.pdf === "/d/c.pdf")!.id)));
    await queueDocs(h, ["/d/c.pdf"]);
    act(() => void (ok = h.current.restoreJob(cancelled!)));
    expect(ok).toBe(false);
    expect(h.current.state.queue.jobs.filter((j) => j.pdf === "/d/c.pdf")).toHaveLength(1);
  });
});

describe("controller: dựng lại", () => {
  async function opened() {
    tauri.probes.set("/d/doc.pdf", { result: result("/d/doc.pdf"), out_dir: "/d/doc-vi", mono: "/d/doc-vi/doc.vi.mono.pdf" });
    const hook = await setup();
    await act(async () => hook.result.current.openPdf("/d/doc.pdf"));
    await flush();
    return hook;
  }

  it("rebuild: true, out là thư mục bản dịch; xong thì bản dịch mới, nạp lại bản đồ và mốc", async () => {
    const { result: h } = await opened();
    const mapLoads = () => tauri.calls.filter((c) => c.cmd === "load_paragraph_map").length;
    const baseLoads = () => tauri.calls.filter((c) => c.cmd === "load_rebuild_baseline").length;
    const before = [mapLoads(), baseLoads()];
    await act(async () => h.current.rebuild());
    await flush();
    const [s] = starts();
    expect(s.options).toMatchObject({ rebuild: true, out: "/d/doc-vi" });
    expect(h.current.state.translation?.date).toBe("lần 1");
    await finish(s.jobId, result("/d/doc.pdf", { finished_at: "lần 2", rebuild: true }));
    expect(h.current.state.translation?.date).toBe("lần 2");
    expect(mapLoads()).toBeGreaterThan(before[0]);
    expect(baseLoads()).toBeGreaterThan(before[1]);
    expect(h.current.state.error).toBeNull();
  });

  it("đang dịch file khác: dựng lại chen lên đầu hàng đợi, chạy ngay sau file đó", async () => {
    const { result: h } = await opened();
    await queueDocs(h, ["/d/x.pdf", "/d/y.pdf"]);
    await act(async () => h.current.openPdf("/d/doc.pdf"));
    await flush();
    await act(async () => h.current.rebuild());
    await act(async () => h.current.rebuild());
    await flush();
    expect(h.current.state.queue.jobs.map((j) => `${j.kind}:${j.pdf}`)).toEqual([
      "translate:/d/x.pdf",
      "rebuild:/d/doc.pdf",
      "translate:/d/y.pdf",
    ]);
    expect(h.current.state.notice).toContain("đầu hàng đợi");
    await finish(starts()[0].jobId, result("/d/x.pdf"));
    expect(starts().map((s) => [s.input, s.options.rebuild])).toEqual([
      ["/d/x.pdf", false],
      ["/d/doc.pdf", true],
    ]);
  });

  it("dựng lại hỏng hay bị hủy: bản cũ còn nguyên, báo rõ", async () => {
    const { result: h } = await opened();
    await act(async () => h.current.rebuild());
    await flush();
    const [s] = starts();
    await event(s.jobId, { type: "error", message: "2 request lỗi", log_path: null });
    await exit(s.jobId, 1);
    await flush();
    expect(h.current.state.translation?.date).toBe("lần 1");
    expect(h.current.state.error?.message).toContain("Dựng lại không thành công");
    await act(async () => h.current.rebuild());
    await flush();
    const s2 = starts()[1];
    await act(async () => h.current.cancel());
    await exit(s2.jobId, 130, true);
    await flush();
    expect(h.current.state.translation?.date).toBe("lần 1");
    expect(h.current.state.notice).toContain("Bản dịch cũ vẫn còn nguyên");
  });

  it("đóng rồi mở lại bản dịch giữa lúc đang ghi ghi chú: bộ mới chỉ đọc notes.json sau khi lần ghi cũ xong", async () => {
    const { result: h } = await opened();
    let release = () => {};
    tauri.holdNotesSave(new Promise<void>((r) => (release = r)));
    await act(
      async () =>
        void h.current.notes!.add({
          paragraph_id: "p1",
          side: "src",
          page: 1,
          color: "yellow",
          rects: [[0.1, 0.1, 0.2, 0.2]],
          text: "x",
          offset: 0,
        }),
    );
    await flush();
    expect(tauri.calls.filter((c) => c.cmd === "save_notes")).toHaveLength(1);
    const loads = () => tauri.calls.filter((c) => c.cmd === "load_notes").length;
    const before = loads();
    await act(async () => h.current.closeDoc());
    await act(async () => h.current.openPdf("/d/doc.pdf"));
    await flush();
    expect(h.current.notes).not.toBeNull();
    expect(loads()).toBe(before); // still waiting for the old set's write
    release();
    await flush();
    expect(loads()).toBe(before + 1);
  });

  it("thoát app: đợi ghi nốt ghi chú đang dở rồi mới báo Rust thoát", async () => {
    const { result: h } = await opened();
    let release = () => {};
    tauri.holdNotesSave(new Promise<void>((r) => (release = r)));
    await act(
      async () =>
        void h.current.notes!.add({
          paragraph_id: "p1",
          side: "src",
          page: 1,
          color: "yellow",
          rects: [[0.1, 0.1, 0.2, 0.2]],
          text: "x",
          offset: 0,
        }),
    );
    await flush();
    const exits = () => tauri.calls.filter((c) => c.cmd === "exit_after_flush").length;
    act(() => tauri.emit("app://exit-requested", null));
    await flush();
    expect(exits()).toBe(0); // a write is still hanging
    release();
    await flush();
    expect(exits()).toBe(1);
  });

  it("thoát app khi không có gì đang ghi: báo Rust thoát ngay; không có tài liệu cũng được", async () => {
    const { result: h } = await setup();
    expect(h.current.notes).toBeNull();
    act(() => tauri.emit("app://exit-requested", null));
    await flush();
    expect(tauri.calls.filter((c) => c.cmd === "exit_after_flush")).toHaveLength(1);
  });

  it("xuất ghi chú: hộp thoại lưu rồi export_notes với bản gốc hoặc bản mono", async () => {
    const { result: h } = await opened();
    let report: unknown;
    await act(async () => {
      report = await h.current.exportNotes("dst");
    });
    expect(report).toMatchObject({ annotations: 2 });
    const call = tauri.calls.find((c) => c.cmd === "export_notes")!;
    expect(call.args).toMatchObject({ pdf: "/d/doc-vi/doc.vi.mono.pdf", outDir: "/d/doc-vi", side: "dst", outPath: "/x/ghi-chu.pdf" });
    await act(async () => {
      await h.current.exportNotes("src");
    });
    expect(tauri.calls.filter((c) => c.cmd === "export_notes")[1].args).toMatchObject({ pdf: "/d/doc.pdf", side: "src" });
  });
});

describe("controller: dịch thêm", () => {
  const book = (extra: Partial<TranslateResult> = {}) =>
    result("/d/book.pdf", {
      pages: "21-42",
      total_pages: 634,
      segments: [
        {
          pages: "21-42",
          model: "openai/stub",
          finished_at: "lần 1",
          translate_s: 90,
          setup_s: 5,
          glossary_usd: 0.01,
          translate_usd: 0.04,
        },
      ],
      ...extra,
    });
  async function opened(r: TranslateResult = book()) {
    tauri.probes.set("/d/book.pdf", { result: r, out_dir: "/d/book-vi", mono: "/d/book-vi/book.vi.mono.pdf" });
    const hook = await setup();
    await act(async () => hook.result.current.openPdf("/d/book.pdf"));
    await flush();
    return hook;
  }

  /** Translating another file (a.pdf), then back to reading book.pdf: the book's job is queued after job a. */
  async function runOther(h: { current: ReturnType<typeof useController> }) {
    await act(async () => h.current.openPdf("/d/a.pdf"));
    await act(async () => void h.current.translate());
    await flush();
    await act(async () => h.current.openPdf("/d/book.pdf"));
    await flush();
  }

  it("job dịch thêm: start_translate mang append, đúng dải trang, thư mục bản dịch; không mang cache của Cài đặt", async () => {
    const { result: h } = await opened();
    let ok = false;
    await act(async () => void (ok = await h.current.appendPages("43-62", 634)));
    await flush();
    expect(ok).toBe(true);
    const [s] = starts();
    expect(s.input).toBe("/d/book.pdf");
    expect(s.options).toMatchObject({ append: true, rebuild: false, pages: "43-62", out: "/d/book-vi" });
    expect(h.current.state.queue.jobs[0]).toMatchObject({ kind: "append", pages: "43-62" });
  });

  it("job dịch thêm giữ dải trang chụp dù Cài đặt đổi sau đó", async () => {
    const { result: h } = await opened();
    await runOther(h);
    await act(async () => void h.current.appendPages("43-62", 634)); // queued after the running job a
    await act(async () => h.current.changeSettings({ pages: "1-3" }));
    await finish(starts()[0].jobId, result("/d/a.pdf"));
    expect(starts()[1].options).toMatchObject({ append: true, pages: "43-62", out: "/d/book-vi" });
  });

  it("bỏ trang đã dịch và trang đã có trong hàng đợi; không còn gì thì báo, không xếp job", async () => {
    const { result: h } = await opened();
    let ok = true;
    await act(async () => void (ok = await h.current.appendPages("21-42", 634)));
    expect(ok).toBe(false);
    expect(h.current.state.notice).toContain("đã được dịch rồi");
    expect(h.current.state.queue.jobs).toHaveLength(0);
    await act(async () => void (ok = await h.current.appendPages("30-50", 634))); // only 43-50 are new
    await flush();
    expect(h.current.state.queue.jobs[0]).toMatchObject({ kind: "append", pages: "43-50" });
    await act(async () => void (ok = await h.current.appendPages("45-46", 634)));
    expect(ok).toBe(false);
    expect(h.current.state.notice).toContain("đã có trong hàng đợi");
    await act(async () => void (ok = await h.current.appendPages("700-800", 634)));
    expect(ok).toBe(false);
    expect(h.current.state.notice).toContain("không có trang nào");
    await act(async () => void (ok = await h.current.appendPages("a-b", 634)));
    expect(ok).toBe(false);
    expect(h.current.state.error?.message).toContain("chưa đúng");
  });

  it("dịch thêm khi job dịch thêm đang chờ: hợp trang và báo; khi đang chạy: xếp job mới", async () => {
    const { result: h } = await opened();
    await runOther(h); // job a is running
    await act(async () => void h.current.appendPages("43-50", 634));
    await act(async () => void h.current.appendPages("60-62", 634));
    expect(h.current.state.queue.jobs.filter((j) => j.pdf === "/d/book.pdf")).toHaveLength(1);
    expect(h.current.state.queue.jobs.find((j) => j.pdf === "/d/book.pdf")?.pages).toBe("43-50,60-62");
    expect(h.current.state.notice).toContain("Đã thêm vào lần dịch đang chờ");
    await finish(starts()[0].jobId, result("/d/a.pdf"));
    expect(starts()[1].options).toMatchObject({ append: true, pages: "43-50,60-62" }); // the book job is running
    await act(async () => void h.current.appendPages("100-110", 634));
    const jobs = h.current.state.queue.jobs.filter((j) => j.pdf === "/d/book.pdf");
    expect(jobs.map((j) => [j.phase, j.pages])).toEqual([
      ["running", "43-50,60-62"],
      ["waiting", "100-110"],
    ]);
  });

  it("dựng lại không bị nuốt bởi job dịch thêm: xếp sau nó và báo", async () => {
    const { result: h } = await opened();
    await act(async () => void h.current.appendPages("43-62", 634));
    await flush();
    await act(async () => void h.current.rebuild());
    await flush();
    const jobs = h.current.state.queue.jobs.filter((j) => j.pdf === "/d/book.pdf");
    expect(jobs.map((j) => j.kind)).toEqual(["append", "rebuild"]);
    expect(h.current.state.notice).toContain("sau lần dịch thêm");
    // after the append finishes, the rebuild runs, with the translation folder
    await finish(starts()[0].jobId, book({ pages: "21-62", appended: "43-62" }));
    expect(starts()[1].options).toMatchObject({ rebuild: true, out: "/d/book-vi" });
  });

  it("chưa có bản dịch: lần dịch đầu của cuốn sách là dịch thường với đúng dải trang; dịch thêm khi lần đầu còn chờ thì xếp job append", async () => {
    const { result: h } = await setup();
    await act(async () => h.current.openPdf("/d/new.pdf"));
    await act(async () => void h.current.appendPages("21-42", 634));
    await flush();
    expect(starts()[0].options).toMatchObject({ append: false, pages: "21-42", out: null });
    await act(async () => void h.current.appendPages("43-62", 634));
    expect(h.current.state.queue.jobs.map((j) => [j.kind, j.pages])).toEqual([
      ["translate", "21-42"],
      ["append", "43-62"],
    ]);
  });

  it('"Dịch lại cả bản" của cuốn dịch nhiều phần chỉ dịch lại các trang đã dịch', async () => {
    const twoParts = book({
      pages: "21-62",
      segments: [
        ...(book().segments ?? []),
        {
          pages: "43-62",
          model: "openai/stub",
          finished_at: "lần 2",
          translate_s: 80,
          setup_s: 5,
          glossary_usd: 0.01,
          translate_usd: 0.03,
        },
      ],
    });
    const { result: h } = await opened(twoParts);
    await act(async () => h.current.changeSettings({ pages: "1-3" })); // the Settings page field is not used
    await act(async () => void h.current.translate());
    await flush();
    expect(starts()[0].options).toMatchObject({ append: false, rebuild: false, pages: "21-62", out: null }); // default folder next to the original file
  });

  it("dịch lại cuốn chỉ có một phần vẫn đọc Cài đặt như cũ", async () => {
    const { result: h } = await opened();
    await act(async () => h.current.changeSettings({ pages: "1-3" }));
    await act(async () => void h.current.translate());
    await flush();
    expect(starts()[0].options).toMatchObject({ pages: "1-3", out: null });
  });

  it("kiểm cú pháp trang cho mọi loại job: dải hỏng không xếp được và job không chạy", async () => {
    const { result: h } = await opened();
    await act(async () => h.current.changeSettings({ pages: "x-y" }));
    await act(async () => void h.current.translate());
    expect(h.current.state.error?.message).toContain("chưa đúng");
    expect(h.current.state.queue.jobs).toHaveLength(0);
  });

  it("dịch lại trang: giữ trang đã dịch trong dải, mang chế độ xuống start_translate; không có trang đã dịch thì bỏ chế độ", async () => {
    const { result: h } = await opened();
    let ok = false;
    await act(async () => void (ok = await h.current.appendPages("40-45", 634, null, undefined, "reuse")));
    await flush();
    expect(ok).toBe(true);
    expect(starts()[0].options).toMatchObject({ append: true, pages: "40-45", retranslate: "reuse" });
    await act(async () => void h.current.appendPages("100-101", 634, null, undefined, "fresh"));
    expect(h.current.state.queue.jobs.find((j) => j.pages === "100-101")?.options.retranslate).toBeNull();
  });

  it("dịch lại trang mà trang đó đã chờ trong hàng đợi thì báo, không xếp job", async () => {
    const { result: h } = await opened();
    await runOther(h);
    await act(async () => void h.current.appendPages("21-22", 634, null, undefined, "fresh"));
    expect(h.current.state.queue.jobs.find((j) => j.pdf === "/d/book.pdf")).toMatchObject({
      pages: "21-22",
      options: { retranslate: "fresh" },
    });
    let ok = true;
    await act(async () => void (ok = await h.current.appendPages("21", 634, null, undefined, "fresh")));
    expect(ok).toBe(false);
    expect(h.current.state.notice).toContain("đã có trong hàng đợi");
  });

  it("dịch lại xong: thông báo trang đã dịch lại", async () => {
    const { result: h } = await opened();
    await act(async () => void h.current.appendPages("21-22", 634, null, undefined, "reuse"));
    await flush();
    await finish(starts()[0].jobId, book({ retranslated: "21-22", retranslate_mode: "reuse" }));
    expect(h.current.state.notice).toContain("Đã dịch lại trang 21-22");
  });

  it("dịch thêm xong: bản dịch mới, thông báo trang đã thêm, nạp lại bản đồ và mốc; hỏng thì báo bản cũ còn nguyên", async () => {
    const { result: h } = await opened();
    const mapLoads = () => tauri.calls.filter((c) => c.cmd === "load_paragraph_map").length;
    const before = mapLoads();
    await act(async () => void h.current.appendPages("43-62", 634));
    await flush();
    await finish(starts()[0].jobId, book({ pages: "21-62", appended: "43-62", finished_at: "lần 2" }));
    expect(h.current.state.translation?.result.pages).toBe("21-62");
    expect(h.current.state.translation?.date).toBe("lần 2");
    expect(h.current.state.notice).toContain("Đã dịch thêm trang 43-62");
    expect(mapLoads()).toBeGreaterThan(before);
    await act(async () => void h.current.appendPages("63-80", 634));
    await flush();
    const id = starts()[1].jobId;
    await event(id, { type: "error", message: "bản dịch làm trước khi có bộ nhớ", log_path: null });
    await exit(id, 1);
    await flush();
    expect(h.current.state.error?.message).toContain("Dịch thêm không thành công");
    expect(h.current.state.error?.message).toContain("Bản dịch cũ vẫn còn nguyên");
    expect(h.current.state.translation?.result.pages).toBe("21-62");
  });
});
