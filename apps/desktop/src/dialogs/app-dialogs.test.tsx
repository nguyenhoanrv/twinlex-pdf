// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ProviderInfo } from "@twinlex/contracts/model-catalog";
import { afterEach, describe, expect, it, vi } from "vitest";
import { emptySet } from "../pdf/page-set";
import type { Controller } from "../state/controller";
import { type AppState, initialState } from "../state/store";
import type { CatalogRequest, EnvCheck, RecentView } from "../translate/client";
import { NO_DETECTION } from "../translate/source-lang";
import { type AppDialogs, useAppDialogs } from "./app-dialogs";
import type { CountPdf } from "./pdf-chars";
import type { SettingsServices } from "./settings-dialog";
import type { BookView } from "./use-book-plan";
import type { ModelServices } from "./use-model-catalog";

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
  keyVarsPresent: [],
  unverified: [],
};

function fakeController(over: Partial<AppState> = {}): Controller {
  const async = () => vi.fn(async () => undefined);
  return {
    state: {
      ...initialState,
      settingsLoaded: true,
      core: { status: "ok" },
      envCheck: env,
      settings: { ...initialState.settings, envFile: "/x/a.env", provider: "openai", model: "openai/stub" },
      modelConfig: { path: "/x/a.env", exists: true },
      modelConfigLoaded: true,
      doc: { path: "/d/book.pdf" },
      ...over,
    },
    dispatch: vi.fn(),
    flushAll: vi.fn(async () => undefined),
    pickPdf: async(),
    forgetRecent: async(),
    openPdf: vi.fn(),
    openOrAdd: async(),
    translate: vi.fn(async () => true),
    appendPages: vi.fn(async () => true),
    translateFiles: vi.fn(async () => 1),
    rebuild: async(),
    cancelJob: vi.fn(async () => null),
    removeJob: vi.fn(() => null),
    restoreJob: vi.fn(() => false),
    retryJob: vi.fn(),
    reportPage: vi.fn(),
    refreshRunStats: async(),
    cancel: async(),
    closeDoc: vi.fn(),
    changeSettings: vi.fn(),
    pickCore: async(),
    recheckCore: async(),
    recheckEnv: async(),
    exportNotes: vi.fn(async () => null),
    notes: null,
    chat: null,
    overrides: null,
    userGlossary: null,
    baseline: null,
  };
}

const book: BookView = {
  numPages: 30,
  chapters: [],
  translated: emptySet,
  queued: emptySet,
  segments: [],
  chars: () => 1000,
  request: () => undefined,
  version: 0,
  detected: NO_DETECTION,
};
const services: SettingsServices = {
  pickFile: async () => null,
  checkCore: async () => ({
    command: { source: "installed", program: "p", prefix: [], cwd: null, display: "p" },
    version: "1",
    skipped: [],
  }),
  copyText: async () => undefined,
};

function Harness({ controller, countPdf, onReady }: { controller: Controller; countPdf?: CountPdf; onReady(d: AppDialogs): void }) {
  const dialogs = useAppDialogs(controller, book, { countPdf, settingsServices: services });
  onReady(dialogs);
  return <>{dialogs.element}</>;
}

function setup(controller = fakeController(), countPdf?: CountPdf) {
  let dialogs!: AppDialogs;
  render(<Harness controller={controller} countPdf={countPdf} onReady={(d) => (dialogs = d)} />);
  return { controller, open: () => dialogs };
}

describe("một cửa dịch", () => {
  it("chỉ hộp thoại (và Thử lại của hàng đợi) gọi các lệnh xếp lần dịch của controller", () => {
    const sources = import.meta.glob(["../**/*.{ts,tsx}", "!../**/*.test.{ts,tsx}", "!../test/**"], {
      query: "?raw",
      import: "default",
      eager: true,
    }) as Record<string, string>;
    expect(Object.keys(sources).length).toBeGreaterThan(20);
    const callers = Object.entries(sources)
      .filter(([, text]) => /\.(translate|appendPages|translateFiles)\(/.test(text))
      .map(([path]) => path);
    expect(callers).toEqual(["./app-dialogs.tsx"]);
  });

  it("Bắt đầu: đóng hộp và xếp lần dịch với lựa chọn của hộp, không ghi vào Cài đặt", async () => {
    const { controller, open } = setup();
    act(() => open().openTranslate());
    fireEvent.change(await screen.findByLabelText("Trang cần dịch"), { target: { value: "2-4" } });
    fireEvent.click(screen.getByRole("switch", { name: "Soát lại bản dịch" }));
    fireEvent.click(screen.getByRole("button", { name: "Dịch 3 trang" }));
    expect(controller.appendPages).toHaveBeenCalledWith(
      "2-4",
      30,
      expect.objectContaining({ pages: 3 }),
      { review: true, fresh: false, sourceLang: "auto" },
      null,
    );
    expect(controller.changeSettings).not.toHaveBeenCalled();
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    act(() => open().openTranslate());
    fireEvent.click(await screen.findByRole("button", { name: "Dịch 30 trang" }));
    expect(controller.translate).toHaveBeenCalledWith(expect.objectContaining({ pages: 30 }), {
      review: false,
      fresh: false,
      sourceLang: "auto",
      pages: null,
    });
  });

  it("Đổi model… mở Cài đặt; đóng Cài đặt thì quay lại hộp Dịch với lựa chọn đang dở", async () => {
    const { open } = setup();
    act(() => open().openTranslate());
    fireEvent.change(await screen.findByLabelText("Trang cần dịch"), { target: { value: "5" } });
    fireEvent.click(screen.getByRole("button", { name: "Đổi model…" }));
    expect(await screen.findByRole("dialog", { name: "Cài đặt" })).toBeTruthy();
    await waitFor(() => expect(screen.queryByLabelText("Trang cần dịch")).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: "Lưu cài đặt" }));
    expect(((await screen.findByLabelText("Trang cần dịch")) as HTMLInputElement).value).toBe("5");
  });

  it("chủ đề trong Cài đặt chỉ xem trước (dispatch, không ghi); đóng không Lưu thì trả lại", async () => {
    const { controller, open } = setup();
    act(() => open().openSettings());
    fireEvent.click(await screen.findByRole("button", { name: "Tối" }));
    expect(controller.dispatch).toHaveBeenLastCalledWith({ type: "settings_changed", settings: { theme: "dark" } });
    fireEvent.keyDown(screen.getByRole("dialog", { name: "Cài đặt" }), { key: "Escape" });
    await waitFor(() => expect(controller.dispatch).toHaveBeenLastCalledWith({ type: "settings_changed", settings: { theme: "system" } }));
    expect(controller.changeSettings).not.toHaveBeenCalled();
  });

  it("hộp gộp của Thư viện xếp các bài qua translateFiles", async () => {
    const recent = (pdf: string): RecentView => ({
      pdf,
      out_dir: `${pdf}-vi`,
      date: "x",
      total_pages: null,
      model: null,
      pages: null,
      status: "new",
      opened_at: "x",
      last_page: null,
      last_read_at: null,
      title: null,
      title_vi: null,
      pdf_exists: true,
      outputs_exist: false,
    });
    const controller = fakeController({ doc: null, recents: [recent("/d/a.pdf"), recent("/d/b.pdf")] });
    const { open } = setup(controller, async () => ({ numPages: 2, chars: [1000, 1000], detected: NO_DETECTION }));
    act(() => open().openBatch(["/d/a.pdf", "/d/b.pdf"]));
    fireEvent.click(await screen.findByRole("button", { name: "Bắt đầu dịch 2 bài" }));
    expect(controller.translateFiles).toHaveBeenCalledWith(
      [expect.objectContaining({ pdf: "/d/a.pdf" }), expect.objectContaining({ pdf: "/d/b.pdf" })],
      { review: false, fresh: false, sourceLang: "auto" },
    );
    expect(controller.translate).not.toHaveBeenCalled();
  });
});

describe("cấu hình model trong ứng dụng", () => {
  const PATH = "/cfg/secrets/model.env";
  const anthropic: ProviderInfo = {
    id: "anthropic",
    label: "Anthropic",
    prefix: "anthropic",
    key_var: "ANTHROPIC_API_KEY",
    requires_key: true,
    needs_base_url: false,
    default_model: "anthropic/claude-haiku-4-5",
    models_base: null,
    live_only: false,
  };
  const saved: EnvCheck = { ...env, keyVarsPresent: ["ANTHROPIC_API_KEY"] };
  const modelServices: ModelServices = {
    fetchCatalog: vi.fn(async (req: CatalogRequest) => ({
      providers: [anthropic],
      provider: req.provider ?? null,
      models: req.provider ? [] : null,
      source: req.provider ? ("registry" as const) : null,
    })),
    save: vi.fn(async () => ({ path: PATH })),
    clearKey: vi.fn(async () => ({ path: PATH })),
    checkEnv: vi.fn(async () => saved),
    checkConnection: vi.fn(async () => ({ ok: true, model: "anthropic/claude-haiku-4-5", latency_s: 1, price_known: true, error: null })),
  };

  it("Lưu và kiểm tra áp ngay cấu hình vào app (cài đặt, envCheck, file được quản lý) dù sau đó đóng không Lưu", async () => {
    const controller = fakeController({ settings: { ...initialState.settings }, modelConfig: { path: PATH, exists: false } });
    let dialogs!: AppDialogs;
    function ModelHarness() {
      dialogs = useAppDialogs(controller, book, { settingsServices: services, modelServices });
      return <>{dialogs.element}</>;
    }
    render(<ModelHarness />);
    act(() => dialogs.openSettings());
    fireEvent.click(await screen.findByRole("combobox", { name: "Nhà cung cấp" }));
    const option = await screen.findByRole("option", { name: "Anthropic" });
    fireEvent.pointerDown(option, { pointerType: "mouse" });
    fireEvent.pointerUp(option, { pointerType: "mouse" });
    fireEvent.click(option);
    fireEvent.change(await screen.findByLabelText("Key"), { target: { value: "sk-ant-0123456789" } });
    fireEvent.click(screen.getByRole("button", { name: "Lưu và kiểm tra" }));
    await waitFor(() =>
      expect(controller.changeSettings).toHaveBeenCalledWith({
        envFile: PATH,
        provider: "anthropic",
        model: "anthropic/claude-haiku-4-5",
        apiBase: null,
      }),
    );
    expect(controller.dispatch).toHaveBeenCalledWith({ type: "model_config_loaded", config: { path: PATH, exists: true } });
    expect(controller.dispatch).toHaveBeenCalledWith({ type: "env_checked", check: saved });
    expect(JSON.stringify(vi.mocked(controller.changeSettings).mock.calls)).not.toContain("sk-ant-0123456789");
    fireEvent.keyDown(screen.getByRole("dialog", { name: "Cài đặt" }), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Cài đặt" })).toBeNull());
    expect(controller.changeSettings).toHaveBeenCalledTimes(1);
  });
});
