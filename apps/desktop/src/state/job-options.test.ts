import { describe, expect, it, vi } from "vitest";
import { jobOptionsOf } from "./controller";
import type { Settings } from "./store";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));

const settings: Settings = {
  envFile: null,
  model: "",
  corePath: null,
  pages: "",
  noReview: false,
  notify: true,
  ignoreCache: false,
  theme: "system",
  provider: null,
  apiBase: null,
};

describe("jobOptionsOf: ngôn ngữ nguồn", () => {
  it("chọn tay đi cùng job; auto hay không chọn thì không có khóa (lõi tự nhận)", () => {
    expect(jobOptionsOf(settings, { review: true, fresh: false, sourceLang: "ja" })).toMatchObject({ sourceLang: "ja", noReview: false });
    expect(jobOptionsOf(settings, { review: true, fresh: false, sourceLang: "en" }).sourceLang).toBe("en");
    expect("sourceLang" in jobOptionsOf(settings, { review: true, fresh: false, sourceLang: "auto" })).toBe(false);
    expect("sourceLang" in jobOptionsOf(settings, { review: true, fresh: false })).toBe(false);
    expect("sourceLang" in jobOptionsOf(settings)).toBe(false);
  });
});
