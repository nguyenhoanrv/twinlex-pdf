import { describe, expect, it } from "vitest";
import { ACCOUNTS, PROVIDERS } from "../../../../packages/gateway/src/providers";
import { accountNameOf, PLANS, planOf, planText } from "./plans";

describe("gói đang có", () => {
  it("có tên cho đúng các gói trong bảng của cổng model; gói dùng key riêng có chỗ lấy key", () => {
    const keyed = PROVIDERS.filter((p) => p.billing === "plan").map((p) => p.prefix);
    const accounts = ACCOUNTS.filter((a) => a.billing === "plan").map((a) => a.id);
    expect(Object.keys(PLANS).sort()).toEqual([...keyed, ...accounts].sort());
    for (const prefix of keyed) expect(PLANS[prefix].keyUrl).toMatch(/^https:\/\//);
  });

  it("nhận gói theo tiền tố của model", () => {
    expect(planOf("claude/claude-sonnet-5")?.name).toBe("Claude");
    expect(planText("zai/glm-5")).toBe("gói GLM Coding Plan");
    for (const model of ["anthropic/claude-x", "openrouter-account/a/b", "claude", "toString/x", "", null, undefined])
      expect(planOf(model)).toBeNull();
    expect(planText("moi/x")).toBe("gói đang có");
  });

  it("phân biệt model gọi bằng tài khoản với model gọi bằng key, đúng như bảng của cổng model", () => {
    for (const a of ACCOUNTS) expect(accountNameOf(`${a.id}/x`)).toBe(a.label);
    for (const p of PROVIDERS) expect(accountNameOf(`${p.prefix}/x`)).toBeNull();
    expect(accountNameOf(null)).toBeNull();
  });
});
