import { describe, expect, it } from "vitest";
import {
  count,
  emptySet,
  equals,
  fromRanges,
  has,
  intersect,
  isEmpty,
  minus,
  normalize,
  parseSpec,
  toSpec,
  union,
  wholeDoc,
} from "./page-set";

describe("parseSpec", () => {
  it("null và chuỗi rỗng là cả tài liệu", () => {
    expect(parseSpec(null, 10)).toEqual([[1, 10]]);
    expect(parseSpec("", 10)).toEqual([[1, 10]]);
    expect(parseSpec("   ", 10)).toEqual([[1, 10]]);
  });
  it("gộp trùng và liền kề, sắp lại thứ tự", () => {
    expect(parseSpec("5-8,1-3,2-4,7", 20)).toEqual([[1, 8]]);
    expect(parseSpec("9,3,1", 20)).toEqual([
      [1, 1],
      [3, 3],
      [9, 9],
    ]);
    expect(parseSpec(" 1 - 3 , 7 ", 20)).toEqual([
      [1, 3],
      [7, 7],
    ]);
  });
  it("khoảng mở", () => {
    expect(parseSpec("5-", 8)).toEqual([[5, 8]]);
    expect(parseSpec("-3", 8)).toEqual([[1, 3]]);
    expect(parseSpec("-3,7-", 8)).toEqual([
      [1, 3],
      [7, 8],
    ]);
  });
  it("cắt số ngoài tài liệu và bỏ khoảng rỗng", () => {
    expect(parseSpec("0-3", 10)).toEqual([[1, 3]]);
    expect(parseSpec("8-99", 10)).toEqual([[8, 10]]);
    expect(parseSpec("20-30", 10)).toEqual([]);
    expect(parseSpec("20,3", 10)).toEqual([[3, 3]]);
    expect(parseSpec("1-99999999999999999999999", 634)).toEqual([[1, 634]]);
    expect(parseSpec("5-2", 10)).toEqual([]);
  });
  it("cú pháp sai thì ném lỗi", () => {
    for (const bad of ["1,,2", "a", "1-2-3", "-", "1;2", ",", "1,"]) expect(() => parseSpec(bad, 10)).toThrow(RangeError);
  });
});

describe("toSpec", () => {
  it("chuỗi chuẩn hóa, null khi phủ cả tài liệu", () => {
    expect(toSpec([[1, 4]], 10)).toBe("1-4");
    expect(
      toSpec(
        [
          [1, 2],
          [5, 5],
          [7, 9],
        ],
        10,
      ),
    ).toBe("1-2,5,7-9");
    expect(toSpec([[1, 10]], 10)).toBeNull();
    expect(toSpec(wholeDoc(10), 10)).toBeNull();
    expect(toSpec(emptySet, 10)).toBe("");
  });
  it("khứ hồi với parseSpec", () => {
    const set = parseSpec("12-20,3,5-6", 100);
    expect(equals(parseSpec(toSpec(set, 100), 100), set)).toBe(true);
  });
});

describe("phép toán tập hợp", () => {
  const a = fromRanges([
    [1, 10],
    [20, 30],
  ]);
  it("union", () => expect(union(a, fromRanges([[11, 19]]))).toEqual([[1, 30]]));
  it("minus", () => {
    expect(minus(a, fromRanges([[5, 22]]))).toEqual([
      [1, 4],
      [23, 30],
    ]);
    expect(minus(a, fromRanges([[1, 100]]))).toEqual([]);
    expect(minus(a, emptySet)).toEqual(a);
    expect(
      minus(
        a,
        fromRanges([
          [3, 4],
          [6, 7],
        ]),
      ),
    ).toEqual([
      [1, 2],
      [5, 5],
      [8, 10],
      [20, 30],
    ]);
  });
  it("intersect, has, count, isEmpty", () => {
    expect(intersect(a, fromRanges([[8, 25]]))).toEqual([
      [8, 10],
      [20, 25],
    ]);
    expect(has(a, 10)).toBe(true);
    expect(has(a, 11)).toBe(false);
    expect(count(a)).toBe(21);
    expect(isEmpty(minus(a, a))).toBe(true);
  });
  it("normalize bỏ khoảng ngược và gộp", () => {
    expect(
      normalize([
        [5, 2],
        [1, 3],
        [4, 6],
      ]),
    ).toEqual([[1, 6]]);
  });
});
