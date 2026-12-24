import { vi } from "vitest";
import type { AccountServices, AccountState } from "../translate/accounts";

/** Account services over the list in `accounts`; nothing reaches Rust. A sign-in never ends unless `signIn` is replaced. */
export function fakeAccountServices(accounts: AccountState[] = [], over: Partial<AccountServices> = {}): AccountServices {
  return {
    list: vi.fn(async () => accounts.map((a) => ({ ...a }))),
    signIn: vi.fn(() => new Promise<void>(() => {})),
    paste: vi.fn(async () => undefined),
    cancel: vi.fn(async () => undefined),
    signOut: vi.fn(async () => undefined),
    openUrl: vi.fn(async () => undefined),
    copyText: vi.fn(async () => undefined),
    ...over,
  };
}
