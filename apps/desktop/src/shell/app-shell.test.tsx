// @vitest-environment happy-dom
import { act, cleanup, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Controller } from "../state/controller";
import { initialState } from "../state/store";
import { UpdateProvider } from "../update/update-context";
import type { UpdateServices } from "../update/use-app-update";
import { AppShell } from "./app-shell";

type DropPayload = { type: "enter" | "over"; paths?: string[] } | { type: "drop"; paths: string[] } | { type: "leave" };
let dropHandler: ((event: { payload: DropPayload }) => void) | null = null;

vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: (fn: (event: { payload: DropPayload }) => void) => {
      dropHandler = fn;
      return Promise.resolve(() => (dropHandler = null));
    },
  }),
}));

let menuHandler: ((item: "settings" | "check-updates") => void) | null = null;
vi.mock("../translate/client", async (original) => ({
  ...(await original<typeof import("../translate/client")>()),
  onAppMenu: (fn: (item: "settings" | "check-updates") => void) => {
    menuHandler = fn;
    return Promise.resolve(() => (menuHandler = null));
  },
}));

afterEach(cleanup);

function fakeController(): Controller {
  const async = () => vi.fn(async () => undefined);
  return {
    state: { ...initialState, settingsLoaded: true, core: { status: "ok" } },
    dispatch: vi.fn(),
    flushAll: vi.fn(async () => undefined),
    pickPdf: async(),
    forgetRecent: async(),
    openPdf: vi.fn(),
    openOrAdd: async(),
    translate: vi.fn(async () => false),
    appendPages: vi.fn(async () => false),
    translateFiles: vi.fn(async () => 0),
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

describe("khung ứng dụng: bố cục", () => {
  it("khung ngoài cao đúng khung nhìn và cắt mọi phần tràn, để cửa sổ không bao giờ có thanh cuộn ngoài cùng", async () => {
    const { container } = render(<AppShell controller={fakeController()} screen="library" />);
    await act(async () => undefined);
    const shell = container.querySelector("[data-app-shell]")!;
    expect(shell.classList).toContain("h-full");
    expect(shell.classList).toContain("overflow-clip");
  });
});

describe("khung ứng dụng: kéo thả", () => {
  it("đang kéo thì hiện lớp phủ; thả nhiều file chỉ chuyển cho openOrAdd, không xếp lần dịch nào", async () => {
    const controller = fakeController();
    render(<AppShell controller={controller} screen="library" />);
    await act(async () => undefined);
    expect(within(screen.getByRole("complementary", { name: "Điều hướng" })).getByRole("button", { name: "Mở PDF" })).toBeTruthy();
    act(() => dropHandler?.({ payload: { type: "enter", paths: ["/d/a.pdf"] } }));
    expect(screen.getByText("Thả PDF để thêm vào Thư viện")).toBeTruthy();
    act(() => dropHandler?.({ payload: { type: "drop", paths: ["/d/a.pdf", "/d/b.pdf"] } }));
    expect(screen.queryByText("Thả PDF để thêm vào Thư viện")).toBeNull();
    expect(controller.openOrAdd).toHaveBeenCalledWith(["/d/a.pdf", "/d/b.pdf"]);
    expect(controller.translate).not.toHaveBeenCalled();
    expect(controller.appendPages).not.toHaveBeenCalled();
    expect(controller.rebuild).not.toHaveBeenCalled();
  });
});

describe("khung ứng dụng: menu macOS", () => {
  it("Settings… mở hộp Cài đặt", async () => {
    render(<AppShell controller={fakeController()} screen="library" />);
    await act(async () => undefined);
    expect(screen.queryByRole("dialog", { name: "Cài đặt" })).toBeNull();
    await act(async () => menuHandler?.("settings"));
    expect(screen.getByRole("dialog", { name: "Cài đặt" })).toBeTruthy();
  });

  it("Check for Updates… chỉ mở hộp thoại cập nhật và hiện kết quả ở đó", async () => {
    const services: UpdateServices = {
      check: async () => null,
      support: async () => "supported",
      relaunch: async () => undefined,
      clearDownloads: vi.fn(async () => undefined),
      focus: vi.fn(async () => undefined),
      currentVersion: async () => "0.1.0",
      storage: {
        announced: async () => null,
        setAnnounced: async () => undefined,
        setPending: async () => undefined,
        clearPending: async () => undefined,
        takePending: async () => null,
      },
    };
    render(
      <UpdateProvider busy={false} flush={async () => undefined} services={services} startupDelayMs={null}>
        <AppShell controller={fakeController()} screen="library" />
      </UpdateProvider>,
    );
    await act(async () => undefined);
    await act(async () => menuHandler?.("check-updates"));
    expect(screen.getByRole("dialog", { name: "Đã là bản mới nhất" })).toBeTruthy();
    expect(screen.queryByRole("dialog", { name: "Cài đặt" })).toBeNull();
  });
});
