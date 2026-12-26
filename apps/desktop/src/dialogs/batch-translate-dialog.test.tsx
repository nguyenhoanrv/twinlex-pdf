// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { docView } from "../library/library-model";
import { emptyQueue } from "../state/queue";
import type { Settings } from "../state/store";
import type { EnvCheck, RecentView } from "../translate/client";
import { DEFAULT_SECONDS_PER_CHAR, DEFAULT_USD_PER_CHAR } from "../translate/estimate";
import { NO_DETECTION } from "../translate/source-lang";
import { BatchTranslateDialog } from "./batch-translate-dialog";
import type { CountPdf, PdfChars } from "./pdf-chars";

afterEach(cleanup);

const env: EnvCheck = {
  status: "ok",
  message: null,
  model: "openai/stub",
  fileModel: null,
  reviewModel: null,
  glossaryModel: null,
  customApiBase: false,
  missing: [],
  signedOut: [],
  keyVarsPresent: [],
  unverified: [],
};
// configured in the app: the env file is the managed file
const settings: Settings = {
  envFile: "/x/stub.env",
  model: "openai/stub",
  corePath: null,
  pages: "",
  noReview: false,
  notify: true,
  ignoreCache: false,
  theme: "system",
  provider: "openai",
  apiBase: null,
};
const modelContext = { managedPath: "/x/stub.env" };

const recent = (pdf: string, over: Partial<RecentView> = {}): RecentView => ({
  pdf,
  out_dir: pdf.replace(/\.pdf$/, "-vi"),
  date: "2026-11-20T10:00:00+07:00",
  total_pages: null,
  model: null,
  pages: null,
  status: "new",
  opened_at: "2026-11-20T10:00:00+07:00",
  last_page: null,
  last_read_at: null,
  title: null,
  title_vi: null,
  pdf_exists: true,
  outputs_exist: false,
  ...over,
});

/** Fake counter: each document has its own page count, 1000 characters per page; `resolve` returns the result when the test wants. */
function fakeCounter(pages: Record<string, number | Error>) {
  const pending = new Map<string, (v: PdfChars | Error) => void>();
  const countPdf = vi.fn<CountPdf>(
    (pdf) =>
      new Promise<PdfChars>((ok, fail) => {
        pending.set(pdf, (v) => (v instanceof Error ? fail(v) : ok(v)));
      }),
  );
  const resolveAll = async () => {
    await act(async () => {
      for (const [pdf, done] of pending) {
        const n = pages[pdf];
        done(n instanceof Error ? n : { numPages: n, chars: new Array<number>(n).fill(1000), detected: NO_DETECTION });
      }
      pending.clear();
    });
  };
  return { countPdf, resolveAll };
}

function setup(recents: RecentView[], counter: ReturnType<typeof fakeCounter>, over: { envCheck?: EnvCheck } = {}) {
  const onStart = vi.fn();
  render(
    <BatchTranslateDialog
      open
      modelContext={modelContext}
      docs={recents.map((r) => docView(r, emptyQueue))}
      settings={settings}
      envCheck={over.envCheck ?? env}
      core={{ status: "ok" }}
      history={[]}
      countPdf={counter.countPdf}
      onOpenSettings={vi.fn()}
      onStart={onStart}
      onClose={vi.fn()}
    />,
  );
  return { onStart };
}

const stat = (which: "time" | "cost") =>
  within(screen.getByRole("group", { name: "Ước tính" })).getByText((_, el) => el?.getAttribute("data-estimate") === which).textContent;
const usd = (n: number) => `~${n.toLocaleString("vi-VN", { minimumFractionDigits: 2, maximumFractionDigits: 2 })} USD`;

describe("hộp Dịch gộp", () => {
  it("liệt kê từng bài kèm ước tính, tổng cộng đúng; Bắt đầu gửi từng bài với ước tính và lựa chọn", async () => {
    const counter = fakeCounter({ "/d/a.pdf": 100, "/d/b.pdf": 60 });
    const { onStart } = setup([recent("/d/a.pdf", { title_vi: "Bài A" }), recent("/d/b.pdf", { title: "Bài B" })], counter);
    expect(screen.getAllByText("đang ước tính…")).toHaveLength(2);
    expect((screen.getByRole("button", { name: /^Bắt đầu dịch/ }) as HTMLButtonElement).disabled).toBe(true);
    await counter.resolveAll();
    const list = within(screen.getByRole("list", { name: "Các bài sẽ dịch" }));
    expect(list.getByText("Bài A")).toBeTruthy();
    expect(list.getByText(/^100 trang · /)).toBeTruthy();
    expect(list.getByText(/^60 trang · /)).toBeTruthy();
    // 160 pages × 1000 characters in total, no history yet: default coefficient
    expect(screen.getByText("Tổng cộng 160 trang")).toBeTruthy();
    expect(stat("cost")).toBe(usd(160000 * DEFAULT_USD_PER_CHAR));
    expect(stat("time")).toBe(`~${Math.round((160000 * DEFAULT_SECONDS_PER_CHAR) / 60)} phút`);
    expect(screen.getByTestId("estimate-note").textContent).toContain("ước tính thô");
    fireEvent.click(screen.getByRole("switch", { name: "Soát lại bản dịch" }));
    fireEvent.click(screen.getByRole("button", { name: "Bắt đầu dịch 2 bài" }));
    const [items, choice] = onStart.mock.calls[0];
    expect(items.map((i: { pdf: string }) => i.pdf)).toEqual(["/d/a.pdf", "/d/b.pdf"]);
    expect(items[0].estimate).toMatchObject({ pages: 100, rough: true });
    expect(choice).toEqual({ review: false, fresh: false, sourceLang: "auto" });
  });

  it("bài đã dịch, mất file hay không đọc được để ước tính: nêu lý do, không đếm, không xếp hàng", async () => {
    const counter = fakeCounter({ "/d/a.pdf": 4, "/d/bad.pdf": new Error("PDF hỏng") });
    const { onStart } = setup(
      [
        recent("/d/a.pdf"),
        recent("/d/done.pdf", { status: "ok", outputs_exist: true }),
        recent("/d/gone.pdf", { pdf_exists: false }),
        recent("/d/bad.pdf"),
      ],
      counter,
    );
    expect(counter.countPdf.mock.calls.map(([p]) => p)).toEqual(["/d/a.pdf", "/d/bad.pdf"]);
    await counter.resolveAll();
    expect(screen.getByText("Đã dịch. Mở bài để dịch thêm hoặc dịch lại.")).toBeTruthy();
    expect(screen.getByText("Không thấy file gốc.")).toBeTruthy();
    expect(screen.getByText(/Không đọc được PDF để ước tính: PDF hỏng/)).toBeTruthy();
    expect(screen.getByText("Tổng cộng 4 trang")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Bắt đầu dịch" }));
    expect(onStart.mock.calls[0][0].map((i: { pdf: string }) => i.pdf)).toEqual(["/d/a.pdf"]);
  });

  it("thiếu key thì khóa Bắt đầu", async () => {
    const counter = fakeCounter({ "/d/a.pdf": 4 });
    setup([recent("/d/a.pdf")], counter, { envCheck: { ...env, status: "missing_key", message: "Thiếu key." } });
    await counter.resolveAll();
    expect((screen.getByRole("button", { name: "Bắt đầu dịch" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByRole("button", { name: "Mở Cài đặt" })).toBeTruthy();
  });
});
