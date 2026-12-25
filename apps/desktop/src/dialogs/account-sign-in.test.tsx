// @vitest-environment happy-dom

import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeAccountServices } from "../test/fake-accounts";
import type { AccountServices, AccountState, SignInEvent, SignInFailure } from "../translate/accounts";
import { AccountList } from "./account-list";
import { AccountSignInDialog } from "./account-sign-in";
import { useAccounts } from "./use-accounts";

const openUrl = vi.hoisted(() => vi.fn(async (_url: string) => undefined));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl }));

afterEach(cleanup);

const URL = "https://claude.ai/oauth/authorize?code=true";
const account = (over: Partial<AccountState>): AccountState => ({
  id: "claude",
  label: "Claude",
  billing: "plan",
  signed_in: false,
  expired: false,
  ...over,
});

interface Attempt {
  account: string;
  emit(event: SignInEvent): void;
  done(): void;
  fail(failure: SignInFailure): void;
}

/** The account block with its dialog, as Settings shows them. */
function Accounts({ services }: { services: AccountServices }) {
  const accounts = useAccounts(services, true);
  return (
    <>
      <AccountList accounts={accounts} />
      <AccountSignInDialog signIn={accounts.signIn} />
    </>
  );
}

/** A gateway whose sign-ins the test drives by hand; the accounts are what `state` holds. */
function setup(state: AccountState[] = [account({})], over: Partial<AccountServices> = {}) {
  const attempts: Attempt[] = [];
  const services = fakeAccountServices(state, {
    signIn: vi.fn(
      (id: string, onEvent: (e: SignInEvent) => void) =>
        new Promise<void>((resolve, reject) => attempts.push({ account: id, emit: onEvent, done: resolve, fail: reject })),
    ),
    ...over,
  });
  const utils = render(<Accounts services={services} />);
  return { services, attempts, state, ...utils };
}

const row = (name: string) => screen.findByRole("listitem", { name });
const dialog = () => screen.findByRole("dialog", { name: "Đăng nhập Claude" });
const button = (name: string) => screen.getByRole("button", { name });

async function openSignIn(t: ReturnType<typeof setup>) {
  fireEvent.click(within(await row("Claude")).getByRole("button", { name: "Continue with Claude" }));
  await dialog();
  await waitFor(() => expect(t.attempts.length).toBeGreaterThan(0));
  return t.attempts[t.attempts.length - 1];
}

describe("đăng nhập tài khoản", () => {
  it("bấm đăng nhập là mở ngay trình duyệt, không có cảnh báo; xong thì hộp thoại đóng và danh sách đọc lại", async () => {
    const t = setup();
    const attempt = await openSignIn(t);
    expect(attempt.account).toBe("claude");
    act(() => attempt.emit({ event: "auth_url", url: URL }));
    await waitFor(() => expect(t.services.openUrl).toHaveBeenCalledWith(URL));
    expect(screen.queryByRole("alert")).toBeNull();
    fireEvent.click(button("Mở lại trình duyệt"));
    await waitFor(() => expect(t.services.openUrl).toHaveBeenCalledTimes(2));
    fireEvent.click(button("Sao chép địa chỉ"));
    expect(await screen.findByRole("button", { name: "Đã sao chép" })).toBeTruthy();
    expect(t.services.copyText).toHaveBeenCalledWith(URL);
    t.state[0].signed_in = true;
    await act(async () => attempt.done());
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await within(await row("Claude")).findByText("Đã đăng nhập")).toBeTruthy();
    expect(t.services.cancel).not.toHaveBeenCalled();
  });

  it("không mở được trình duyệt: nói rõ để người dùng tự sao chép địa chỉ", async () => {
    const t = setup(undefined, { openUrl: vi.fn(async () => Promise.reject(new Error("không có trình duyệt"))) });
    const attempt = await openSignIn(t);
    act(() => attempt.emit({ event: "auth_url", url: URL }));
    expect((await screen.findByRole("alert")).textContent).toContain("Không mở được trình duyệt");
  });

  it("nhập mã: hiện mã trước, chỉ mở trang khi bấm", async () => {
    const t = setup();
    const attempt = await openSignIn(t);
    act(() => attempt.emit({ event: "device_code", user_code: "ABCD-1234", url: "https://x.ai/device", expires_in: 900 }));
    expect((await screen.findByLabelText("Mã đăng nhập")).textContent).toBe("ABCD-1234");
    expect(screen.getByText("Mã có hạn trong 15 phút.")).toBeTruthy();
    expect(t.services.openUrl).not.toHaveBeenCalled();
    fireEvent.click(button("Mở trang nhập mã"));
    await waitFor(() => expect(t.services.openUrl).toHaveBeenCalledWith("https://x.ai/device"));
    fireEvent.click(button("Sao chép mã"));
    await waitFor(() => expect(t.services.copyText).toHaveBeenCalledWith("ABCD-1234"));
  });

  it("dán địa chỉ trang cuối: chỉ có khi cổng cho phép; dán sai thì báo và dán lại được", async () => {
    const paste = vi.fn<AccountServices["paste"]>().mockRejectedValueOnce("không phải một địa chỉ").mockResolvedValue(undefined);
    const t = setup(undefined, { paste });
    const attempt = await openSignIn(t);
    act(() => attempt.emit({ event: "auth_url", url: URL }));
    expect(screen.queryByText("Trình duyệt không quay lại được?")).toBeNull();
    act(() => attempt.emit({ event: "paste_allowed" }));
    fireEvent.click(button("Trình duyệt không quay lại được?"));
    const input = (await screen.findByLabelText("Địa chỉ của trang cuối cùng")) as HTMLInputElement;
    fireEvent.change(input, { target: { value: "lạ" } });
    fireEvent.click(button("Gửi"));
    expect(await screen.findByText("không phải một địa chỉ")).toBeTruthy();
    fireEvent.change(input, { target: { value: "http://localhost:1/cb?code=a" } });
    fireEvent.click(button("Gửi"));
    expect(await screen.findByText("Đã gửi, đang hoàn tất đăng nhập…")).toBeTruthy();
    expect(paste).toHaveBeenLastCalledWith("http://localhost:1/cb?code=a");
    expect(input.value).toBe("");
  });

  it("cổng bận và hết giờ: báo lý do, Thử lại chạy lần mới", async () => {
    const t = setup();
    const first = await openSignIn(t);
    await act(async () => first.fail({ code: "port_busy", message: "có thể do Codex CLI: hãy đóng nó rồi thử lại" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Cổng đăng nhập đang bận");
    expect(alert.textContent).toContain("Có thể do Codex CLI");
    fireEvent.click(button("Thử lại"));
    await waitFor(() => expect(t.attempts.length).toBe(2));
    expect(screen.queryByRole("alert")).toBeNull();
    await act(async () => t.attempts[1].fail({ code: "timeout", message: "quá 10 phút" }));
    expect((await screen.findByRole("alert")).textContent).toContain("Hết giờ đăng nhập");
    fireEvent.click(button("Đóng"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(t.services.cancel).not.toHaveBeenCalled(); // nothing was running any more
  });

  it("Hủy: dừng lần đăng nhập, đọc lại danh sách; lần sau đợi lần cũ dừng hẳn, bước đến muộn của lần cũ bị bỏ", async () => {
    let cancelled = () => {};
    const t = setup(undefined, { cancel: vi.fn(() => new Promise<void>((resolve) => (cancelled = resolve))) });
    const first = await openSignIn(t);
    fireEvent.click(button("Hủy"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(t.services.cancel).toHaveBeenCalledTimes(1);
    fireEvent.click(within(await row("Claude")).getByRole("button", { name: "Continue with Claude" }));
    await dialog();
    act(() => first.emit({ event: "auth_url", url: URL }));
    expect(t.services.openUrl).not.toHaveBeenCalled();
    expect(t.attempts.length).toBe(1);
    const reads = vi.mocked(t.services.list).mock.calls.length;
    await act(async () => {
      first.fail({ code: "cancelled", message: "đã hủy" });
      cancelled();
    });
    await waitFor(() => expect(t.attempts.length).toBe(2));
    expect(vi.mocked(t.services.list).mock.calls.length).toBe(reads + 1);
    expect(await dialog()).toBeTruthy();
  });

  it("đóng Cài đặt giữa chừng thì hủy lần đăng nhập", async () => {
    const t = setup();
    await openSignIn(t);
    t.unmount();
    expect(t.services.cancel).toHaveBeenCalledTimes(1);
  });
});

describe("danh sách tài khoản", () => {
  it("dựng theo dữ liệu của cổng: ChatGPT dùng chữ của OpenAI, tài khoản hết phiên thì đăng nhập lại", async () => {
    setup([
      account({ expired: true }),
      account({ id: "chatgpt", label: "ChatGPT" }),
      account({ id: "moi", label: "Tài khoản mới", signed_in: true }),
    ]);
    const claude = within(await row("Claude"));
    expect(claude.getByText("Đã hết phiên")).toBeTruthy();
    expect(claude.getByRole("button", { name: "Continue with Claude" })).toBeTruthy();
    expect(within(await row("ChatGPT")).getByRole("button", { name: "Continue with ChatGPT" })).toBeTruthy();
    expect(within(await row("Tài khoản mới")).getByRole("button", { name: "Đăng xuất" })).toBeTruthy();
  });

  it("đăng xuất: đọc lại danh sách và chỉ chỗ gỡ hẳn quyền; lỗi thì báo", async () => {
    const t = setup([account({ signed_in: true })]);
    fireEvent.click(within(await row("Claude")).getByRole("button", { name: "Đăng xuất" }));
    t.state[0].signed_in = false;
    expect(await screen.findByText(/Đã đăng xuất Claude trên máy này/)).toBeTruthy();
    expect(t.services.signOut).toHaveBeenCalledWith("claude");
    expect(await within(await row("Claude")).findByRole("button", { name: "Continue with Claude" })).toBeTruthy();
    cleanup();
    setup([account({ signed_in: true })], { signOut: vi.fn(async () => Promise.reject("file đang bị khóa")) });
    fireEvent.click(within(await row("Claude")).getByRole("button", { name: "Đăng xuất" }));
    expect((await screen.findByRole("alert")).textContent).toBe("Không đăng xuất được Claude: file đang bị khóa");
  });

  it("nút ChatGPT theo mẫu của OpenAI: có logo, bấm là đăng nhập ngay, không có hộp xác nhận thêm", async () => {
    const t = setup([account({ id: "chatgpt", label: "ChatGPT" })]);
    const signIn = within(await row("ChatGPT")).getByRole("button", { name: "Continue with ChatGPT" });
    expect(signIn.querySelectorAll("img")).toHaveLength(2); // for the light and the dark theme
    fireEvent.click(signIn);
    await waitFor(() => expect(t.services.signIn).toHaveBeenCalledWith("chatgpt", expect.any(Function)));
  });

  it("nút Claude cùng kiểu với nút ChatGPT, có logo", async () => {
    setup([account({}), account({ id: "chatgpt", label: "ChatGPT" })]);
    const claude = within(await row("Claude")).getByRole("button", { name: "Continue with Claude" });
    expect(claude.querySelectorAll("img")).toHaveLength(1);
    expect(claude.className).toBe(within(await row("ChatGPT")).getByRole("button", { name: "Continue with ChatGPT" }).className);
  });

  it("đăng xuất ChatGPT: chỉ đúng trang gỡ quyền trong ChatGPT; tài khoản khác không có link này", async () => {
    setup([account({ id: "chatgpt", label: "ChatGPT", signed_in: true })]);
    fireEvent.click(within(await row("ChatGPT")).getByRole("button", { name: "Đăng xuất" }));
    expect(await screen.findByText(/hãy gỡ Twinlex trong phần cài đặt của ChatGPT/)).toBeTruthy();
    fireEvent.click(button("Mở cài đặt ChatGPT"));
    expect(openUrl).toHaveBeenCalledWith("https://chatgpt.com/settings/usage");
    cleanup();
    setup([account({ signed_in: true })]);
    fireEvent.click(within(await row("Claude")).getByRole("button", { name: "Đăng xuất" }));
    expect(await screen.findByText(/Đã đăng xuất Claude/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Mở cài đặt ChatGPT" })).toBeNull();
  });

  it("không tìm thấy cổng: báo lý do và Thử lại", async () => {
    const list = vi
      .fn<AccountServices["list"]>()
      .mockRejectedValueOnce("không tìm thấy cổng model")
      .mockResolvedValue([account({})]);
    setup([], { list });
    expect((await screen.findByRole("alert")).textContent).toContain("không tìm thấy cổng model");
    fireEvent.click(button("Thử lại"));
    expect(await row("Claude")).toBeTruthy();
  });

  it("tài khoản không phải gói (OpenRouter): nói rõ là key lâu dài, trả tiền theo mức dùng", async () => {
    setup([account({}), account({ id: "openrouter-account", label: "OpenRouter", billing: "api" })]);
    expect((await row("OpenRouter")).textContent).toContain("key lâu dài, trả tiền theo mức dùng, không phải gói");
    expect((await row("Claude")).textContent).not.toContain("trả tiền theo mức dùng");
  });
});
