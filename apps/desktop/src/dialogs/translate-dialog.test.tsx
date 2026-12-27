// @vitest-environment happy-dom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { buildChapters } from "../pdf/chapters";
import fixture from "../pdf/fixtures/optimization-toc.json";
import type { OutlineNode } from "../pdf/outline";
import { emptySet, fromRanges, type PageSet } from "../pdf/page-set";
import type { AppState, Settings, Translation } from "../state/store";
import type { EnvCheck } from "../translate/client";
import { ROUGH_NOTE } from "../translate/estimate";
import type { RunRecord } from "../translate/sidecar";
import { NO_DETECTION } from "../translate/source-lang";
import { TranslateDialog, type TranslateRequest } from "./translate-dialog";
import type { BookView } from "./use-book-plan";

afterEach(cleanup);

const chapters = buildChapters(fixture.outline as OutlineNode[], fixture.numPages);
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
const coreOk: AppState["core"] = { status: "ok" };

const translation = (pages: string | null): Translation => ({
  mono: "/a/book-vi/book.vi.mono.pdf",
  date: "2026-11-20T10:00:00+07:00",
  result: {
    status: "ok",
    input: "/a/book.pdf",
    out_dir: "/a/book-vi",
    pages,
    outputs: [],
    finished_at: "2026-11-20T10:00:00+07:00",
    run_id: "r1",
    run_ids: ["r1"],
    title: null,
    title_vi: null,
    paragraph_count: 120,
  },
});

const zero = { prompt_tokens: 0, completion_tokens: 0, calls: 0, cost_usd: 0 };
/** One runs.jsonl line with the same model: 22 000 characters, 0.42 USD, 420 seconds. */
const run: RunRecord = {
  pdf: "/a/sach.pdf",
  out_dir: "/a/sach-vi",
  run_id: "r1",
  kind: "translate",
  status: "ok",
  started_at: "2026-11-20T10:00:00+07:00",
  finished_at: "2026-11-20T10:07:00+07:00",
  model: "openai/stub",
  review_model: "openai/stub",
  pages: "21-42",
  page_count: 22,
  chars: 22000,
  usage: { glossary: zero, draft: zero, review: zero },
  cost_usd: 0.42,
  timing: { ocr_s: null, glossary_s: 20, translate_s: 400, map_s: null },
  reviewed_items: 0,
  changed_items: 0,
};

function makeBook(over: Partial<BookView> = {}): BookView {
  return {
    numPages: 634,
    chapters,
    translated: emptySet,
    queued: emptySet,
    segments: [],
    chars: () => 2000,
    request: vi.fn(),
    version: 0,
    detected: NO_DETECTION,
    ...over,
  };
}

interface Setup {
  book?: Partial<BookView>;
  settings?: Partial<Settings>;
  envCheck?: EnvCheck | null;
  core?: AppState["core"];
  translation?: Translation | null;
  preselectPage?: number | null;
  preselectScope?: "chapter" | "page";
  runs?: RunRecord[];
  queueBusy?: boolean;
}

function setup(over: Setup = {}) {
  const onStart = vi.fn<(r: TranslateRequest) => void>();
  const onOpenSettings = vi.fn();
  const book = makeBook(over.book);
  const translated = over.translation ?? null;
  const utils = render(
    <TranslateDialog
      open
      modelContext={modelContext}
      fileName="book.pdf"
      settings={{ ...settings, ...over.settings }}
      envCheck={over.envCheck === undefined ? env : over.envCheck}
      core={over.core ?? coreOk}
      history={over.runs ?? []}
      translation={translated}
      book={book}
      preselectPage={over.preselectPage ?? null}
      preselectScope={over.preselectScope}
      queueBusy={over.queueBusy}
      onOpenSettings={onOpenSettings}
      onStart={onStart}
      onClose={vi.fn()}
    />,
  );
  return { onStart, onOpenSettings, book, ...utils };
}

/** Chapters and the page field are behind "Chọn trang". */
const pickPages = () => {
  const tab = screen.queryByRole("button", { name: "Chọn trang" });
  if (tab && tab.getAttribute("aria-pressed") !== "true") fireEvent.click(tab);
};
const checkbox = (name: string) => {
  pickPages();
  return within(screen.getByRole("list", { name: "Chương của tài liệu" })).getByRole("checkbox", { name: new RegExp(`^${name}`) });
};
const start = () => screen.getByRole("button", { name: /^(Dịch \d+ trang|Bắt đầu dịch|Chưa chọn trang)$/ }) as HTMLButtonElement;
const stat = (which: "pages" | "time" | "cost") =>
  which === "pages"
    ? (/\d+/.exec(start().textContent ?? "")?.[0] ?? null)
    : (within(screen.getByRole("group", { name: "Ước tính" })).queryByText((_, el) => el?.getAttribute("data-estimate") === which)
        ?.textContent ?? null);
const pagesInput = () => {
  pickPages();
  return screen.getByLabelText(/Hoặc gõ số trang|^Số trang/) as HTMLInputElement;
};
/** Source language and the switches are folded under "Tùy chọn khác". */
const openMore = () => {
  const trigger = screen.getByRole("button", { name: /^Tùy chọn khác/ });
  if (trigger.getAttribute("aria-expanded") !== "true") fireEvent.click(trigger);
};
const lastRequest = (fn: ReturnType<typeof setup>["onStart"]) => fn.mock.lastCall?.[0];

describe("hộp Dịch: chọn chương và trang", () => {
  it("chưa chọn gì và chưa có bản dịch: dịch cả tài liệu, ước tính cho cả cuốn", async () => {
    const { onStart } = setup();
    expect(stat("pages")).toBe("634");
    expect(stat("cost")).toMatch(/^~[\d,]+ USD$/);
    expect(stat("time")).toMatch(/^~\d+ giờ/);
    expect(start().textContent).toBe("Dịch 634 trang");
    expect(screen.getByRole("heading", { name: "Dịch sang tiếng Việt" })).toBeTruthy();
    fireEvent.click(start());
    await waitFor(() => expect(onStart).toHaveBeenCalledTimes(1));
    expect(lastRequest(onStart)).toMatchObject({ pages: null, append: false, numPages: 634, choice: { review: true, fresh: false } });
  });

  it("chọn hai chương: số trang là của hai chương, Bắt đầu gửi dải trang hợp", () => {
    const { onStart } = setup();
    fireEvent.click(checkbox("Introduction"));
    fireEvent.click(checkbox("Derivatives and Gradients"));
    expect(stat("pages")).toBe("42");
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "21-62", append: true });
  });

  it("chương đã dịch tích được và ghi Đã dịch; chọn thì tách Dịch mới và Dịch lại, mặc định dùng lại câu đã lưu", () => {
    const translated: PageSet = fromRanges([[21, 50]]);
    const { onStart } = setup({ translation: translation("21-50"), book: { translated } });
    expect(checkbox("Introduction").getAttribute("aria-disabled")).not.toBe("true");
    expect(checkbox("Introduction").getAttribute("aria-checked")).toBe("false");
    expect(within(checkbox("Introduction").parentElement!).getByText("Đã dịch")).toBeTruthy();
    expect(screen.getAllByText("Dịch một phần").length).toBeGreaterThan(0);
    expect(screen.queryByRole("switch", { name: "Dịch lại bằng câu mới" })).toBeNull();
    expect(screen.queryByRole("switch", { name: "Dịch lại từ đầu" })).toBeNull();
    fireEvent.click(checkbox("Derivatives and Gradients"));
    expect(stat("pages")).toBe("20");
    const summary = within(screen.getByTestId("translate-summary"));
    expect(summary.getByText(/^Dịch mới 12 trang/).textContent).toContain("51–62");
    expect(summary.getByText(/^Dịch lại 8 trang/).textContent).toContain("43–50");
    expect(screen.getByRole("switch", { name: "Dịch lại bằng câu mới" }).getAttribute("aria-checked")).toBe("false");
    expect(start().textContent).toBe("Dịch 20 trang");
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "43-62", append: true, retranslate: "reuse" });
  });

  it("chương trong hàng đợi ghi Trong hàng đợi và bị khóa; trang đang chờ không tính vào số trang", () => {
    setup({
      book: {
        queued: fromRanges([
          [21, 42],
          [43, 50],
        ]),
      },
    });
    expect(checkbox("Introduction").getAttribute("aria-disabled")).toBe("true");
    expect(within(checkbox("Introduction").parentElement!).getByText("Trong hàng đợi")).toBeTruthy();
    fireEvent.click(checkbox("Derivatives and Gradients"));
    expect(stat("pages")).toBe("12");
  });

  it("trang gõ tay cộng thêm vào chương đã chọn", () => {
    const { onStart } = setup();
    fireEvent.click(checkbox("Derivatives and Gradients"));
    fireEvent.change(pagesInput(), { target: { value: "100-101, 43" } });
    expect(stat("pages")).toBe("22");
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "43-62,100-101", append: true });
  });

  it("đã có bản dịch một phần mà không chọn gì: mọi trang chưa dịch, không bao giờ ngầm dịch lại", () => {
    const { onStart } = setup({ translation: translation("21-42"), book: { translated: fromRanges([[21, 42]]) } });
    expect(screen.queryByRole("button", { name: "Dịch thêm" })).toBeNull();
    expect(stat("pages")).toBe("612");
    expect(screen.queryByText(/^Dịch lại \d+ trang/)).toBeNull();
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "1-20,43-634", append: true, retranslate: null });
  });

  it("gõ tay trang đã dịch lẫn trang mới: tách đúng hai dòng; bật câu mới thì gửi fresh và tính tiền cả trang dịch lại", () => {
    const { onStart } = setup({
      translation: translation("1-30"),
      book: { chapters: [], translated: fromRanges([[1, 30]]), chars: () => 1000 },
      runs: [run],
    });
    fireEvent.change(pagesInput(), { target: { value: "5-8, 31" } });
    expect(screen.getByText(/^Dịch mới 1 trang/).textContent).toContain("31");
    expect(screen.getByText(/^Dịch lại 4 trang/).textContent).toContain("5–8");
    // reuse: only the new page costs money (1000 characters at 0.42 USD per 22 000)
    expect(stat("cost")).toBe("~0,02 USD");
    fireEvent.click(screen.getByRole("switch", { name: "Dịch lại bằng câu mới" }));
    expect(stat("cost")).toBe("~0,10 USD");
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "5-8,31", append: true, retranslate: "fresh" });
  });

  it("link chọn nhanh: Mọi trang đã dịch điền ô trang, Mọi trang chưa dịch xóa lựa chọn", () => {
    setup({ translation: translation("21-62"), book: { translated: fromRanges([[21, 62]]) } });
    fireEvent.click(checkbox("Introduction"));
    fireEvent.click(screen.getByRole("button", { name: "Chọn mọi trang đã dịch" }));
    expect(pagesInput().value).toBe("21-62");
    expect(checkbox("Introduction").getAttribute("aria-checked")).toBe("false");
    expect(screen.getByText(/^Dịch lại 42 trang/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /^Phần chưa dịch/ }));
    expect(stat("pages")).toBe("592");
  });

  it("bản dịch đã phủ cả tài liệu: không có gì để dịch cho tới khi chọn trang dịch lại", () => {
    const { onStart } = setup({ translation: translation(null), book: { translated: fromRanges([[1, 634]]) } });
    expect(screen.getByRole("heading", { name: "Dịch sang tiếng Việt" })).toBeTruthy();
    expect(screen.getByText("Mọi trang đã dịch. Chọn trang để dịch lại.")).toBeTruthy();
    expect(start().disabled).toBe(true);
    fireEvent.click(checkbox("Introduction"));
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "21-42", append: true, retranslate: "reuse" });
  });

  it("mở từ băng chưa dịch: chương chứa trang được chọn sẵn; không có mục lục thì điền ô trang", () => {
    setup({ preselectPage: 50 });
    expect(checkbox("Derivatives and Gradients").getAttribute("aria-checked")).toBe("true");
    expect(pagesInput().value).toBe("");
    expect(stat("pages")).toBe("20");
    cleanup();
    // chapter "Derivatives and Gradients" (43–62) translated in part: only its untranslated pages, no page translated again
    setup({ translation: translation("43-50"), book: { translated: fromRanges([[43, 50]]) }, preselectPage: 55 });
    expect(checkbox("Derivatives and Gradients").getAttribute("aria-checked")).toBe("false");
    expect(pagesInput().value).toBe("51-62");
    expect(screen.queryByText(/^Dịch lại \d+ trang/)).toBeNull();
    cleanup();
    const { onStart } = setup({ book: { chapters: [] }, preselectPage: 7 });
    expect(pagesInput().value).toBe("7");
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "7", append: true });
  });
});

describe("hộp Dịch: mở từ một trang", () => {
  it("chuột phải trang đã dịch: ô gõ là đúng trang đó, không thay bằng chương; tóm tắt Dịch lại 1 trang", () => {
    const { onStart } = setup({
      translation: translation("1-30"),
      book: { translated: fromRanges([[1, 30]]) },
      preselectPage: 6,
      preselectScope: "page",
    });
    expect(pagesInput().value).toBe("6");
    expect(screen.getByText(/^Dịch lại 1 trang/).textContent).toContain("6");
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "6", append: true, retranslate: "reuse" });
  });
});

describe("hộp Dịch: bản dịch không có bản đồ đoạn", () => {
  it("chỉ dịch lại cả phần đã dịch, theo đường cũ, có công tắc Dịch lại từ đầu", () => {
    const old = translation("21-62");
    const { onStart } = setup({
      translation: { ...old, result: { ...old.result, paragraph_count: undefined, paragraph_map_error: "hỏng" } },
      book: { translated: fromRanges([[21, 62]]) },
    });
    expect(screen.getByTestId("translate-legacy")).toBeTruthy();
    expect(screen.queryByRole("list", { name: "Chương của tài liệu" })).toBeNull();
    expect(stat("pages")).toBe("42");
    openMore();
    fireEvent.click(screen.getByRole("switch", { name: "Dịch lại từ đầu" }));
    fireEvent.click(start());
    expect(lastRequest(onStart)).toMatchObject({ pages: "21-62", append: false, choice: { fresh: true } });
  });
});

describe("hộp Dịch: ô trang", () => {
  it("lỗi chỉ hiện sau khi rời ô, nói rõ lý do và cách sửa; sửa xong thì hết lỗi", () => {
    const { onStart } = setup({ book: { chapters: [], numPages: 26 } });
    fireEvent.change(pagesInput(), { target: { value: "1-40" } });
    expect(screen.queryByText(/vượt quá/)).toBeNull();
    fireEvent.blur(pagesInput());
    expect(screen.getByText("Trang 40 vượt quá 26 trang của tài liệu.")).toBeTruthy();
    expect(pagesInput().getAttribute("aria-invalid")).toBe("true");
    expect(stat("pages")).toBeNull();
    fireEvent.change(pagesInput(), { target: { value: "1-3;7" } });
    expect(screen.getByText(/Dùng dấu phẩy hoặc gạch ngang, ví dụ 1-3, 7\./)).toBeTruthy();
    fireEvent.click(start());
    expect(onStart).not.toHaveBeenCalled();
    fireEvent.change(pagesInput(), { target: { value: "1-3, 7" } });
    expect(screen.queryByText(/Dùng dấu phẩy/)).toBeNull();
    expect(stat("pages")).toBe("4");
  });

  it("gõ sai rồi bấm Bắt đầu ngay (chưa rời ô): hiện lỗi, đưa focus về ô, không bắt đầu", () => {
    const { onStart } = setup({ book: { chapters: [] } });
    fireEvent.change(pagesInput(), { target: { value: "x-y" } });
    fireEvent.click(start());
    expect(onStart).not.toHaveBeenCalled();
    expect(screen.getByText(/không phải số trang/)).toBeTruthy();
    expect(document.activeElement).toBe(pagesInput());
  });

  it("Enter trong ô trang là Bắt đầu", () => {
    const { onStart } = setup({ book: { chapters: [] } });
    fireEvent.change(pagesInput(), { target: { value: "5-9" } });
    fireEvent.submit(pagesInput().closest("form")!);
    expect(lastRequest(onStart)).toMatchObject({ pages: "5-9", append: true });
  });
});

describe("hộp Dịch: ước tính", () => {
  it("chưa có lịch sử: hệ số mặc định và ghi ước tính thô", () => {
    setup();
    expect(screen.getByTestId("estimate-note").textContent).toContain(ROUGH_NOTE);
  });

  it("có lịch sử cùng model: ước tính theo hệ số của các lần đó, không ghi thô", () => {
    setup({ translation: translation("21-42"), book: { translated: fromRanges([[21, 42]]), chars: () => 1000 }, runs: [run] });
    fireEvent.click(checkbox("Derivatives and Gradients"));
    // 22 000 characters cost 0.42 USD in 420 seconds; 20 new pages × 1000 characters = 20 000 characters
    expect(stat("pages")).toBe("20");
    expect(stat("cost")).toBe("~0,38 USD");
    expect(stat("time")).toBe("~6 phút");
    expect(screen.queryByTestId("estimate-note")).toBeNull();
  });

  it("tắt lượt soát thì ước tính đổi (lịch sử cùng model chỉ có lần có soát: về hệ số thô) và lựa chọn đi kèm lần dịch", () => {
    const { onStart } = setup({ book: { chars: () => 1000 }, runs: [run] });
    fireEvent.click(checkbox("Introduction"));
    expect(screen.queryByTestId("estimate-note")).toBeNull();
    openMore();
    fireEvent.click(screen.getByRole("switch", { name: "Soát lại bản dịch" }));
    expect(screen.getByTestId("estimate-note").textContent).toContain(ROUGH_NOTE);
    fireEvent.click(start());
    expect(lastRequest(onStart)?.choice).toEqual({ review: false, fresh: false, sourceLang: "auto" });
  });

  it("lượt soát mặc định lấy từ Cài đặt", () => {
    setup({ settings: { noReview: true } });
    openMore();
    expect(screen.getByRole("switch", { name: "Soát lại bản dịch" }).getAttribute("aria-checked")).toBe("false");
  });

  it("đang đếm chữ: ô ước tính chờ, yêu cầu đếm đúng các trang sẽ dịch", () => {
    const { book } = setup({ book: { chars: () => null } });
    fireEvent.click(checkbox("Introduction"));
    expect(screen.queryByRole("group", { name: "Ước tính" })).toBeNull();
    expect(screen.getByTestId("estimate-note").textContent).toContain("Đang đếm chữ");
    expect(book.request).toHaveBeenLastCalledWith(fromRanges([[21, 42]]));
  });
});

describe("hộp Dịch: khóa và hàng đợi", () => {
  it("thiếu key: khóa Bắt đầu, nói lý do kèm Mở Cài đặt", () => {
    const missing: EnvCheck = {
      ...env,
      status: "missing_key",
      message: "File cấu hình thiếu key",
      missing: [{ model: "openai/stub", keyVar: "OPENAI_API_KEY" }],
    };
    const { onStart, onOpenSettings } = setup({ envCheck: missing });
    expect(start().disabled).toBe(true);
    expect(screen.getByText(/Chưa nhập API key cho model openai\/stub/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Mở Cài đặt" }));
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
    fireEvent.submit(start().closest("form")!);
    expect(onStart).not.toHaveBeenCalled();
  });

  it("chưa cấu hình model, còn file .env cũ hay thiếu lõi: khóa Bắt đầu", () => {
    setup({ settings: { envFile: null }, envCheck: null });
    expect(start().disabled).toBe(true);
    expect(screen.getByText(/Chưa chọn AI để dịch/)).toBeTruthy();
    cleanup();
    setup({ settings: { envFile: "/Users/a/keys.env" } });
    expect(start().disabled).toBe(true);
    expect(screen.getByText(/không dùng file .env bạn chọn trước đây nữa/)).toBeTruthy();
    cleanup();
    setup({ core: { status: "missing", error: "không thấy" } });
    expect(start().disabled).toBe(true);
    expect(screen.getByText(/Chưa tìm thấy lõi dịch/)).toBeTruthy();
  });

  it("bài khác đang dịch: báo bài này tự chạy khi tới lượt; không có bộ chọn model thì ghi tên model", () => {
    setup({ queueBusy: true });
    expect(screen.getByText(/sẽ tự chạy khi tới lượt/)).toBeTruthy();
    expect(screen.getByText("Model openai/stub.")).toBeTruthy();
  });

  it("thân hộp cuộn, chân hộp nằm ngoài vùng cuộn", () => {
    setup();
    const body = screen.getByTestId("translate-body");
    expect(body.className).toContain("overflow-y-auto");
    expect(body.contains(start())).toBe(false);
  });
});

describe("hộp Dịch: ngôn ngữ nguồn", () => {
  const ja = { lang: "ja", letters: 2000, ambiguousCjk: false } as const;
  const sourceLine = () => screen.getByTestId("source-lang-line").textContent;

  it("tài liệu tiếng Nhật: hiện 'Tiếng Nhật (tự nhận)' và gửi auto (lõi tự nhận lại)", async () => {
    const { onStart } = setup({ book: { detected: ja } });
    openMore();
    expect(sourceLine()).toBe("Ngôn ngữ nguồn: Tiếng Nhật (tự nhận)");
    fireEvent.click(start());
    await waitFor(() => expect(onStart).toHaveBeenCalledTimes(1));
    expect(lastRequest(onStart)?.choice.sourceLang).toBe("auto");
  });

  it("chưa có chữ (bản scan): 'tự nhận khi OCR'; ít chữ: lõi sẽ tự nhận khi dịch", () => {
    const { unmount } = setup();
    openMore();
    expect(sourceLine()).toBe("Ngôn ngữ nguồn: tự nhận khi OCR");
    unmount();
    setup({ book: { detected: { lang: null, letters: 120, ambiguousCjk: false } } });
    openMore();
    expect(sourceLine()).toMatch(/chưa đủ chữ để đoán/);
  });

  it("chọn tay Tiếng Anh ghi đè điều đoán và đi cùng lần dịch", async () => {
    const { onStart } = setup({ book: { detected: ja } });
    openMore();
    fireEvent.click(screen.getByRole("button", { name: "Tiếng Anh" }));
    expect(sourceLine()).toBe("Ngôn ngữ nguồn: Tiếng Anh (bạn chọn)");
    fireEvent.click(start());
    await waitFor(() => expect(onStart).toHaveBeenCalledTimes(1));
    expect(lastRequest(onStart)?.choice.sourceLang).toBe("en");
  });

  it("ước tính theo ngôn ngữ: tiếng Nhật không dùng hệ số tiếng Anh", () => {
    setup({ book: { detected: ja, chars: () => 3200, numPages: 10 }, runs: [] });
    openMore();
    expect(stat("cost")).toMatch(/^~0,14 USD$|^~0,15 USD$|^~0,1\d USD$/);
  });

  it("dịch thêm vào bản dịch tiếng Nhật: ngôn ngữ theo bản dịch đã có, không có ô chọn", () => {
    setup({
      translation: { ...translation("1-5"), result: { ...translation("1-5").result, source_lang: "ja" } },
      book: { detected: { lang: "en", letters: 900, ambiguousCjk: false } },
    });
    openMore();
    expect(sourceLine()).toBe("Ngôn ngữ nguồn: Tiếng Nhật (theo bản dịch đã có)");
    expect(screen.queryByRole("button", { name: "Tiếng Anh" })).toBeNull();
  });
});
