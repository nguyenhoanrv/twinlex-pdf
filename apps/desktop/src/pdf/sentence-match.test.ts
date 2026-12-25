import { describe, expect, it } from "vitest";
import { matchingRange, sentencesOf } from "./sentence-match";

const cut = (text: string) => sentencesOf(text).map(([s, e]) => text.slice(s, e));

const SRC =
  "These effects can be modified in part through strong, positive, and trust-based relationships with stakeholders. Business analysts actively manage relationships with stakeholders who:";
const DST =
  "Có thể giảm nhẹ phần nào các tác động này nhờ những mối quan hệ vững chắc, tích cực và dựa trên lòng tin với stakeholder. BA chủ động quản lý quan hệ với những stakeholder:";

const match = (own: string, other: string, picked: string) => {
  const at = own.indexOf(picked);
  const r = matchingRange(own, other, [at, at + picked.length]);
  return r && other.slice(r[0], r[1]);
};

describe("sentencesOf", () => {
  it("splits English, Vietnamese and Japanese", () => {
    expect(cut(SRC)).toHaveLength(2);
    expect(cut(DST)[1]).toBe("BA chủ động quản lý quan hệ với những stakeholder:");
    expect(cut("これは文です。次の文です。")).toEqual(["これは文です。", "次の文です。"]);
  });

  it("does not split after an abbreviation or inside a number", () => {
    expect(cut("See Fig. 3 for details. Smith et al. [5] report 3.5 points.")).toEqual([
      "See Fig. 3 for details.",
      "Smith et al. [5] report 3.5 points.",
    ]);
  });
});

describe("matchingRange", () => {
  it("gives the matching sentence in both directions", () => {
    expect(match(DST, SRC, "chủ động quản lý quan hệ với những stakeholder:")).toBe(
      "Business analysts actively manage relationships with stakeholders who:",
    );
    expect(match(SRC, DST, "strong, positive")).toBe(cut(DST)[0]);
  });

  it("covers every sentence the selection touches, but not one touched only by its full stop", () => {
    const own = "One a. Two b. Three c.";
    const other = "Một a. Hai b. Ba c.";
    expect(match(own, other, "a. Two")).toBe("Một a. Hai b.");
    expect(match(own, other, ". Two")).toBe("Hai b.");
  });

  it("pairs a Japanese source with its translation", () => {
    expect(match("これは文です。次の文です。", "Đây là câu một. Đây là câu hai.", "次の")).toBe("Đây là câu hai.");
  });

  it("copes with empty text and a range outside the text", () => {
    expect(matchingRange("", "", [0, 0])).toBeNull();
    expect(matchingRange("One. Two.", "Một. Hai.", [50, 60])).toBeNull();
  });

  it("gives the whole paragraph when all of it is selected or the sentence counts differ", () => {
    expect(match(SRC, DST, SRC)).toBeNull();
    expect(match("One. Two.", "Một và hai.", "One")).toBeNull();
    expect(match("Only one", "Chỉ một", "one")).toBeNull();
  });
});
