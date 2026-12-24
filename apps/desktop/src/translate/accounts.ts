// Model accounts (Claude, ChatGPT...) through Rust `accounts.rs`, which runs the model gateway. No type here has a token: Rust passes on only
// these fields. The list of accounts is the gateway's; the app does not keep one of its own.
import { Channel, invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";

export interface AccountState {
  id: string;
  label: string;
  /** `plan`: calls use up a subscription; `api`: paid per use. */
  billing: string;
  signed_in: boolean;
  /** The provider ended the sign-in: the user has to sign in again. */
  expired: boolean;
}

/** A step of a running sign-in. */
export type SignInEvent =
  | { event: "auth_url"; url: string }
  | { event: "device_code"; user_code: string; url: string; expires_in: number | null }
  /** The browser may be unable to come back by itself: the user may paste the address of its last page. */
  | { event: "paste_allowed" }
  | { event: "progress"; message: string };

export type SignInFailureCode = "closed" | "unknown_account" | "port_busy" | "timeout" | "cancelled" | "failed";

export interface SignInFailure {
  code: SignInFailureCode;
  message: string;
}

/** What the account screens do with the machine (tests replace it with a fake). */
export interface AccountServices {
  list(): Promise<AccountState[]>;
  /** Resolves once signed in; rejects with a `SignInFailure`. Rust restarts the reading assistant after a success. */
  signIn(account: string, onEvent: (event: SignInEvent) => void): Promise<void>;
  /** Passes on the address of the browser's last page. */
  paste(address: string): Promise<void>;
  /** Ends the running sign-in; resolves once it is over. */
  cancel(): Promise<void>;
  signOut(account: string): Promise<void>;
  openUrl(url: string): Promise<void>;
  copyText(text: string): Promise<void>;
}

export const appAccountServices: AccountServices = {
  list: () => invoke<AccountState[]>("list_accounts"),
  signIn: (account, onEvent) => {
    const channel = new Channel<SignInEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("account_sign_in", { account, onEvent: channel });
  },
  paste: (address) => invoke<void>("account_paste_address", { address }),
  cancel: () => invoke<void>("account_cancel_sign_in"),
  signOut: (account) => invoke<void>("account_sign_out", { account }),
  openUrl: (url) => openUrl(url),
  copyText: (text) => navigator.clipboard.writeText(text),
};

/** The reason a sign-in ended, also when the call itself failed (then the error is a string or an `Error`). */
export function signInFailure(error: unknown): SignInFailure {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) return error as SignInFailure;
  return { code: "failed", message: error instanceof Error ? error.message : String(error) };
}
