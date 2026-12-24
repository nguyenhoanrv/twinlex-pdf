// The license texts written beside the executable (`npm test` builds both first).
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import path from "node:path";
import { EXECUTABLE } from "./support/gateway.ts";

test("the licenses beside the executable hold the full LGPL texts and name what is inside", () => {
  const text = readFileSync(path.join(path.dirname(EXECUTABLE), "THIRD-PARTY-LICENSES.txt"), "utf8");
  for (const title of ["GNU LIBRARY GENERAL PUBLIC LICENSE\n\t\t       Version 2, June 1991", "GNU LESSER GENERAL PUBLIC LICENSE"]) {
    const start = text.indexOf(title);
    expect(start).toBeGreaterThan(0);
    // From the title to the last line of the license's appendix, with the section on static linking in between.
    const license = text.slice(start, text.indexOf("That's all there is to it!", start));
    expect(license).toContain("END OF TERMS AND CONDITIONS");
    expect(license).toContain("relink");
    expect(license.length).toBeGreaterThan(20_000);
    expect(license.length).toBeLessThan(30_000);
  }
  for (const name of ["Bun 1.", "JavaScriptCore", "tinycc", "@earendil-works/pi-ai"]) expect(text).toContain(name);
});
