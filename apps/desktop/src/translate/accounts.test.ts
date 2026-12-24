// @vitest-environment happy-dom

import type { Channel } from "@tauri-apps/api/core";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { afterEach, describe, expect, it } from "vitest";
import { appAccountServices, type SignInEvent, signInFailure } from "./accounts";

afterEach(clearMocks);

describe("tài khoản qua Rust", () => {
  it("gọi đúng tên lệnh và tham số của accounts.rs; các bước đăng nhập đi qua kênh riêng của lần gọi", async () => {
    const calls: [string, unknown][] = [];
    mockIPC((command, args) => {
      const { onEvent, ...rest } = (args ?? {}) as { onEvent?: Channel<SignInEvent> };
      onEvent?.onmessage({ event: "paste_allowed" });
      calls.push([command, rest]);
      return command === "list_accounts" ? [] : null;
    });
    const events: SignInEvent[] = [];
    expect(await appAccountServices.list()).toEqual([]);
    await appAccountServices.signIn("claude", (e) => events.push(e));
    await appAccountServices.paste("http://localhost:1/cb");
    await appAccountServices.cancel();
    await appAccountServices.signOut("claude");
    expect(calls).toEqual([
      ["list_accounts", {}],
      ["account_sign_in", { account: "claude" }],
      ["account_paste_address", { address: "http://localhost:1/cb" }],
      ["account_cancel_sign_in", {}],
      ["account_sign_out", { account: "claude" }],
    ]);
    expect(events).toEqual([{ event: "paste_allowed" }]);
  });

  it("lỗi của Rust giữ nguyên mã; lỗi khác thành failed", () => {
    expect(signInFailure({ code: "timeout", message: "quá giờ" })).toEqual({ code: "timeout", message: "quá giờ" });
    expect(signInFailure("lỗi lạ")).toEqual({ code: "failed", message: "lỗi lạ" });
    expect(signInFailure(new Error("hỏng"))).toEqual({ code: "failed", message: "hỏng" });
  });
});
