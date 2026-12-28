import { describe, expect, it } from "vitest";
import shared from "../../../../packages/contracts/fixtures/term-match-cases.json";
import { contains, occurrence, searchable } from "./term-match";

describe("khớp thuật ngữ: bộ ca dùng chung với lõi (packages/core/tests/test_term_match.py)", () => {
  it.each(shared.cases)("$name", ({ term, text, expected }) => {
    expect(occurrence(term, searchable(text))).toBe(expected);
    expect(contains(text, [term])).toBe(expected !== null);
  });

  it("không có thuật ngữ nào thì không khớp", () => {
    expect(contains("any text", [])).toBe(false);
  });
});
