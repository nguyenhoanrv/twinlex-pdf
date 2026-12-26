import { load, type Store } from "@tauri-apps/plugin-store";
import type { ProviderInfo } from "@twinlex/contracts/model-catalog";
import { z } from "zod";
import type { EnvCheck } from "../translate/client";
import type { Settings } from "./store";

let storePromise: Promise<Store> | null = null;
const store = () => (storePromise ??= load("settings.json", { defaults: {}, autoSave: true }));

/** Type of each key in settings.json (reused as the resolver of the Settings form: `settingsSchema.pick(...)`). */
export const settingsSchema = z.object({
  envFile: z.string().nullable(),
  model: z.string(),
  corePath: z.string().nullable(),
  pages: z.string(),
  noReview: z.boolean(),
  notify: z.boolean(),
  ignoreCache: z.boolean(),
  theme: z.enum(["system", "light", "dark"]),
  provider: z.string().nullable(),
  apiBase: z.string().nullable(),
}) satisfies z.ZodType<Settings>;

/** Keep known keys that have the right type (the file may be edited by hand); drop the rest. Never throws. */
export function sanitizeSettings(raw: Record<string, unknown>): Partial<Settings> {
  const out: Record<string, unknown> = {};
  for (const key of settingsSchema.keyof().options) {
    const value = raw[key];
    if (value === undefined || value === null) continue;
    const parsed = settingsSchema.shape[key].safeParse(value);
    if (parsed.success) out[key] = parsed.data;
  }
  // Models of the self-chosen server were saved as `openai/<name>` before the catalog gave that server its own prefix.
  if (out.provider === "other" && typeof out.model === "string") out.model = out.model.replace(/^openai\//, "other/");
  return out as Partial<Settings>;
}

export async function loadSettings(): Promise<Partial<Settings>> {
  try {
    const s = await store();
    const raw: Record<string, unknown> = {};
    for (const key of settingsSchema.keyof().options) raw[key] = await s.get(key);
    return sanitizeSettings(raw);
  } catch (error) {
    console.warn("Không đọc được settings.json, dùng giá trị mặc định:", error);
    return {};
  }
}

export async function saveSettings(settings: Partial<Settings>): Promise<void> {
  try {
    const s = await store();
    for (const [key, value] of Object.entries(settings)) await s.set(key, value);
  } catch (error) {
    console.warn("Không ghi được settings.json:", error);
  }
}

/** Same rules as Rust's `normalize_model`: `<prefix>/<name>`, no whitespace, not starting with `-`. */
const MODEL_RE = /^[A-Za-z0-9._:/@+][A-Za-z0-9._:/@+-]*$/;
const MAX_MODEL_LEN = 200;

/** Model sent to the core: whitespace trimmed, or null when left empty. */
export function modelArg(model: string): string | null {
  const m = model.trim();
  return m ? m : null;
}

/** Syntax error of the model field, or null if valid or left empty. */
export function modelError(model: string): string | null {
  const m = model.trim();
  if (!m || (m.length <= MAX_MODEL_LEN && MODEL_RE.test(m))) return null;
  return `Tên model "${m}" không hợp lệ. Viết theo dạng nhà-cung-cấp/tên-model, ví dụ openrouter/deepseek/deepseek-chat.`;
}

export interface SettingsNotice {
  level: "error" | "warning";
  text: string;
}

/** The fields the notices read. */
export type NoticeSettings = Pick<Settings, "envFile" | "model"> & Partial<Pick<Settings, "provider" | "apiBase">>;

/**
 * `managedPath` is the managed model file (`model_config_path`), the only env file the app uses; `providers` is the core's provider table
 * when it has been loaded (it names what each provider needs).
 */
export interface ModelContext {
  managedPath: string | null;
  providers?: readonly ProviderInfo[] | null;
}

/** A path compared as the operating system would: `\` and `/` alike, no repeated or trailing separator, Windows drive paths case-insensitive. */
export function normalizePath(path: string): string {
  let p = path
    .trim()
    .replace(/\\/g, "/")
    .replace(/\/{2,}/g, "/");
  if (p.length > 1) p = p.replace(/\/+$/, "");
  return /^[A-Za-z]:(\/|$)/.test(p) ? p.toLowerCase() : p;
}

/** The saved env file is the managed file (the model is configured in the app). */
export function isAppMode(envFile: string | null | undefined, managedPath: string | null | undefined): boolean {
  return !!envFile && !!managedPath && normalizePath(envFile) === normalizePath(managedPath);
}

/**
 * The env file handed to the core and to Rust: the managed file, or null. A path from before the app kept keys itself (a user's `.env`) is never
 * passed on, read or migrated.
 */
export function managedEnvFile(envFile: string | null, managedPath: string | null | undefined): string | null {
  return isAppMode(envFile, managedPath) ? envFile : null;
}

/** `envFile` still names a user's own env file chosen in an older version of the app. */
export function isLegacyEnvFile(envFile: string | null, managedPath: string | null | undefined): boolean {
  return !!envFile && !isAppMode(envFile, managedPath);
}

export const LEGACY_ENV_NOTICE =
  "Ứng dụng giờ tự giữ key và không dùng file .env bạn chọn trước đây nữa (file đó không bị đọc hay thay đổi). Hãy nhập key một lần.";

/** What the provider still needs, in the words of its input boxes, or null when one of its sets of variables is among `present` (`config.missing_key` in the core). */
export function missingVars(provider: ProviderInfo, present: readonly string[]): string | null {
  const sets = provider.required_sets;
  if (!sets.length || sets.some((set) => set.every((name) => present.includes(name)))) return null;
  const label = (name: string) => provider.fields.find((f) => f.name === name)?.label ?? name;
  return sets.map((set) => set.map(label).join(" và ")).join("; hoặc ");
}

/** Messages shown in Settings: errors block translation, warnings do not. */
export function settingsNotices(settings: NoticeSettings, check: EnvCheck | null, context: ModelContext): SettingsNotice[] {
  if (!context.managedPath) return [{ level: "error", text: "Ứng dụng chưa tìm được chỗ lưu cài đặt AI trên máy này." }];
  if (!isAppMode(settings.envFile, context.managedPath)) {
    return [
      {
        level: "error",
        text: settings.envFile
          ? LEGACY_ENV_NOTICE
          : "Chưa chọn AI để dịch: hãy chọn nhà cung cấp và model, rồi đăng nhập hoặc nhập API key.",
      },
    ];
  }
  const syntax = modelError(settings.model);
  if (syntax) return [{ level: "error", text: syntax }];
  if (!settings.provider) return [{ level: "error", text: "Chưa chọn nhà cung cấp AI." }];
  if (!modelArg(settings.model)) return [{ level: "error", text: "Chưa chọn model dịch." }];
  const provider = context.providers?.find((p) => p.id === settings.provider) ?? null;
  if (provider?.needs_base_url && !settings.apiBase?.trim())
    return [{ level: "error", text: `Chưa nhập địa chỉ máy chủ cho ${provider.label}.` }];
  if (!check) return [];
  if (check.status === "no_file" || check.status === "not_found") {
    if (provider?.auth === "account") return [{ level: "error", text: "Cài đặt AI chưa được lưu. Bấm Lưu để lưu lại." }];
    return [{ level: "error", text: "Cài đặt AI chưa được lưu hoặc đã bị xóa. Nhập lại API key rồi bấm Lưu." }];
  }
  if (check.status === "unreadable" || check.status === "invalid_model")
    return [{ level: "error", text: check.message ?? "Cài đặt AI chưa dùng được." }];
  const needed = provider && missingVars(provider, check.keyVarsPresent);
  if (needed)
    return [
      {
        level: "error",
        text:
          provider.fields.length === 1
            ? `Chưa nhập API key cho ${provider.label}.`
            : `Chưa nhập đủ thông tin cho ${provider.label}: cần ${needed}.`,
      },
    ];
  if (check.status === "missing_key") {
    const models = [...new Set(check.missing.map((m) => m.model))];
    return [{ level: "error", text: `Chưa nhập API key cho model ${models.join(", ")}.` }];
  }
  if (check.status === "signed_out")
    return check.signedOut.map(({ label, expired }) => ({
      level: "error" as const,
      text: expired ? `Phiên đăng nhập ${label} đã hết hạn, hãy đăng nhập lại.` : `Chưa đăng nhập ${label}.`,
    }));
  return check.unverified.map((model) => ({
    level: "warning" as const,
    text: `Chưa kiểm tra được API key hay tài khoản cho model ${model}. Ứng dụng sẽ kiểm tra khi dịch.`,
  }));
}

/** Why translation cannot start, or null if it can. */
export function translateBlocker(settings: NoticeSettings, check: EnvCheck | null, context: ModelContext): string | null {
  const error = settingsNotices(settings, check, context).find((n) => n.level === "error");
  return error ? `${error.text} Mở Cài đặt (Cmd+,) để sửa.` : null;
}
