import { describe, expect, it } from "vitest";
import { emptySet, fromRanges } from "../pdf/page-set";
import { readPageInput, SYNTAX_HINT } from "./page-input";

describe("readPageInput", () => {
  it("đọc số trang, khoảng trang, khoảng trắng và gạch nối dài; để trống là không chọn trang nào", () => {
    expect(readPageInput("1-3, 7", 26)).toEqual({
      set: fromRanges([
        [1, 3],
        [7, 7],
      ]),
      error: null,
    });
    expect(readPageInput(" 5 – 9 ,", 26)).toEqual({ set: fromRanges([[5, 9]]), error: null });
    expect(readPageInput("3,1-2", 26)).toEqual({ set: fromRanges([[1, 3]]), error: null });
    expect(readPageInput("   ", 26)).toEqual({ set: emptySet, error: null });
  });

  it("sai thì nói lý do và cách sửa", () => {
    expect(readPageInput("40", 26).error).toBe("Trang 40 vượt quá 26 trang của tài liệu.");
    expect(readPageInput("20-40", 26).error).toBe("Trang 40 vượt quá 26 trang của tài liệu.");
    expect(readPageInput("9-3", 26).error).toBe("Khoảng 9-3 bị ngược. Viết số nhỏ trước, ví dụ 3-9.");
    expect(readPageInput("0-2", 26).error).toBe("Số trang bắt đầu từ 1.");
    expect(readPageInput("1;3", 26).error).toBe(`“1;3” không phải số trang. ${SYNTAX_HINT}`);
    expect(readPageInput("1,,3", 26).error).toBe(`“,” không phải số trang. ${SYNTAX_HINT}`);
    expect(readPageInput("5-", 26).error).toContain(SYNTAX_HINT);
    expect(readPageInput("abc", 26).set).toEqual(emptySet);
  });
});
