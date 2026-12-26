// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { useReducer } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ModelServices } from "../dialogs/use-model-catalog";
import { onboardingNeeded } from "../state/controller";
import { translateBlocker } from "../state/settings";
import { type Action, type AppState, initialState, reducer, type Settings } from "../state/store";
import { chooseProvider, openProviders } from "../test/choose-provider";
import { fakeAccountServices } from "../test/fake-accounts";
import { anthropicProvider, claudeAccount } from "../test/fake-providers";
import type { CatalogRequest, ConnectionCheck, CoreInfo, EnvCheck, TranslateResult } from "../translate/client";
import { NO_DETECTION } from "../translate/source-lang";
import { OnboardingScreen } from "./onboarding-screen";
import type { OnboardingServices } from "./onboarding-services";
import { useOnboarding } from "./use-onboarding";

const invoke = vi.hoisted(() => vi.fn(async (..._args: unknown[]) => undefined));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

afterEach(cleanup);

const envOk: EnvCheck = {
  status: "ok",
  message: null,
  model: "openai/stub",
  fileModel: "openai/stub",
  reviewModel: null,
  glossaryModel: null,
  customApiBase: false,
  missing: [],
  signedOut: [],
  keyVarsPresent: [],
  unverified: [],
};
const envNoKey: EnvCheck = {
  ...envOk,
  status: "missing_key",
  message: "File cấu hình không có OPENAI_API_KEY cho model openai/stub.",
  missing: [{ model: "openai/stub", keyVar: "OPENAI_API_KEY" }],
};
const envNoFile: EnvCheck = { ...envOk, status: "no_file", message: "Chưa chọn file cấu hình." };
const core: CoreInfo = {
  command: { source: "installed", program: "twinlex", prefix: [], cwd: null, display: "twinlex" },
  version: "0.9.0",
  skipped: [],
};
const connOk: ConnectionCheck = { ok: true, model: "openai/stub", latency_s: 1.4, price_known: true, error: null };
const MANAGED = "/home/u/.config/vn.twinlex/secrets/model.env";
const anthropic = anthropicProvider;
const envSaved: EnvCheck = { ...envOk, model: "anthropic/claude-haiku-4-5", keyVarsPresent: ["ANTHROPIC_API_KEY"] };
const catalog = async (req: CatalogRequest) => ({
  providers: [anthropic],
  provider: req.provider ?? null,
  models: req.provider ? [] : null,
  source: req.provider ? ("registry" as const) : null,
});

function fakeModelServices(over: Partial<ModelServices> = {}): ModelServices {
  return {
    fetchCatalog: vi.fn(catalog),
    save: vi.fn(async () => ({ path: MANAGED })),
    clearKey: vi.fn(async () => ({ path: MANAGED })),
    checkEnv: vi.fn(async (file: string | null) => (file === MANAGED ? envSaved : envNoFile)),
    checkConnection: vi.fn(async () => connOk),
    ...over,
  };
}

function fakeServices(over: Partial<OnboardingServices> = {}): OnboardingServices {
  return {
    pickFile: vi.fn(async () => "/opt/bin/twinlex"),
    pickPdf: vi.fn(async () => "/docs/paper.pdf"),
    checkEnv: vi.fn(async () => envOk),
    checkCore: vi.fn(async () => core),
    probe: vi.fn(async () => null),
    countPdf: vi.fn(async () => ({ numPages: 3, chars: [3919, 4000, 4100], detected: NO_DETECTION })),
    ...over,
  };
}

/** Configured in the app (the managed file is saved) unless overridden. */
const loaded = (over: Partial<AppState> = {}, settings: Partial<Settings> = {}): AppState => ({
  ...initialState,
  settingsLoaded: true,
  core: { status: "ok", info: core },
  envCheck: envOk,
  modelConfig: { path: MANAGED, exists: true },
  modelConfigLoaded: true,
  ...over,
  settings: { ...initialState.settings, envFile: MANAGED, provider: "openai", model: "openai/stub", ...settings },
});

function setup(
  state: AppState = loaded(),
  services = fakeServices(),
  modelServices = fakeModelServices(),
  catalogTimeoutMs?: number,
  accountServices = fakeAccountServices(),
) {
  const spies = { changeSettings: vi.fn(), openPdf: vi.fn(), cancelJob: vi.fn(async () => null), onClose: vi.fn() };
  const app: { state: AppState; dispatch: (a: Action) => void } = { state, dispatch: () => undefined };
  function Harness() {
    const [s, dispatch] = useReducer(reducer, state);
    app.state = s;
    app.dispatch = dispatch;
    const controller = {
      state: s,
      dispatch,
      changeSettings: (patch: Partial<Settings>) => {
        spies.changeSettings(patch);
        dispatch({ type: "settings_changed", settings: patch });
      },
      openPdf: spies.openPdf,
      cancelJob: spies.cancelJob,
    };
    return (
      <OnboardingScreen
        controller={controller}
        services={services}
        modelServices={modelServices}
        accountServices={accountServices}
        catalogTimeoutMs={catalogTimeoutMs}
        onClose={spies.onClose}
      />
    );
  }
  render(<Harness />);
  return { ...spies, services, modelServices, app };
}

const next = (name: string) => screen.getByRole("button", { name });

describe("Màn chào tự hiện", () => {
  const base = loaded();
  const fresh = loaded({ modelConfig: { path: MANAGED, exists: false } }, { envFile: null, provider: null, model: "" });
  it("hiện khi chưa từng cài AI trong ứng dụng; đã cài thì không", () => {
    expect(onboardingNeeded(fresh)).toBe(true);
    expect(onboardingNeeded(loaded({ modelConfig: { path: MANAGED, exists: false } }))).toBe(true);
    expect(onboardingNeeded(loaded({}, { envFile: "/home/u/old-config" }))).toBe(true); // an older version's own file
    expect(onboardingNeeded(loaded({}, { model: "" }))).toBe(true);
    expect(onboardingNeeded(base)).toBe(false);
  });

  it("quyết định ngay khi đọc xong cài đặt, không chờ lõi hay kiểm key", () => {
    expect(onboardingNeeded({ ...fresh, core: { status: "checking" }, envCheck: null } as AppState)).toBe(true);
    expect(onboardingNeeded({ ...base, core: { status: "missing" }, envCheck: envNoKey } as AppState)).toBe(false);
    expect(onboardingNeeded({ ...base, settingsLoaded: false })).toBeNull();
    expect(onboardingNeeded({ ...base, modelConfigLoaded: false })).toBeNull();
  });

  it("kiểm lại lõi không làm lõi thành thiếu trong lúc chờ", () => {
    const state = reducer(loaded(), { type: "core_checked" });
    expect(state.core.status).toBe("checking");
    expect(reducer(state, { type: "core_checked", error: "không thấy" }).core.status).toBe("missing");
  });

  it("chưa quyết định xong thì không vẽ Thư viện khung nào; Bỏ qua thì không hiện lại trong phiên; mở lại được", () => {
    const seen: string[] = [];
    const { result, rerender } = renderHook(
      (s: AppState) => {
        const gate = useOnboarding(s);
        seen.push(gate.deciding ? "chờ" : gate.open ? "chào" : "thư viện");
        return gate;
      },
      { initialProps: { ...fresh, settingsLoaded: false } },
    );
    expect(result.current.deciding).toBe(true);
    rerender(fresh);
    expect(result.current.open).toBe(true);
    expect(seen).not.toContain("thư viện");
    act(() => result.current.close());
    rerender({ ...fresh, core: { status: "missing" } } as AppState);
    expect(result.current.open).toBe(false);
    act(() => result.current.show());
    expect(result.current.open).toBe(true);
  });

  it("đã cài thì không tự hiện, kể cả khi sau đó file đổi", () => {
    const { result, rerender } = renderHook((s: AppState) => useOnboarding(s), { initialProps: base });
    rerender(fresh);
    expect(result.current.open).toBe(false);
  });
});

describe("Màn chào: các bước", () => {
  it("thanh bước có nhãn; Bỏ qua ở mọi bước; Quay lại; nhãn Tiếp tục theo bước", () => {
    const { onClose } = setup();
    expect(screen.getByRole("list", { name: "Các bước cài đặt" }).textContent)
      .toContain("1. Chọn AI để dịch")
      .toBeTruthy();
    expect(screen.getByRole("list", { name: "Các bước cài đặt" }).textContent)
      .toContain("2. Dịch thử một trang (tùy chọn)")
      .toBeTruthy();
    expect(screen.queryByRole("progressbar", { name: /Kiểm tra kết nối/ })).toBeNull();
    expect(
      within(screen.getByRole("list", { name: "Các bước cài đặt" }))
        .getAllByRole("listitem")[0]
        .getAttribute("aria-current"),
    ).toBe("step");
    expect(screen.queryByRole("button", { name: "Quay lại" })).toBeNull();
    fireEvent.click(next("Bỏ qua, cài đặt sau"));
    expect(onClose).toHaveBeenCalledTimes(1);
    fireEvent.click(next("Sang bước dịch thử"));
    expect(screen.getByRole("heading", { name: "Dịch thử một trang" })).toBeTruthy();
    fireEvent.click(next("Bỏ qua, cài đặt sau"));
    expect(onClose).toHaveBeenCalledTimes(2);
    fireEvent.click(next("Quay lại"));
    expect(screen.getByRole("heading", { name: "Chọn AI để dịch" })).toBeTruthy();
  });

  it("bước 1 chưa đủ cấu hình (thiếu key) thì khóa Sang bước dịch thử", () => {
    setup(loaded({ envCheck: envNoKey }));
    expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(true);
  });
});

const doneResult: TranslateResult = {
  status: "ok",
  input: "/docs/paper.pdf",
  out_dir: "/docs/paper-vi",
  pages: "1",
  outputs: ["/docs/paper-vi/paper.vi.mono.pdf"],
  finished_at: "2026-11-24T10:00:00Z",
  run_id: "r1",
  run_ids: ["r1"],
  title: null,
  title_vi: null,
};

async function toTrial(services: OnboardingServices, state = loaded(), modelServices = fakeModelServices()) {
  const s = setup(state, services, modelServices);
  await waitFor(() => expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(next("Sang bước dịch thử"));
  return s;
}

describe("Màn chào: dịch thử", () => {
  it("chọn PDF thì hiện model và ước tính thô của trang 1; chưa bấm Dịch thử thì không xếp gì vào hàng đợi", async () => {
    const services = fakeServices();
    const { app } = await toTrial(services);
    fireEvent.click(next("Chọn PDF…"));
    expect(await screen.findByText("paper.pdf")).toBeTruthy();
    expect(within(await screen.findByLabelText("Ước tính của trang 1")).getByText("openai/stub")).toBeTruthy();
    expect(screen.getByTestId("trial-cost").textContent).toMatch(/USD \(ước tính thô\)$/);
    expect(app.state.queue.jobs).toHaveLength(0);
    expect(services.countPdf).toHaveBeenCalledWith("/docs/paper.pdf");
  });

  it("lõi báo không biết giá model ở lần Lưu và kiểm tra thì ghi rõ", async () => {
    const modelServices = fakeModelServices({ checkConnection: vi.fn(async () => ({ ...connOk, price_known: false })) });
    setup(
      loaded({ envCheck: envNoFile, modelConfig: { path: MANAGED, exists: false } }, { envFile: null, provider: null, model: "" }),
      fakeServices(),
      modelServices,
    );
    fireEvent.click(await screen.findByRole("button", { name: /Dùng API key/ }));
    await chooseProvider("Anthropic");
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-ant-0123456789" } });
    fireEvent.click(next("Lưu và kiểm tra"));
    await waitFor(() => expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(false));
    await waitFor(() => expect(modelServices.checkConnection).toHaveBeenCalled());
    fireEvent.click(next("Sang bước dịch thử"));
    fireEvent.click(next("Chọn PDF…"));
    expect((await screen.findByTestId("trial-cost")).textContent).toBe("không biết giá model này");
  });

  it("Dịch thử xếp trang 1 vào hàng đợi thật kèm ước tính; xong thì mở bài và rời Màn chào", async () => {
    const services = fakeServices();
    const { app, openPdf, onClose } = await toTrial(services);
    fireEvent.click(next("Chọn PDF…"));
    fireEvent.click(await screen.findByRole("button", { name: "Dịch thử" }));
    expect(app.state.queue.jobs).toHaveLength(1);
    const job = app.state.queue.jobs[0];
    expect(job).toMatchObject({ pdf: "/docs/paper.pdf", outDir: "/docs/paper-vi", pages: "1", kind: "translate", phase: "waiting" });
    expect(job.estimate).toMatchObject({ pages: 1, rough: true });
    expect(screen.getByRole("progressbar", { name: "Đang chờ tới lượt trong hàng đợi" })).toBeTruthy();
    expect((next("Vào Thư viện") as HTMLButtonElement).disabled).toBe(true);
    act(() => {
      app.dispatch({ type: "queue", action: { type: "starting", id: job.id } });
      app.dispatch({ type: "queue", action: { type: "started", id: job.id } });
      app.dispatch({ type: "queue", action: { type: "event", id: job.id, event: { type: "done", result: doneResult } } });
      app.dispatch({ type: "queue", action: { type: "exit", id: job.id, code: 0, cancelled: false } });
    });
    await waitFor(() => expect(openPdf).toHaveBeenCalledWith("/docs/paper.pdf"));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("lần dịch thử lỗi thì nêu nguyên nhân và cho dịch thử lại; Dừng gửi hủy đúng job", async () => {
    const { app, cancelJob } = await toTrial(fakeServices());
    fireEvent.click(next("Chọn PDF…"));
    fireEvent.click(await screen.findByRole("button", { name: "Dịch thử" }));
    const id = app.state.queue.jobs[0].id;
    fireEvent.click(next("Dừng"));
    expect(cancelJob).toHaveBeenCalledWith(id);
    act(() => {
      app.dispatch({ type: "queue", action: { type: "starting", id } });
      app.dispatch({ type: "queue", action: { type: "start_failed", id, message: "RateLimitError: 429 Too Many Requests" } });
    });
    expect(await screen.findByText("Nhà cung cấp đang giới hạn số lần gọi")).toBeTruthy();
    expect((next("Vào Thư viện") as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(next("Dịch thử lại"));
    expect(app.state.queue.jobs.filter((j) => j.phase === "waiting")).toHaveLength(1);
  });

  it("PDF đã có bản dịch thì không dịch thử, chỉ mở bài", async () => {
    const services = fakeServices({
      probe: vi.fn(async () => ({ result: doneResult, out_dir: "/docs/paper-vi", mono: "/docs/paper-vi/paper.vi.mono.pdf" })),
    });
    const { app, openPdf, onClose } = await toTrial(services);
    fireEvent.click(next("Chọn PDF…"));
    fireEvent.click(await screen.findByRole("button", { name: "Mở bài" }));
    expect(screen.queryByRole("button", { name: "Dịch thử" })).toBeNull();
    expect(services.countPdf).not.toHaveBeenCalled();
    expect(app.state.queue.jobs).toHaveLength(0);
    expect(openPdf).toHaveBeenCalledWith("/docs/paper.pdf");
    expect(onClose).toHaveBeenCalled();
  });

  it("Vào Thư viện rời Màn chào mà không dịch gì", async () => {
    const { app, onClose } = await toTrial(fakeServices());
    fireEvent.click(next("Vào Thư viện"));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(app.state.queue.jobs).toHaveLength(0);
  });
});

describe("Màn chào: cấu hình model trong ứng dụng", () => {
  /** A new user: no settings yet, Rust knows where the managed file goes. */
  const newUser = (over: Partial<AppState> = {}) =>
    loaded({ envCheck: envNoFile, modelConfig: { path: MANAGED, exists: false }, ...over }, { envFile: null, provider: null, model: "" });
  const setupApp = (state: AppState, modelServices: ModelServices, services = fakeServices(), catalogTimeoutMs?: number) =>
    setup(state, services, modelServices, catalogTimeoutMs);

  async function chooseAnthropic() {
    fireEvent.click(await screen.findByRole("button", { name: /Dùng API key/ }));
    await chooseProvider("Anthropic");
  }

  it("người mới: lưu cấu hình và kiểm kết nối ngay ở bước 1 bằng file được quản lý", async () => {
    const { app, modelServices, changeSettings } = setupApp(newUser(), fakeModelServices());
    expect(screen.getByRole("list", { name: "Các bước cài đặt" }).textContent)
      .toContain("1. Chọn AI để dịch")
      .toBeTruthy();
    expect(screen.getByRole("heading", { name: "Chọn AI để dịch" })).toBeTruthy();
    expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(true);
    await chooseAnthropic();
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-ant-0123456789" } });
    fireEvent.click(next("Lưu và kiểm tra"));
    await waitFor(() => expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(false));
    expect(modelServices.save).toHaveBeenCalledWith({ values: { ANTHROPIC_API_KEY: "sk-ant-0123456789" } });
    expect(changeSettings).toHaveBeenCalledWith({
      envFile: MANAGED,
      provider: "anthropic",
      model: "anthropic/claude-haiku-4-5",
      apiBase: null,
    });
    expect(app.state.modelConfig).toEqual({ path: MANAGED, exists: true });
    expect(app.state.envCheck).toEqual(envSaved);
    expect(JSON.stringify(app.state)).not.toContain("sk-ant-0123456789");
    expect(modelServices.checkConnection).toHaveBeenCalledWith(MANAGED, "anthropic/claude-haiku-4-5", null);
    expect(screen.queryByRole("heading", { name: /Kiểm tra cấu hình và kết nối/ })).toBeNull();
  });

  it("hai cách ngang nhau: gói đang có chỉ hiện gói, API key chỉ hiện nhà cung cấp dùng key; đổi cách thì bỏ lựa chọn cũ", async () => {
    const both = vi.fn(async (req: CatalogRequest) => ({ ...(await catalog(req)), providers: [anthropicProvider, claudeAccount] }));
    setupApp(newUser(), fakeModelServices({ fetchCatalog: both }));
    const plan = await screen.findByRole("button", { name: /Dùng gói đang có/ });
    const key = screen.getByRole("button", { name: /Dùng API key/ });
    await waitFor(() => expect(screen.queryByRole("combobox", { name: "Nhà cung cấp" })).toBeNull()); // nothing is preselected
    fireEvent.click(plan);
    expect(plan.getAttribute("aria-pressed")).toBe("true");
    expect((await openProviders()).map((o) => o.textContent)).toEqual(["Claude"]);
    fireEvent.keyDown(screen.getByRole("combobox", { name: "Nhà cung cấp" }), { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    await chooseAnthropic();
    // no list from this catalog: the field is a box holding the suggested model
    expect((screen.getByLabelText("Model dịch") as HTMLInputElement).value).toBe("anthropic/claude-haiku-4-5");
    fireEvent.click(plan);
    expect(key.getAttribute("aria-pressed")).toBe("false");
    expect((screen.getByRole("combobox", { name: "Nhà cung cấp" }) as HTMLInputElement).value).toBe("");
    expect(screen.queryByLabelText("Model dịch")).toBeNull();
  });

  it("lõi thiếu: có nút chọn đường dẫn lõi; chọn xong thì cập nhật lõi và tải lại danh mục", async () => {
    const modelServices = fakeModelServices({ fetchCatalog: vi.fn(async () => Promise.reject("không có trên PATH")) });
    const services = fakeServices({ pickFile: vi.fn(async () => "/opt/bin/twinlex") });
    const { changeSettings, app } = setupApp(
      newUser({ core: { status: "missing", error: "không có trên PATH" } }),
      modelServices,
      services,
    );
    vi.mocked(modelServices.fetchCatalog).mockImplementation(catalog);
    fireEvent.click(await screen.findByRole("button", { name: "Chọn đường dẫn lõi…" }));
    await waitFor(() => expect(changeSettings).toHaveBeenCalledWith({ corePath: "/opt/bin/twinlex" }));
    await waitFor(() => expect(app.state.core.status).toBe("ok"));
    expect(services.checkCore).toHaveBeenCalledWith("/opt/bin/twinlex");
    fireEvent.click(await screen.findByRole("button", { name: /Dùng API key/ }));
    expect(await screen.findByRole("combobox", { name: "Nhà cung cấp" })).toBeTruthy();
  });

  it("lõi thiếu: lỗi của lõi Tiếp tục khóa; Thử lại hoạt động", async () => {
    const modelServices = fakeModelServices({ fetchCatalog: vi.fn(async () => Promise.reject("không có trên PATH")) });
    setupApp(newUser({ core: { status: "missing", error: "không có trên PATH" } }), modelServices);
    expect(await screen.findByText("Không tìm thấy lõi dịch twinlex. không có trên PATH")).toBeTruthy();
    expect(screen.getByText(/uv tool install/)).toBeTruthy();
    expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(true);
    vi.mocked(modelServices.fetchCatalog).mockImplementation(catalog);
    fireEvent.click(next("Thử lại"));
    fireEvent.click(await screen.findByRole("button", { name: /Dùng API key/ }));
    expect(await screen.findByRole("combobox", { name: "Nhà cung cấp" })).toBeTruthy();
    expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(true);
  });

  it("catalog quá thời gian: báo lỗi, Tiếp tục khóa, Thử lại hoạt động; dùng đường lõi đã chọn", async () => {
    const modelServices = fakeModelServices({ fetchCatalog: vi.fn(() => new Promise<never>(() => undefined)) });
    setupApp(
      loaded({ envCheck: envNoFile, modelConfig: { path: MANAGED, exists: false } }, { envFile: null, corePath: "/opt/twinlex" }),
      modelServices,
      fakeServices(),
      30,
    );
    expect(await screen.findByText(/sau thời gian chờ/)).toBeTruthy();
    expect(modelServices.fetchCatalog).toHaveBeenCalledWith({ corePath: "/opt/twinlex" });
    expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(true);
    vi.mocked(modelServices.fetchCatalog).mockImplementation(catalog);
    fireEvent.click(next("Thử lại"));
    fireEvent.click(await screen.findByRole("button", { name: /Dùng API key/ }));
    expect(await screen.findByRole("combobox", { name: "Nhà cung cấp" })).toBeTruthy();
  });

  it("người dùng có file .env cũ: coi như chưa cấu hình, báo nhập key một lần; file cũ không bao giờ được kiểm hay đưa cho lõi", async () => {
    const legacy = "/home/u/.config/twinlex/keys.env";
    const services = fakeServices();
    const modelServices = fakeModelServices();
    const state = loaded({ envCheck: envNoFile }, { envFile: legacy, provider: "openai", model: "openrouter/old/model" });
    setupApp(state, modelServices, services);
    expect(screen.getByRole("heading", { name: "Chọn AI để dịch" })).toBeTruthy();
    expect(await screen.findByText(/không dùng file .env bạn chọn trước đây nữa/)).toBeTruthy();
    expect((next("Sang bước dịch thử") as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByRole("radio")).toBeNull();
    expect(screen.queryByRole("button", { name: /Chọn file .env|Tạo từ file mẫu/ })).toBeNull();
    expect(translateBlocker(state.settings, envOk, { managedPath: MANAGED })).toContain("không dùng file .env bạn chọn trước đây nữa");
    await act(async () => undefined);
    const calls = JSON.stringify([
      vi.mocked(modelServices.checkEnv).mock.calls,
      vi.mocked(services.checkEnv).mock.calls,
      vi.mocked(modelServices.checkConnection).mock.calls,
    ]);
    expect(calls).not.toContain(legacy);
  });
});
