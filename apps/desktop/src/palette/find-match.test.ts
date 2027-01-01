import { describe, expect, it } from "vitest";
import { findMatch } from "./find-match";
import cases from "../../../../packages/contracts/fixtures/fold-cases.json";

describe("so khớp của bảng lệnh", () => {
  it.each(cases)("$text / $query", ({ text, query, hit }) => {
    const at = findMatch(text, query);
    expect(at ? text.slice(...at) : null).toBe(hit);
  });

  it("chữ tách dấu vẫn khớp", () => {
    const text = "Định tuyến".normalize("NFD");
    const at = findMatch(text, "định");
    expect(at && text.slice(...at).normalize("NFC")).toBe("Định");
  });
});
