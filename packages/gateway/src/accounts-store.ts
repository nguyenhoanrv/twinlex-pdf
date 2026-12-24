// Tokens of signed-in accounts, in one JSON file that only the gateway reads and writes.
//
// A refresh token works once: the provider replaces it at every refresh. Two processes that refresh the same account at the same time would
// lose it, so a refresh happens inside `modify`, under a lock that holds between processes, and the new token is on disk before it is released.
import { randomBytes, randomUUID } from "node:crypto";
import { chmod, mkdir, open, readFile, rename, rm } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import type { AuthOperationOptions, Credential, CredentialInfo, CredentialStore } from "@earendil-works/pi-ai";
import lockfile from "proper-lockfile";
import { ACCOUNTS_VAR, type Environment } from "./environment.ts";

/** A lock not renewed for this long belongs to a process that died. */
const LOCK_STALE_MS = 15_000;
/** Longer than the longest refresh pi-ai allows (15 s) and a stale lock together. */
const LOCK_WAIT_MS = 45_000;
const LOCK_POLL_MS = 50;

interface AccountRecord {
  /** Absent once the provider has refused the tokens for good. */
  credential?: Credential;
  /** The provider ended the sign-in; the user has to sign in again. */
  expired?: boolean;
}

interface AccountsFile {
  version: 1;
  /** Stable id of this installation, which some sign-ins ask for. */
  device_id: string;
  accounts: Record<string, AccountRecord>;
  /** Kept after signing out, so that signing in again does not register the app once more. No secrets. */
  registrations?: Record<string, Registration>;
}

/** The client a provider created for this user when they first signed in (Sign in with ChatGPT). */
export interface Registration {
  client_id: string;
  /** The account the client belongs to. */
  sub: string;
  /** Selects the account on the sign-in page; forgotten when signing out. */
  email?: string;
}

/** Thrown by a refresh when the provider refused the token for good; the store then drops the tokens. */
export class SignInExpiredError extends Error {}

export function accountsPath(env: Environment): string {
  const chosen = env[ACCOUNTS_VAR]?.trim();
  if (chosen) return path.resolve(chosen);
  const base = process.platform === "win32" ? env.LOCALAPPDATA : env.XDG_CONFIG_HOME;
  return path.join(base?.trim() || path.join(os.homedir(), ".config"), "twinlex", "accounts.json");
}

function isExpiry(error: unknown): boolean {
  return error instanceof SignInExpiredError || (error instanceof Error && error.cause instanceof SignInExpiredError);
}

function parseFile(text: string, file: string): AccountsFile {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    data = undefined;
  }
  const parsed = data as Partial<AccountsFile> | null | undefined;
  const valid = parsed?.version === 1 && typeof parsed.device_id === "string" && typeof parsed.accounts === "object" && parsed.accounts;
  // The parser's message is not passed on: it can quote the file, and the file holds tokens.
  if (!valid) throw new Error(`file tài khoản ${file} bị hỏng: hãy xóa file này rồi đăng nhập lại`);
  return parsed as AccountsFile;
}

export class AccountsStore implements CredentialStore {
  readonly file: string;
  /** Writes of this process, one after another: the file lock alone would make them poll. */
  private queue: Promise<unknown> = Promise.resolve();

  constructor(file: string) {
    this.file = file;
  }

  async read(providerId: string): Promise<Credential | undefined> {
    return (await this.load())?.accounts[providerId]?.credential;
  }

  async list(): Promise<readonly CredentialInfo[]> {
    const accounts = Object.entries((await this.load())?.accounts ?? {});
    return accounts.flatMap(([providerId, { credential }]) => (credential ? [{ providerId, type: credential.type }] : []));
  }

  async isExpired(providerId: string): Promise<boolean> {
    return (await this.load())?.accounts[providerId]?.expired === true;
  }

  modify(
    providerId: string,
    change: (current: Credential | undefined) => Promise<Credential | undefined>,
    options?: AuthOperationOptions,
  ): Promise<Credential | undefined> {
    return this.locked(options?.signal, async (data) => {
      const current = data.accounts[providerId]?.credential;
      let next: Credential | undefined;
      try {
        next = await change(current);
      } catch (error) {
        if (isExpiry(error)) {
          data.accounts[providerId] = { expired: true };
          await this.save(data);
        }
        throw error;
      }
      if (next === undefined) return current;
      // Saved even if the caller has gone away meanwhile: the old refresh token no longer works.
      data.accounts[providerId] = { credential: next };
      await this.save(data);
      return next;
    });
  }

  async delete(providerId: string, options?: AuthOperationOptions): Promise<void> {
    await this.take(providerId, options);
  }

  /** Removes an account and returns the credential it had, so the caller can end the session at the provider. */
  take(providerId: string, options?: AuthOperationOptions): Promise<Credential | undefined> {
    return this.locked(options?.signal, async (data) => {
      const account = data.accounts[providerId];
      const registration = data.registrations?.[providerId];
      if (!account && !registration?.email) return undefined;
      delete data.accounts[providerId];
      delete registration?.email;
      await this.save(data);
      return account?.credential;
    });
  }

  async registration(providerId: string): Promise<Registration | undefined> {
    return (await this.load())?.registrations?.[providerId];
  }

  /** `undefined` forgets the registration. */
  saveRegistration(providerId: string, registration: Registration | undefined): Promise<void> {
    return this.locked(undefined, async (data) => {
      const { [providerId]: _, ...others } = data.registrations ?? {};
      data.registrations = registration ? { ...others, [providerId]: registration } : others;
      await this.save(data);
    });
  }

  /** The id of this installation, created on first use. */
  deviceId(): Promise<string> {
    return this.locked(undefined, async (data) => {
      await this.save(data);
      return data.device_id;
    });
  }

  private async load(): Promise<AccountsFile | undefined> {
    let text: string;
    try {
      text = await readFile(this.file, "utf8");
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code === "ENOENT") return undefined;
      throw error;
    }
    return parseFile(text, this.file);
  }

  /** Runs `work` with the file's content while no other call and no other process can change it. `signal` only ends the waiting. */
  private locked<T>(signal: AbortSignal | undefined, work: (data: AccountsFile) => Promise<T>): Promise<T> {
    const run = this.queue.then(async () => {
      signal?.throwIfAborted();
      await mkdir(path.dirname(this.file), { recursive: true, mode: 0o700 });
      const release = await this.lock(signal);
      try {
        return await work((await this.load()) ?? { version: 1, device_id: randomUUID(), accounts: {} });
      } finally {
        // Fails only when the lock was already lost (a machine that slept); there is nothing left to release then.
        await release().catch(() => {});
      }
    });
    this.queue = run.catch(() => {});
    return run;
  }

  private async lock(signal: AbortSignal | undefined): Promise<() => Promise<void>> {
    const deadline = Date.now() + LOCK_WAIT_MS;
    for (;;) {
      signal?.throwIfAborted();
      try {
        // realpath: the file may not exist yet. onCompromised throws by default, outside of any try block; finishing the write is better
        // than losing a refreshed token.
        return await lockfile.lock(this.file, { realpath: false, stale: LOCK_STALE_MS, onCompromised: () => {} });
      } catch (error) {
        if ((error as NodeJS.ErrnoException).code !== "ELOCKED" || Date.now() > deadline) throw error;
      }
      await sleep(LOCK_POLL_MS + Math.random() * LOCK_POLL_MS);
    }
  }

  /** Replaces the file in one step, so a reader or a crash never sees half of it. */
  private async save(data: AccountsFile): Promise<void> {
    const temporary = `${this.file}.${randomBytes(6).toString("hex")}.tmp`;
    try {
      const handle = await open(temporary, "wx", 0o600);
      try {
        await handle.writeFile(`${JSON.stringify(data, null, 2)}\n`);
        await handle.sync();
      } finally {
        await handle.close();
      }
      await chmod(temporary, 0o600);
      await this.replace(temporary);
    } catch (error) {
      await rm(temporary, { force: true });
      throw error;
    }
  }

  private async replace(temporary: string): Promise<void> {
    for (let attempt = 1; ; attempt++) {
      try {
        return await rename(temporary, this.file);
      } catch (error) {
        // Windows refuses while another process has the file open for reading, which lasts a moment.
        const busy = process.platform === "win32" && ["EPERM", "EACCES", "EBUSY"].includes((error as NodeJS.ErrnoException).code ?? "");
        if (!busy || attempt === 20) throw error;
        await sleep(LOCK_POLL_MS);
      }
    }
  }
}
