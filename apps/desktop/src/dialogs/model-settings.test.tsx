// @vitest-environment happy-dom
// The app's own model configuration in Settings, with fake Rust commands: provider list from the catalog, free model names, the "Khác"
// endpoint, the writes (one save per action, the key cleared after it), and the key never leaving the save request.

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ModelInfo, ProviderInfo } from "@twinlex/contracts/model-catalog";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AppState, Settings } from "../state/store";
import type { CatalogRequest, ConnectionCheck, CoreInfo, EnvCheck, ModelConfigPath } from "../translate/client";
import { apiBaseError, qualifyModel } from "./model-settings";
import { SettingsDialog, type SettingsServices } from "./settings-dialog";
import type { ModelServices } from "./use-model-catalog";

afterEach(() => {
  cleanup();
  localStorage.clear();
});

const PATH = "/Users/a/Library/Application Support/vn.twinlex/secrets/model.env";
const SECRET = "sk-ant-canary-0123456789abcdef";
const config: ModelConfigPath = { path: PATH, exists: true };

const provider = (over: Partial<ProviderInfo> & Pick<ProviderInfo, "id" | "label">): ProviderInfo => ({
  prefix: over.id,
  key_var: `${over.id.toUpperCase()}_API_KEY`,
  requires_key: true,
  needs_base_url: false,
  default_model: null,
  models_base: null,
  live_only: false,
  ...over,
});
const PROVIDERS: ProviderInfo[] = [
  provider({ id: "openrouter", label: "OpenRouter", default_model: "openrouter/deepseek/deepseek-chat", live_only: true }),
  provider({ id: "anthropic", label: "Anthropic", default_model: "anthropic/claude-haiku-4-5" }),
  provider({
    id: "other",
    label: "Khác (tương thích OpenAI)",
    prefix: "openai",
    key_var: "TWINLEX_CUSTOM_API_KEY",
    requires_key: false,
    needs_base_url: true,
  }),
];
const model = (id: string, price_in: number | null = null, price_out: number | null = null): ModelInfo => ({
  id,
  price_in,
  price_out,
  max_input_tokens: null,
  chat: true,
});
const REGISTRY: Record<string, ModelInfo[]> = {
  openrouter: [model("openrouter/deepseek/deepseek-chat", 0.27, 1.1)],
  anthropic: [model("anthropic/claude-haiku-4-5", 1, 5), model("anthropic/claude-sonnet-4-5", 3, 15)],
  other: [],
};
const LIVE: ModelInfo[] = [model("anthropic/claude-opus-9"), model("anthropic/claude-haiku-4-5")];

const envOk: EnvCheck = {
  status: "ok",
  message: null,
  model: "x",
  fileModel: null,
  reviewModel: null,
  glossaryModel: null,
  customApiBase: false,
  missing: [],
  keyVarsPresent: [],
  unverified: [],
};
const core: CoreInfo = {
  command: { source: "installed", program: "twinlex", prefix: [], cwd: null, display: "twinlex" },
  version: "0.9.0",
  skipped: [],
};
const connOk: ConnectionCheck = { ok: true, model: "anthropic/claude-haiku-4-5", latency_s: 0.8, price_known: true, error: null };

function fakeModelServices(over: Partial<ModelServices> = {}, providers = PROVIDERS): ModelServices {
  return {
    fetchCatalog: vi.fn(async (req: CatalogRequest) => ({
      providers,
      provider: req.provider ?? null,
      models: req.provider ? (req.live ? LIVE : (REGISTRY[req.provider] ?? [])) : null,
      source: req.provider ? (req.live ? ("live" as const) : ("registry" as const)) : null,
    })),
    save: vi.fn(async () => ({ path: PATH })),
    clearKey: vi.fn(async () => ({ path: PATH })),
    checkEnv: vi.fn(async () => envOk),
    checkConnection: vi.fn(async () => connOk),
    ...over,
  };
}

const fileServices: SettingsServices = {
  pickFile: vi.fn(async () => null),
  checkCore: vi.fn(async () => core),
  copyText: vi.fn(async () => undefined),
};
const fresh: Settings = {
  envFile: null,
  model: "",
  corePath: null,
  pages: "",
  noReview: false,
  ignoreCache: false,
  theme: "system",
  provider: null,
  apiBase: null,
};

function setup(
  over: { settings?: Partial<Settings>; modelServices?: ModelServices; modelConfig?: ModelConfigPath | null; timeoutMs?: number } = {},
) {
  const props = { onSave: vi.fn(), onPreviewTheme: vi.fn(), onClose: vi.fn(), onModelSaved: vi.fn(), onKeyCleared: vi.fn() };
  const modelServices = over.modelServices ?? fakeModelServices();
  const settings = { ...fresh, ...over.settings };
  const core: AppState["core"] = { status: "ok" };
  const ui = (open: boolean) => (
    <SettingsDialog
      open={open}
      settings={settings}
      core={core}
      services={fileServices}
      modelConfig={over.modelConfig === undefined ? config : over.modelConfig}
      modelServices={modelServices}
      catalogTimeoutMs={over.timeoutMs}
      {...props}
    />
  );
  const utils = render(ui(true));
  return { ...props, modelServices, rerender: (open: boolean) => utils.rerender(ui(open)) };
}

/** Base UI reacts to the pointer sequence, not to a bare click. */
function press(el: Element) {
  fireEvent.pointerDown(el, { pointerType: "mouse" });
  fireEvent.mouseDown(el);
  fireEvent.pointerUp(el, { pointerType: "mouse" });
  fireEvent.mouseUp(el);
  fireEvent.click(el);
}

async function chooseProvider(label: string) {
  fireEvent.click(await screen.findByRole("combobox", { name: "Nhà cung cấp" }));
  press(await screen.findByRole("option", { name: label }));
  await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
}

const modelInput = () => screen.getByRole("combobox", { name: "Model dịch" }) as HTMLInputElement;
const keyInput = () => screen.getByLabelText(/^Key/) as HTMLInputElement;
const saveButton = () => screen.getByRole("button", { name: "Lưu cài đặt" }) as HTMLButtonElement;

/** Ids of the model suggestions shown for `query` (empty: all of them). */
async function suggestionsFor(query: string): Promise<string[]> {
  const input = modelInput();
  fireEvent.focus(input);
  fireEvent.change(input, { target: { value: query } });
  fireEvent.keyDown(input, { key: "ArrowDown" });
  const options = await screen.findAllByRole("option");
  return options.map((o) => o.querySelector(".font-mono")?.textContent ?? "");
}

describe("Cấu hình model trong ứng dụng", () => {
  it("người mới: nhà cung cấp lấy từ danh mục của lõi; chọn nhà cung cấp thì đổi gợi ý model kèm giá", async () => {
    const { modelServices } = setup();
    expect(screen.queryByRole("radio")).toBeNull(); // the app configuration is the only one
    await chooseProvider("Anthropic");
    expect(modelInput().value).toBe("anthropic/claude-haiku-4-5");
    expect(await suggestionsFor("")).toEqual(["anthropic/claude-haiku-4-5", "anthropic/claude-sonnet-4-5"]);
    expect(screen.getAllByRole("option")[1].textContent).toContain("3 / 15 USD mỗi triệu token");
    press(screen.getAllByRole("option")[1]);
    await waitFor(() => expect(modelInput().value).toBe("anthropic/claude-sonnet-4-5"));
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    await chooseProvider("OpenRouter");
    // the chosen provider's key is reported missing (from the managed file's check) until one is typed
    expect(await screen.findByText("Chưa lưu key OPENROUTER_API_KEY cho OpenRouter.")).toBeTruthy();
    fireEvent.change(keyInput(), { target: { value: "sk-or-typed-0123456789" } });
    expect(screen.queryByText("Chưa lưu key OPENROUTER_API_KEY cho OpenRouter.")).toBeNull();
    expect(await suggestionsFor("")).toEqual(["openrouter/deepseek/deepseek-chat"]);
    expect(modelServices.fetchCatalog).toHaveBeenCalledWith({ corePath: undefined });
    expect(modelServices.fetchCatalog).toHaveBeenCalledWith({ provider: "anthropic", corePath: undefined });
  });

  it("gõ model bất kỳ hợp lệ thì được; sai cú pháp thì báo và khóa Lưu", async () => {
    setup();
    await chooseProvider("Anthropic");
    fireEvent.change(modelInput(), { target: { value: "anthropic/claude-unlisted-1" } });
    expect(screen.queryByText(/không hợp lệ/)).toBeNull();
    fireEvent.change(modelInput(), { target: { value: "anthropic/claude-x-2026" } });
    expect(saveButton().disabled).toBe(false);
    fireEvent.change(modelInput(), { target: { value: "-bad model" } });
    expect(screen.getByText(/không hợp lệ\. Viết theo cú pháp LiteLLM/)).toBeTruthy();
    expect(saveButton().disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Lưu và kiểm tra" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("Lưu cài đặt gọi save_model_config đúng một lần với key; key không còn ở đâu ngoài yêu cầu ghi", async () => {
    const { modelServices, onSave, onModelSaved, onClose } = setup();
    await chooseProvider("Anthropic");
    fireEvent.change(keyInput(), { target: { value: `  ${SECRET} ` } });
    fireEvent.click(saveButton());
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1));
    expect(modelServices.save).toHaveBeenCalledTimes(1);
    expect(modelServices.save).toHaveBeenCalledWith({ keyVar: "ANTHROPIC_API_KEY", key: SECRET });
    expect(onSave.mock.calls[0][0]).toMatchObject({
      envFile: PATH,
      provider: "anthropic",
      model: "anthropic/claude-haiku-4-5",
      apiBase: null,
    });
    expect(onModelSaved).toHaveBeenCalledWith({
      patch: { envFile: PATH, provider: "anthropic", model: "anthropic/claude-haiku-4-5", apiBase: null },
      check: envOk,
    });
    expect(onClose).toHaveBeenCalledTimes(1);
    for (const calls of [
      onSave.mock.calls,
      onModelSaved.mock.calls,
      vi.mocked(modelServices.checkEnv).mock.calls,
      vi.mocked(modelServices.fetchCatalog).mock.calls,
    ]) {
      expect(JSON.stringify(calls)).not.toContain(SECRET);
    }
    expect(localStorage.length).toBe(0);
  });

  it("đóng mà không Lưu thì không ghi gì, kể cả key đã gõ; mở lại thì ô key trống", async () => {
    const { modelServices, onSave, onModelSaved, onClose, rerender } = setup();
    await chooseProvider("Anthropic");
    fireEvent.change(keyInput(), { target: { value: SECRET } });
    fireEvent.keyDown(await screen.findByRole("dialog", { name: "Cài đặt" }), { key: "Escape" });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
    rerender(false);
    rerender(true);
    await waitFor(() => expect(screen.getByRole("combobox", { name: "Nhà cung cấp" })).toBeTruthy());
    expect(screen.queryByLabelText(/^Key/)).toBeNull(); // no provider chosen again: the draft started over from the settings
    expect(modelServices.save).not.toHaveBeenCalled();
    expect(onSave).not.toHaveBeenCalled();
    expect(onModelSaved).not.toHaveBeenCalled();
  });

  it("Lưu và kiểm tra: ghi, kiểm lại file rồi mới gọi model; key bị xóa khỏi ô; app nhận cấu hình ngay", async () => {
    const order: string[] = [];
    const services = fakeModelServices({
      save: vi.fn(async () => (order.push("save"), { path: PATH })),
      checkEnv: vi.fn(
        async () => (order.push("checkEnv"), { ...envOk, keyVarsPresent: order.includes("save") ? ["ANTHROPIC_API_KEY"] : [] }),
      ),
      checkConnection: vi.fn(async () => (order.push("connection"), connOk)),
    });
    const { onModelSaved, onSave } = setup({ modelServices: services });
    await chooseProvider("Anthropic");
    fireEvent.change(keyInput(), { target: { value: SECRET } });
    order.length = 0;
    fireEvent.click(screen.getByRole("button", { name: "Lưu và kiểm tra" }));
    expect(await screen.findByText("anthropic/claude-haiku-4-5 phản hồi sau 0,8 giây.")).toBeTruthy();
    expect(order.slice(0, 3)).toEqual(["save", "checkEnv", "connection"]);
    expect(services.checkConnection).toHaveBeenCalledWith(PATH, "anthropic/claude-haiku-4-5", null);
    expect(onModelSaved).toHaveBeenCalledTimes(1);
    expect(onModelSaved.mock.calls[0][0].check.keyVarsPresent).toEqual(["ANTHROPIC_API_KEY"]);
    expect(onSave).not.toHaveBeenCalled();
    expect(keyInput().value).toBe("");
    expect(screen.getByText("Đã lưu key")).toBeTruthy();
    expect(keyInput().placeholder).toBe("Để trống để giữ key đã lưu");
  });

  it("Lưu và lấy danh sách: ghi rồi lấy model trực tiếp từ nhà cung cấp", async () => {
    const services = fakeModelServices();
    setup({ modelServices: services });
    await chooseProvider("Anthropic");
    fireEvent.click(screen.getByRole("button", { name: "Lưu và lấy danh sách" }));
    expect(await screen.findByText(/Danh sách lấy trực tiếp từ nhà cung cấp \(2 model\)/)).toBeTruthy();
    expect(services.save).toHaveBeenCalledWith({});
    const catalogCalls = vi.mocked(services.fetchCatalog).mock.invocationCallOrder;
    expect(vi.mocked(services.save).mock.invocationCallOrder[0]).toBeLessThan(catalogCalls[catalogCalls.length - 1]);
    expect(services.fetchCatalog).toHaveBeenLastCalledWith({ provider: "anthropic", live: true, corePath: undefined });
    expect(await suggestionsFor("opus")).toEqual(["anthropic/claude-opus-9"]);
  });

  it("Khác: Base URL, model, key không bắt buộc; key trống vẫn lưu; model tự thêm openai/", async () => {
    const { modelServices, onSave } = setup();
    await chooseProvider("Khác (tương thích OpenAI)");
    expect(screen.getByLabelText("Base URL")).toBeTruthy();
    expect(screen.getByLabelText("Key (không bắt buộc)")).toBeTruthy();
    expect(screen.getByText(/Ollama, LM Studio thường không cần key/)).toBeTruthy();
    expect(screen.getByText(/thường kết thúc bằng \/v1/)).toBeTruthy();
    expect(saveButton().disabled).toBe(true); // no base URL, no model yet
    fireEvent.change(screen.getByLabelText("Base URL"), { target: { value: "http://u:p@localhost:11434/v1" } });
    expect(screen.getByText(/không được chứa tên người dùng hay mật khẩu/)).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Base URL"), { target: { value: "http://localhost:11434/v1" } });
    fireEvent.change(modelInput(), { target: { value: "llama3.2" } });
    expect(saveButton().disabled).toBe(false);
    fireEvent.click(saveButton());
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1));
    expect(modelServices.save).toHaveBeenCalledWith({ apiBase: "http://localhost:11434/v1" });
    expect(onSave.mock.calls[0][0]).toMatchObject({
      envFile: PATH,
      provider: "other",
      model: "openai/llama3.2",
      apiBase: "http://localhost:11434/v1",
    });
  });

  it("Khác lấy danh sách trực tiếp qua base URL đã nhập; key gõ vào đi vào biến riêng của Khác", async () => {
    const { modelServices } = setup();
    await chooseProvider("Khác (tương thích OpenAI)");
    fireEvent.change(screen.getByLabelText("Base URL"), { target: { value: "http://localhost:1234/v1" } });
    fireEvent.change(modelInput(), { target: { value: "openai/qwen" } });
    fireEvent.change(keyInput(), { target: { value: "lm-studio-key-123" } });
    fireEvent.click(screen.getByRole("button", { name: "Lưu và lấy danh sách" }));
    await waitFor(() =>
      expect(modelServices.fetchCatalog).toHaveBeenLastCalledWith({
        provider: "other",
        live: true,
        corePath: undefined,
        baseUrl: "http://localhost:1234/v1",
      }),
    );
    expect(modelServices.save).toHaveBeenCalledWith({
      apiBase: "http://localhost:1234/v1",
      keyVar: "TWINLEX_CUSTOM_API_KEY",
      key: "lm-studio-key-123",
    });
  });

  it("thêm nhà cung cấp mới vào danh mục của lõi thì giao diện hiện nó, không cần sửa mã", async () => {
    const extra = provider({ id: "zeta", label: "Zeta AI", default_model: "zeta/z-1" });
    const { modelServices, onSave } = setup({ modelServices: fakeModelServices({}, [...PROVIDERS, extra]) });
    await chooseProvider("Zeta AI");
    expect(modelInput().value).toBe("zeta/z-1");
    fireEvent.change(keyInput(), { target: { value: "zeta-key-0123456" } });
    fireEvent.click(saveButton());
    await waitFor(() => expect(onSave).toHaveBeenCalled());
    expect(modelServices.save).toHaveBeenCalledWith({ keyVar: "ZETA_API_KEY", key: "zeta-key-0123456" });
  });

  it("lõi thiếu hoặc fetch_catalog bị từ chối: báo lỗi, không treo; Thử lại tải lại", async () => {
    const services = fakeModelServices();
    const ok = services.fetchCatalog;
    services.fetchCatalog = vi.fn(async () => Promise.reject("Không tìm thấy lõi twinlex trên PATH."));
    setup({ modelServices: services });
    expect(await screen.findByText(/Không tải được danh sách nhà cung cấp từ lõi dịch: Không tìm thấy lõi/)).toBeTruthy();
    vi.mocked(services.fetchCatalog).mockImplementation(ok);
    fireEvent.click(screen.getByRole("button", { name: "Thử lại" }));
    expect(await screen.findByRole("combobox", { name: "Nhà cung cấp" })).toBeTruthy();
  });

  it("danh mục quá thời gian chờ thì báo lỗi thay vì chờ mãi", async () => {
    setup({ modelServices: fakeModelServices({ fetchCatalog: vi.fn(() => new Promise<never>(() => undefined)) }), timeoutMs: 30 });
    expect(await screen.findByText(/sau thời gian chờ/)).toBeTruthy();
  });

  it("lỗi khi ghi thì hiện, không đóng hộp và giữ key đã gõ để sửa", async () => {
    const { onSave, onClose } = setup({
      modelServices: fakeModelServices({ save: vi.fn(async () => Promise.reject("Key có khoảng trắng ở đầu hoặc cuối.")) }),
    });
    await chooseProvider("Anthropic");
    fireEvent.change(keyInput(), { target: { value: "sk-x y" } });
    fireEvent.click(saveButton());
    expect(await screen.findByText("Không lưu được cấu hình model: Key có khoảng trắng ở đầu hoặc cuối.")).toBeTruthy();
    expect(onSave).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(keyInput().value).toBe("sk-x y");
  });

  it("đã có key: hiện Đã lưu key (không có giá trị) và Xóa key; Xóa key gọi Rust với tên biến", async () => {
    const services = fakeModelServices({ checkEnv: vi.fn(async () => ({ ...envOk, keyVarsPresent: ["ANTHROPIC_API_KEY"] })) });
    const { onKeyCleared } = setup({
      modelServices: services,
      settings: { envFile: PATH, provider: "anthropic", model: "anthropic/claude-sonnet-4-5" },
    });
    expect(await screen.findByText("Đã lưu key")).toBeTruthy();
    expect(modelInput().value).toBe("anthropic/claude-sonnet-4-5");
    expect(keyInput().value).toBe("");
    fireEvent.click(screen.getByRole("button", { name: "Xóa key" }));
    await waitFor(() => expect(services.clearKey).toHaveBeenCalledWith("ANTHROPIC_API_KEY"));
    await waitFor(() => expect(onKeyCleared).toHaveBeenCalledTimes(1));
  });

  it("chỉ đổi chủ đề khi đã cấu hình: Lưu không ghi lại file, kể cả khi lõi không trả danh mục", async () => {
    const services = fakeModelServices({ fetchCatalog: vi.fn(async () => Promise.reject("không có lõi")) });
    const { onSave } = setup({
      modelServices: services,
      settings: { envFile: PATH, provider: "anthropic", model: "anthropic/claude-sonnet-4-5" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Tối" }));
    fireEvent.click(saveButton());
    // the saved model configuration is left as it is: only the other settings are applied
    expect(onSave).toHaveBeenCalledWith({ corePath: null, noReview: false, theme: "dark" });
    expect(services.save).not.toHaveBeenCalled();
  });

  it("file .env cũ trong cài đặt bị bỏ qua: báo nhập key một lần, không đọc hay chuyển, lưu thì envFile thành file được quản lý", async () => {
    const { modelServices, onSave } = setup({
      settings: { envFile: "/Users/a/keys.env", model: "openrouter/old/model", provider: "openrouter" },
    });
    expect(await screen.findByText(/không dùng file .env bạn chọn trước đây nữa/)).toBeTruthy();
    expect(screen.queryByRole("combobox", { name: "Model dịch" })).toBeNull(); // old provider and model are not carried over
    expect(saveButton().disabled).toBe(true);
    await chooseProvider("Anthropic");
    expect(modelInput().value).toBe("anthropic/claude-haiku-4-5");
    fireEvent.change(keyInput(), { target: { value: SECRET } });
    fireEvent.click(saveButton());
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1));
    expect(onSave.mock.calls[0][0]).toMatchObject({ envFile: PATH, provider: "anthropic", model: "anthropic/claude-haiku-4-5" });
    const touched = JSON.stringify([
      vi.mocked(modelServices.checkEnv).mock.calls,
      vi.mocked(modelServices.save).mock.calls,
      vi.mocked(modelServices.fetchCatalog).mock.calls,
    ]);
    expect(touched).not.toContain("/Users/a/keys.env");
  });

  it("file được quản lý bị xóa khi envFile còn trỏ vào: báo bằng chữ của chế độ ứng dụng, không bảo chọn lại file", async () => {
    const gone: EnvCheck = { ...envOk, status: "not_found", message: `File cấu hình ${PATH} không còn tồn tại. Hãy chọn lại.` };
    setup({
      modelConfig: { path: PATH, exists: false },
      modelServices: fakeModelServices({ checkEnv: vi.fn(async () => gone) }),
      settings: { envFile: PATH, provider: "anthropic", model: "anthropic/claude-haiku-4-5" },
    });
    expect(await screen.findByText(/Cấu hình model của ứng dụng chưa được lưu \(file key chưa có hoặc đã bị xóa\)/)).toBeTruthy();
    expect(screen.queryByText(/Hãy chọn lại/)).toBeNull();
  });

  it("Rust không cho chỗ lưu cấu hình: báo lỗi và không lưu được", async () => {
    const { modelServices } = setup({ modelConfig: null });
    await chooseProvider("Anthropic");
    expect(screen.getByText(/không tìm được chỗ lưu cấu hình model/)).toBeTruthy();
    expect(saveButton().disabled).toBe(true);
    expect(modelServices.checkEnv).not.toHaveBeenCalled();
  });

  it("ô model như một select: bấm mũi tên thì mở đủ danh sách kèm giá mà không cần gõ; chọn thì điền; gõ thì lọc", async () => {
    setup();
    await chooseProvider("Anthropic");
    expect(modelInput().value).toBe("anthropic/claude-haiku-4-5"); // a value in the field does not narrow the list opened by the chevron
    press(screen.getByRole("button", { name: "Mở danh sách model" }));
    const options = await screen.findAllByRole("option");
    expect(options.map((o) => o.querySelector(".font-mono")?.textContent)).toEqual([
      "anthropic/claude-haiku-4-5",
      "anthropic/claude-sonnet-4-5",
    ]);
    expect(options[0].textContent).toContain("1 / 5 USD mỗi triệu token");
    press(options[1]);
    await waitFor(() => expect(modelInput().value).toBe("anthropic/claude-sonnet-4-5"));
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    expect(await suggestionsFor("haiku")).toEqual(["anthropic/claude-haiku-4-5"]);
  });

  it("danh sách rỗng (OpenRouter trước Lưu và lấy danh sách): mũi tên mở hộp nói lý do; tên gõ tự do vẫn được nhận", async () => {
    const { onSave } = setup({
      modelServices: fakeModelServices({
        fetchCatalog: vi.fn(async (req: CatalogRequest) => ({
          providers: PROVIDERS,
          provider: req.provider ?? null,
          models: req.provider ? [] : null,
          source: req.provider ? ("registry" as const) : null,
        })),
      }),
    });
    await chooseProvider("OpenRouter");
    press(screen.getByRole("button", { name: "Mở danh sách model" }));
    const empty = await screen.findByText("Chưa có gợi ý cho nhà cung cấp này: gõ tên model, hoặc bấm Lưu và lấy danh sách.", {
      selector: "[data-slot=autocomplete-empty]",
    });
    expect(empty).toBeTruthy();
    // the open popup makes the rest of the dialog inert for role queries: reach the field by id
    fireEvent.change(document.getElementById("model-name")!, { target: { value: "openrouter/qwen/qwen3-235b" } });
    fireEvent.change(document.getElementById("model-key")!, { target: { value: "sk-or-0123456789" } });
    fireEvent.click(screen.getByRole("button", { name: "Lưu cài đặt", hidden: true }));
    await waitFor(() => expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ model: "openrouter/qwen/qwen3-235b" })));
  });
});

describe("kiểm tra đầu vào", () => {
  it("base URL theo đúng luật của Rust", () => {
    for (const ok of ["http://localhost:11434/v1", "https://api.groq.com/openai/v1", " http://127.0.0.1:1234/v1 "])
      expect(apiBaseError(ok)).toBeNull();
    expect(apiBaseError("")).toContain("Nhập base URL");
    expect(apiBaseError("ftp://x/v1")).toContain("http:// hoặc https://");
    expect(apiBaseError("localhost:11434")).not.toBeNull();
    expect(apiBaseError("http://user:pass@host/v1")).toContain("tên người dùng");
    expect(apiBaseError("http://host/v1?key=sk-1")).toContain("?query");
    expect(apiBaseError("http://host/v1#x")).toContain("#fragment");
    expect(apiBaseError("http://host/v 1")).toContain("khoảng trắng");
    expect(apiBaseError(`http://h/${"a".repeat(2100)}`)).toContain("2048");
  });

  it("thêm tiền tố provider khi thiếu, giữ nguyên khi đã có", () => {
    expect(qualifyModel("openai", "llama3.2")).toBe("openai/llama3.2");
    expect(qualifyModel("openai", " openai/llama3.2 ")).toBe("openai/llama3.2");
    expect(qualifyModel("openai", "meta-llama/Llama-3-8B")).toBe("openai/meta-llama/Llama-3-8B");
    expect(qualifyModel("openai", "")).toBe("");
  });
});
