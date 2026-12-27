// @vitest-environment happy-dom

import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { INSTALL_COMMAND } from "../shell/use-notice-toasts";
import type { AppState, Settings } from "../state/store";
import { fakeAccountServices } from "../test/fake-accounts";
import { anthropicProvider, claudeAccount } from "../test/fake-providers";
import type { CatalogRequest, CoreInfo, EnvCheck, ModelConfigPath } from "../translate/client";
import { SettingsDialog, type SettingsServices } from "./settings-dialog";
import type { ModelServices } from "./use-model-catalog";

afterEach(cleanup);

const MANAGED = "/Users/a/Library/Application Support/vn.twinlex/secrets/model.env";
const config: ModelConfigPath = { path: MANAGED, exists: true };
const anthropic = anthropicProvider;
/** Configured in the app: the env file is the managed file. */
const settings: Settings = {
  envFile: MANAGED,
  model: "anthropic/claude-haiku-4-5",
  corePath: null,
  pages: "",
  noReview: false,
  notify: true,
  ignoreCache: false,
  theme: "system",
  provider: "anthropic",
  apiBase: null,
};
const ok: EnvCheck = {
  status: "ok",
  message: null,
  model: "anthropic/claude-haiku-4-5",
  fileModel: null,
  reviewModel: null,
  glossaryModel: null,
  customApiBase: false,
  missing: [],
  signedOut: [],
  keyVarsPresent: ["ANTHROPIC_API_KEY"],
  unverified: [],
};
const info: CoreInfo = {
  command: { source: "installed", program: "twinlex", prefix: [], cwd: null, display: "twinlex" },
  version: "0.9.0",
  skipped: [],
};

function fakeServices(over: Partial<SettingsServices> = {}): SettingsServices {
  return { pickFile: vi.fn(async () => null), checkCore: vi.fn(async () => info), copyText: vi.fn(async () => undefined), ...over };
}

function fakeModelServices(): ModelServices {
  return {
    fetchCatalog: vi.fn(async (req: CatalogRequest) => ({
      providers: [anthropic, claudeAccount],
      provider: req.provider ?? null,
      models: req.provider ? [] : null,
      source: req.provider ? ("registry" as const) : null,
    })),
    save: vi.fn(async () => ({ path: MANAGED })),
    clearKey: vi.fn(async () => ({ path: MANAGED })),
    checkEnv: vi.fn(async () => ok),
    checkConnection: vi.fn(async () => ({ ok: true, model: null, latency_s: 1, price_known: true, error: null })),
  };
}

function setup(over: { settings?: Partial<Settings>; core?: AppState["core"]; services?: SettingsServices; onboarding?: boolean } = {}) {
  const props = { onSave: vi.fn(), onAppChange: vi.fn(), onClose: vi.fn(), onOnboarding: over.onboarding ? vi.fn() : undefined };
  const services = over.services ?? fakeServices();
  const modelServices = fakeModelServices();
  const accountServices = fakeAccountServices([{ id: "claude", label: "Claude", billing: "plan", signed_in: false, expired: false }]);
  const all = { ...settings, ...over.settings };
  const ui = (open: boolean) => (
    <SettingsDialog
      open={open}
      settings={all}
      core={over.core ?? { status: "ok", info }}
      services={services}
      modelConfig={config}
      modelServices={modelServices}
      accountServices={accountServices}
      {...props}
    />
  );
  const utils = render(ui(true));
  return { ...props, services, modelServices, rerender: (open: boolean) => utils.rerender(ui(open)) };
}

const save = () => screen.getByRole("button", { name: "Lưu cài đặt" }) as HTMLButtonElement;
const openApp = () => fireEvent.click(screen.getByRole("button", { name: "Ứng dụng" }));

describe("Cài đặt", () => {
  it("đăng nhập Claude được khi chọn Claude; Hủy chỉ đóng hộp đăng nhập, Cài đặt vẫn mở", async () => {
    const { onClose } = setup({ settings: { provider: "claude", model: "claude/claude-haiku-5" } });
    const account = await screen.findByRole("group", { name: "Tài khoản Claude" });
    fireEvent.click(await within(account).findByRole("button", { name: "Continue with Claude" }));
    const signIn = await screen.findByRole("dialog", { name: "Đăng nhập Claude" });
    fireEvent.click(within(signIn).getByRole("button", { name: "Hủy" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Đăng nhập Claude" })).toBeNull());
    expect(await screen.findByRole("dialog", { name: "Cài đặt" })).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("là hộp thoại mang pt-ui; hai mục AI dịch và Ứng dụng; chỉ có cấu hình model trong ứng dụng, không có file .env", async () => {
    const { modelServices } = setup();
    const dialog = await screen.findByRole("dialog", { name: "Cài đặt" });
    expect(dialog.classList.contains("pt-ui")).toBe(true);
    expect(screen.getByRole("group", { name: "Cấu hình model" })).toBeTruthy();
    expect(screen.queryByRole("radio")).toBeNull();
    expect(screen.queryByText(/Dùng file \.env|File cấu hình|TWINLEX_REVIEW_MODEL/)).toBeNull();
    expect(await screen.findByText("Đã lưu key")).toBeTruthy();
    // the managed file is checked when the dialog opens
    await waitFor(() => expect(modelServices.checkEnv).toHaveBeenCalledWith(MANAGED, "anthropic/claude-haiku-4-5", null));
    openApp();
    expect(screen.queryByRole("group", { name: "Cấu hình model" })).toBeNull();
    expect(screen.getByText("Sẵn sàng")).toBeTruthy();
    expect(screen.getByText(/bản cài trên máy · 0\.9\.0/)).toBeTruthy();
  });

  it("AI dịch chỉ áp khi bấm Lưu cài đặt; cấu hình model không đổi thì không ghi lại", async () => {
    const { onSave, onClose, modelServices } = setup();
    await screen.findByRole("combobox", { name: "Nhà cung cấp" });
    fireEvent.click(screen.getByRole("switch", { name: "Soát lại bản dịch" }));
    expect(onSave).not.toHaveBeenCalled();
    fireEvent.click(save());
    expect(onSave).toHaveBeenCalledWith({ noReview: true });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(modelServices.save).not.toHaveBeenCalled();
  });

  it("sửa ở AI dịch rồi sang Ứng dụng: vẫn còn nút Lưu, không có nút Đóng làm mất thay đổi", async () => {
    const { onSave } = setup({ onboarding: true });
    fireEvent.click(screen.getByRole("switch", { name: "Soát lại bản dịch" }));
    fireEvent.click(screen.getByRole("button", { name: "Ứng dụng" }));
    expect(screen.queryByRole("button", { name: "Đóng" })).toBeNull();
    expect(screen.getByText("Thay đổi ở mục AI dịch chưa lưu.")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Mở hướng dẫn" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Lưu cài đặt" }));
    await waitFor(() => expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ noReview: true })));
  });

  it("Ứng dụng: đổi giao diện là áp ngay, chỉ có nút Đóng", async () => {
    const { onSave, onClose, onAppChange } = setup({ settings: { theme: "light" } });
    openApp();
    fireEvent.click(screen.getByRole("button", { name: "Tối" }));
    expect(onAppChange).toHaveBeenLastCalledWith({ theme: "dark" });
    expect(screen.queryByRole("button", { name: "Lưu cài đặt" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Đóng" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onSave).not.toHaveBeenCalled();
  });

  it("đóng mà không Lưu thì không đổi gì ở mục AI dịch", async () => {
    const { onSave, onClose, modelServices } = setup();
    fireEvent.change(await screen.findByLabelText("API key"), { target: { value: "sk-ant-0123456789" } });
    fireEvent.keyDown(await screen.findByRole("dialog", { name: "Cài đặt" }), { key: "Escape" });
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
    expect(onSave).not.toHaveBeenCalled();
    expect(modelServices.save).not.toHaveBeenCalled();
  });

  it("mở lại sau khi đóng không Lưu: bản nháp lấy lại từ Cài đặt, ô key trống", async () => {
    const { rerender } = setup();
    const model = (await screen.findByLabelText("Model dịch")) as HTMLInputElement; // no model list here: a box
    fireEvent.change(model, { target: { value: "anthropic/claude-sonnet-4-5" } });
    fireEvent.change(screen.getByLabelText("API key"), { target: { value: "sk-ant-0123456789" } });
    rerender(false);
    rerender(true);
    expect(((await screen.findByLabelText("Model dịch")) as HTMLInputElement).value).toBe("anthropic/claude-haiku-4-5");
    expect((screen.getByLabelText("API key") as HTMLInputElement).value).toBe("");
  });

  it("còn file .env cũ trong cài đặt: báo phải nhập key một lần, không đọc file đó, form bắt đầu trống", async () => {
    const { modelServices } = setup({ settings: { envFile: "/Users/a/keys.env", model: "openrouter/old/model", provider: null } });
    expect(await screen.findByText(/không dùng file .env bạn chọn trước đây nữa/)).toBeTruthy();
    expect(screen.queryByLabelText("Model dịch")).toBeNull(); // no provider yet: the old model is not carried over
    expect(save().disabled).toBe(true);
    await waitFor(() => expect(modelServices.checkEnv).toHaveBeenCalled());
    for (const [file] of vi.mocked(modelServices.checkEnv).mock.calls) expect(file).toBe(MANAGED);
  });

  it("thiếu lõi: mở thẳng mục Ứng dụng; lệnh cài kèm Sao chép lệnh; Kiểm tra lại tìm thấy lõi; Chọn… và Về tự tìm đổi đường dẫn ngay", async () => {
    const services = fakeServices({ pickFile: vi.fn(async () => "/opt/twinlex") });
    const { onAppChange } = setup({ core: { status: "missing", error: "không có trên PATH" }, services });
    expect(screen.getByText("Chưa tìm thấy")).toBeTruthy();
    expect(screen.getByText(INSTALL_COMMAND)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Sao chép lệnh" }));
    expect(services.copyText).toHaveBeenCalledWith(INSTALL_COMMAND);
    expect(await screen.findByText("Đã sao chép.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Kiểm tra lại" }));
    expect(await screen.findByText("Sẵn sàng")).toBeTruthy();
    expect(services.checkCore).toHaveBeenLastCalledWith(null);
    fireEvent.click(screen.getByRole("button", { name: "Chọn…" }));
    await waitFor(() => expect(services.checkCore).toHaveBeenLastCalledWith("/opt/twinlex"));
    expect(onAppChange).toHaveBeenLastCalledWith({ corePath: "/opt/twinlex" });
    fireEvent.click(screen.getByRole("button", { name: "Về tự tìm" }));
    expect(services.checkCore).toHaveBeenLastCalledWith(null);
    expect(onAppChange).toHaveBeenLastCalledWith({ corePath: null });
  });

  it("Phím tắt mở bảng phím tắt; Hướng dẫn cài đặt mở Màn chào; thân cuộn, chân cố định", async () => {
    const { onOnboarding, onClose } = setup({ onboarding: true });
    expect(screen.getByTestId("settings-body").className).toContain("overflow-y-auto");
    expect(screen.getByTestId("settings-body").contains(save())).toBe(false);
    openApp();
    fireEvent.click(screen.getByRole("button", { name: "Xem phím tắt" }));
    expect(await screen.findByRole("dialog", { name: "Phím tắt" })).toBeTruthy();
    cleanup();
    const second = setup({ onboarding: true });
    openApp();
    fireEvent.click(screen.getByRole("button", { name: "Mở hướng dẫn" }));
    expect(second.onClose).toHaveBeenCalled();
    expect(second.onOnboarding).toHaveBeenCalledTimes(1);
    expect(onOnboarding).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });
});
