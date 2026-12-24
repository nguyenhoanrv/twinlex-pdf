import { describe, expect, it, vi } from "vitest";

// No Tauri in vitest: the store plugin is only called when loading or saving, and the pure functions here never touch it.
vi.mock("@tauri-apps/plugin-store", () => ({ load: vi.fn() }));

import type { ProviderInfo } from "@twinlex/contracts/model-catalog";
import { shortcutFor } from "../shell/shortcuts";
import type { EnvCheck } from "../translate/client";
import {
  isAppMode,
  isLegacyEnvFile,
  managedEnvFile,
  modelArg,
  modelError,
  normalizePath,
  sanitizeSettings,
  settingsNotices,
  translateBlocker,
} from "./settings";
import { initialState, reducer } from "./store";

const okCheck: EnvCheck = {
  status: "ok",
  message: null,
  model: "openrouter/deepseek/deepseek-chat",
  fileModel: null,
  reviewModel: null,
  glossaryModel: null,
  customApiBase: false,
  missing: [],
  keyVarsPresent: [],
  unverified: [],
};
const MANAGED = "/Users/a/Library/Application Support/vn.twinlex/secrets/model.env";
const configured = { envFile: MANAGED, model: "openrouter/deepseek/deepseek-chat", provider: "openrouter", apiBase: null };
const ctx = { managedPath: MANAGED };

describe("model", () => {
  it("is null when empty", () => {
    expect(modelArg("")).toBeNull();
    expect(modelArg("   ")).toBeNull();
    expect(modelArg("  anthropic/claude-sonnet-4-5 ")).toBe("anthropic/claude-sonnet-4-5");
  });

  it("accepts LiteLLM names and rejects spaces, flags and overlong text", () => {
    for (const m of ["", "openrouter/deepseek/deepseek-chat", "openai/gpt-4o", "ollama/llama3:8b", "bedrock/anthropic.claude-v2"])
      expect(modelError(m)).toBeNull();
    for (const m of ["open router/x", "--api-base", "-x", "a;b", "a".repeat(201)]) expect(modelError(m)).toContain("không hợp lệ");
  });
});

describe("settings notices", () => {
  it("blocks translating until the model is configured in the app, even before the check arrives", () => {
    expect(settingsNotices({ envFile: null, model: "" }, null, ctx)).toEqual([
      { level: "error", text: expect.stringContaining("Chưa cấu hình model") },
    ]);
    expect(translateBlocker({ envFile: null, model: "" }, null, ctx)).toContain("Cmd+,");
  });

  it("treats a user's own env file from an older version as not configured, whatever its check says", () => {
    const legacy = { ...configured, envFile: "/Users/a/khóa.settings" };
    for (const check of [okCheck, { ...okCheck, keyVarsPresent: ["OPENROUTER_API_KEY"] }, null]) {
      expect(translateBlocker(legacy, check, ctx)).toContain("không dùng file .env bạn chọn trước đây nữa");
    }
    expect(managedEnvFile(legacy.envFile, MANAGED)).toBeNull();
    expect(managedEnvFile(MANAGED, MANAGED)).toBe(MANAGED);
    expect(managedEnvFile(MANAGED, null)).toBeNull();
    expect(isLegacyEnvFile(legacy.envFile, MANAGED)).toBe(true);
    expect(isLegacyEnvFile(null, MANAGED)).toBe(false);
    expect(isLegacyEnvFile(MANAGED, MANAGED)).toBe(false);
  });

  it("cannot be configured when Rust gave no location for the managed file", () => {
    expect(translateBlocker(configured, okCheck, { managedPath: null })).toContain("chưa tìm được chỗ lưu");
  });

  it("reports a missing key from the Rust check", () => {
    const check: EnvCheck = {
      ...okCheck,
      status: "missing_key",
      message: "thiếu key",
      missing: [{ model: "anthropic/x", keyVar: "ANTHROPIC_API_KEY" }],
    };
    expect(translateBlocker(configured, check, ctx)).toContain("ANTHROPIC_API_KEY");
  });

  it("lets a saved configuration through and only warns about an unknown provider", () => {
    expect(settingsNotices(configured, okCheck, ctx)).toEqual([]);
    expect(translateBlocker(configured, okCheck, ctx)).toBeNull();
    const unknown = { ...okCheck, unverified: ["bedrock/x"] };
    expect(settingsNotices(configured, unknown, ctx)).toEqual([{ level: "warning", text: expect.stringContaining("bedrock/x") }]);
    expect(translateBlocker(configured, unknown, ctx)).toBeNull();
  });

  it("puts a model syntax error first", () => {
    expect(translateBlocker({ ...configured, model: "a b" }, okCheck, ctx)).toContain("không hợp lệ");
  });

  it("waits for the check once configured", () => {
    expect(translateBlocker(configured, null, ctx)).toBeNull();
  });
});

describe("saved settings", () => {
  it("keeps known keys of the right type and drops the rest", () => {
    expect(
      sanitizeSettings({ envFile: "/e", model: "openai/x", noReview: true, pages: "1-2", corePath: null, ignoreCache: "yes", other: 1 }),
    ).toEqual({ envFile: "/e", model: "openai/x", noReview: true, pages: "1-2" });
    expect(sanitizeSettings({ model: 42, envFile: false })).toEqual({});
  });

  it("keeps a valid theme and falls back to system for anything else", () => {
    for (const theme of ["system", "light", "dark"] as const) expect(sanitizeSettings({ theme })).toEqual({ theme });
    expect(initialState.settings.theme).toBe("system");
    for (const theme of ["blue", "Dark", 1, true, ""]) {
      expect(sanitizeSettings({ theme })).toEqual({});
      expect(reducer(initialState, { type: "settings_loaded", settings: sanitizeSettings({ theme }) }).settings.theme).toBe("system");
    }
  });

  it("defaults the model to empty and stores env checks", () => {
    expect(initialState.settings.model).toBe("");
    expect(initialState.envCheck).toBeNull();
    const s = reducer(initialState, { type: "settings_loaded", settings: { model: "openai/x" } });
    expect(s.settings).toMatchObject({ model: "openai/x", envFile: null, noReview: false });
    expect(reducer(s, { type: "env_checked", check: okCheck }).envCheck).toBe(okCheck);
  });
});

describe("shortcut", () => {
  it("opens Settings with Cmd+,", () => {
    expect(shortcutFor({ key: ",", metaKey: true, ctrlKey: false, shiftKey: false, altKey: false })).toBe("settings");
    expect(shortcutFor({ key: ",", metaKey: false, ctrlKey: false, shiftKey: false, altKey: false })).toBeNull();
    expect(shortcutFor({ key: ",", metaKey: true, ctrlKey: false, shiftKey: false, altKey: true })).toBeNull();
  });
});

describe("the app's own model configuration", () => {
  const managedPath = "/Users/a/Library/Application Support/vn.twinlex/secrets/model.env";
  const anthropic: ProviderInfo = {
    id: "anthropic",
    label: "Anthropic",
    prefix: "anthropic",
    key_var: "ANTHROPIC_API_KEY",
    requires_key: true,
    needs_base_url: false,
    default_model: "anthropic/claude-haiku-4-5",
    models_base: null,
    live_only: false,
  };
  const other: ProviderInfo = {
    ...anthropic,
    id: "other",
    label: "Khác",
    prefix: "openai",
    key_var: "TWINLEX_CUSTOM_API_KEY",
    requires_key: false,
    needs_base_url: true,
    default_model: null,
  };
  const context = { managedPath, providers: [anthropic, other] };
  const app = { envFile: managedPath, model: "anthropic/claude-haiku-4-5", provider: "anthropic", apiBase: null };
  const withKey: EnvCheck = { ...okCheck, keyVarsPresent: ["ANTHROPIC_API_KEY"] };

  it("is the mode when the env file is the managed file, compared as paths", () => {
    expect(isAppMode(managedPath, managedPath)).toBe(true);
    expect(isAppMode(`${managedPath}/`, managedPath.replace("/secrets/", "//secrets/"))).toBe(true);
    expect(isAppMode("C:\\Users\\A\\AppData\\secrets\\model.env", "c:/users/a/appdata/secrets/model.env")).toBe(true);
    expect(isAppMode("/Users/a/keys.env", managedPath)).toBe(false);
    expect(isAppMode(null, managedPath)).toBe(false);
    expect(isAppMode(managedPath, null)).toBe(false);
    expect(normalizePath("/")).toBe("/");
  });

  it("asks for a provider, then a model", () => {
    expect(translateBlocker({ ...app, provider: null }, withKey, context)).toContain("Chưa chọn nhà cung cấp");
    expect(translateBlocker({ ...app, model: "  " }, withKey, context)).toContain("Chưa chọn model dịch");
    expect(translateBlocker({ ...app, model: "a b" }, withKey, context)).toContain("không hợp lệ");
  });

  it("reports a missing key by the provider's key variable from the catalog", () => {
    expect(settingsNotices(app, okCheck, context)).toEqual([{ level: "error", text: "Chưa lưu key ANTHROPIC_API_KEY cho Anthropic." }]);
    expect(settingsNotices(app, withKey, context)).toEqual([]);
    expect(translateBlocker(app, withKey, context)).toBeNull();
  });

  it("falls back to Rust's key check when the catalog is not loaded", () => {
    const missing: EnvCheck = {
      ...okCheck,
      status: "missing_key",
      message: "File cấu hình thiếu key (DIEN-KEY)",
      missing: [{ model: app.model, keyVar: "ANTHROPIC_API_KEY" }],
    };
    expect(translateBlocker(app, missing, { managedPath })).toContain(
      "Chưa lưu key ANTHROPIC_API_KEY cho model anthropic/claude-haiku-4-5",
    );
    expect(translateBlocker(app, withKey, { managedPath })).toBeNull();
  });

  it("needs a base URL for a self-chosen endpoint, but no key", () => {
    const custom = { ...app, provider: "other", model: "openai/llama3.2", apiBase: null };
    expect(translateBlocker(custom, okCheck, context)).toContain("Chưa nhập base URL cho Khác");
    expect(translateBlocker({ ...custom, apiBase: "http://localhost:11434/v1" }, okCheck, context)).toBeNull();
  });

  it("says the managed file is missing in its own words, not the env file's", () => {
    const gone: EnvCheck = { ...okCheck, status: "not_found", message: `File cấu hình ${managedPath} không còn tồn tại. Hãy chọn lại.` };
    const text = translateBlocker(app, gone, context) ?? "";
    expect(text).toContain("chưa được lưu");
    expect(text).not.toContain("Hãy chọn lại");
  });

  it("keeps provider and base URL in settings.json, never anything else", () => {
    expect(sanitizeSettings({ provider: "other", apiBase: "http://localhost:11434/v1", key: "sk-secret-value" })).toEqual({
      provider: "other",
      apiBase: "http://localhost:11434/v1",
    });
    expect(sanitizeSettings({ provider: 3, apiBase: true })).toEqual({});
    expect(initialState.settings).toMatchObject({ provider: null, apiBase: null });
    expect(initialState.modelConfig).toBeNull();
    expect(reducer(initialState, { type: "model_config_loaded", config: { path: managedPath, exists: true } }).modelConfig).toEqual({
      path: managedPath,
      exists: true,
    });
  });
});
