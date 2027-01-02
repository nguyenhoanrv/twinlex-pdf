// `login <account>`: runs a sign-in and tells the app about it, one JSON object per stdout line. No line ever carries a token.
import { createInterface } from "node:readline";
import type { AuthEvent } from "@earendil-works/pi-ai";
import type { AccountsStore } from "./accounts-store.ts";
import { GatewayError } from "./errors.ts";
import { ACCOUNTS, accountById, CLOSED_LOGINS } from "./providers.ts";
import { redactSignIn } from "./redact.ts";
import { signIn } from "./routes/account.ts";

const SIGN_IN_TIMEOUT_MS = 10 * 60 * 1000;

export type LoginErrorCode = "closed" | "unknown_account" | "port_busy" | "timeout" | "cancelled" | "failed";

export type LoginEvent =
  | { event: "auth_url"; url: string }
  | { event: "device_code"; user_code: string; url: string; expires_in: number | null }
  /** The app may offer a box for the address of the last page; a line on stdin answers it. */
  | { event: "paste_allowed" }
  | { event: "progress"; message: string }
  | { event: "done"; account: string }
  | { event: "error"; code: LoginErrorCode; message: string };

class LoginError extends Error {
  readonly code: LoginErrorCode;

  constructor(code: LoginErrorCode, message: string) {
    super(message);
    this.code = code;
  }
}

function toEvent(event: AuthEvent): LoginEvent {
  switch (event.type) {
    case "auth_url":
      return { event: "auth_url", url: event.url };
    case "device_code":
      return { event: "device_code", user_code: event.userCode, url: event.verificationUri, expires_in: event.expiresInSeconds ?? null };
    default:
      return { event: "progress", message: redactSignIn(event.message) };
  }
}

/** pi-ai puts the stack of the failed request into its message; the reader only needs what went wrong. */
export function withoutStack(message: string): string {
  return message.split(/;\s*stack=|\n\s+at /)[0]!.trim();
}

function toLoginError(error: unknown): LoginError {
  if (error instanceof LoginError) return error;
  if (error instanceof GatewayError) return new LoginError("failed", error.message);
  const message = error instanceof Error ? error.message : String(error);
  const code = (error as NodeJS.ErrnoException | undefined)?.code;
  if (code === "EADDRINUSE" || /port \d+ is in use/i.test(message)) {
    return new LoginError(
      "port_busy",
      "cổng đăng nhập đang bận, có thể do Codex CLI hoặc một lần đăng nhập khác chưa xong: hãy đóng nó rồi thử lại",
    );
  }
  return new LoginError("failed", redactSignIn(withoutStack(message)).slice(0, 500));
}

/** Returns the exit code. The sign-in is cancelled when `input` closes, so it never outlives the app that started it. */
export async function runLogin(
  id: string,
  store: AccountsStore,
  input: NodeJS.ReadableStream,
  emit: (event: LoginEvent) => Promise<void> | void,
): Promise<number> {
  const stop = new AbortController();
  const timer = setTimeout(() => stop.abort(new LoginError("timeout", "quá 10 phút chưa đăng nhập xong")), SIGN_IN_TIMEOUT_MS);
  const lines = createInterface({ input });
  lines.on("close", () => stop.abort(new LoginError("cancelled", "đã hủy đăng nhập")));
  let answer: ((line: string) => void) | undefined;
  lines.on("line", (line) => {
    if (line.trim()) answer?.(line.trim());
  });
  const pastedAddress = (signal: AbortSignal) =>
    new Promise<string>((resolve, reject) => {
      signal.throwIfAborted();
      signal.addEventListener("abort", () => reject(signal.reason), { once: true });
      answer = resolve;
      emit({ event: "paste_allowed" });
    });
  try {
    const account = accountById(id);
    if (!account) {
      if (Object.hasOwn(CLOSED_LOGINS, id)) throw new LoginError("closed", `Twinlex không mở đăng nhập ${id}`);
      throw new LoginError("unknown_account", `không biết tài khoản ${JSON.stringify(id)}: dùng ${ACCOUNTS.map((a) => a.id).join(", ")}`);
    }
    await signIn(account, store, { signal: stop.signal, notify: (event) => emit(toEvent(event)), pastedAddress });
    await emit({ event: "done", account: account.id });
    return 0;
  } catch (error) {
    const { code, message } = toLoginError(stop.signal.aborted ? stop.signal.reason : error);
    await emit({ event: "error", code, message });
    return 1;
  } finally {
    clearTimeout(timer);
    lines.removeAllListeners("close");
    lines.close();
  }
}
