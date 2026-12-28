import { describe, expect, it } from "vitest";
import { describeProblem, downloadSize, isMissingTarget, percentOf, splitNotes } from "./update-text";

describe("chữ của luồng cập nhật", () => {
  it("nói rõ nguyên nhân thường gặp và giữ lỗi gốc", () => {
    expect(describeProblem(new Error("error sending request for url (https://x)")).message).toContain("mạng");
    expect(describeProblem("The signature verification failed").message).toContain("chữ ký");
    expect(describeProblem("Permission denied (os error 13)").message).toContain("quyền ghi");
    expect(describeProblem("No space left on device (os error 28)").message).toContain("chỗ trống");
    for (const deb of ["Failed to install package", "Authentication failed or was cancelled"]) {
      expect(describeProblem(deb).message).toContain("gói .deb");
    }
    expect(describeProblem("lạ")).toEqual({ message: expect.stringContaining("ngoài dự kiến"), detail: "lạ" });
  });

  it("nhận ra manifest thiếu gói", () => {
    expect(isMissingTarget("the platform `linux-x86_64` was not found in the response `platforms` object")).toBe(true);
    expect(isMissingTarget("timeout")).toBe(false);
  });

  it("tách phần nổi bật khỏi phần chi tiết", () => {
    expect(splitNotes("- a\n- b\n\n### Chi tiết\n\n- c")).toEqual({ short: "- a\n- b", more: "- c" });
    expect(splitNotes("- a\r\n\r\n### Chi tiết\r\n- c")).toEqual({ short: "- a", more: "- c" });
    expect(splitNotes("- a")).toEqual({ short: "- a", more: null });
    expect(splitNotes("### Chi tiết\n- c")).toEqual({ short: "- c", more: null });
  });

  it("dung lượng theo hệ điều hành, null khi bản phát hành không ghi", () => {
    const raw = { platforms: { "darwin-aarch64": { size: 10 }, "windows-x86_64": { size: 20 }, "linux-x86_64-appimage": {} } };
    expect(downloadSize(raw, "MacIntel")).toBe(10);
    expect(downloadSize(raw, "Win32")).toBe(20);
    expect(downloadSize(raw, "Linux x86_64")).toBeNull();
    expect(downloadSize(undefined, "Win32")).toBeNull();
  });

  it("phần trăm không vượt 100", () => {
    expect(percentOf(50, 200)).toBe(25);
    expect(percentOf(300, 200)).toBe(100);
    expect(percentOf(5, null)).toBeNull();
  });
});
