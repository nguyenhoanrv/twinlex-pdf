// Puts src/oauth-page.ts in the place of pi-ai's page for the end of a sign-in, which has Pi's logo written into it.
import path from "node:path";
import * as original from "@earendil-works/pi-ai/utils/oauth-page";
import type * as replacement from "../src/oauth-page.ts";

const REPLACEMENT = path.resolve(import.meta.dir, "..", "src", "oauth-page.ts");
const ORIGINAL = /[\\/]@earendil-works[\\/]pi-ai[\\/]dist[\\/]utils[\\/]oauth-page\.js$/;
/** Part of the drawing of Pi's logo. */
const PI_LOGO = "M165.29 165.29H517.36";

// The type check fails here when pi-ai adds an export or changes a signature. The style's type is its very text, so it is left out.
type Functions<T> = Omit<T, "OAUTH_PAGE_STYLE">;
({}) as typeof replacement satisfies Functions<typeof original>;

/** `check` throws unless the replacement took place and nothing else brought Pi's logo in. */
export function signInPage(): { plugin: Bun.BunPlugin; check(executable: string): Promise<void> } {
  let replaced = false;
  return {
    plugin: {
      name: "twinlex-sign-in-page",
      setup(build) {
        build.onLoad({ filter: /\.png$/ }, async ({ path: file }) => {
          const data = Buffer.from(await Bun.file(file).arrayBuffer()).toString("base64");
          return { contents: `export default "data:image/png;base64,${data}";`, loader: "js" };
        });
        build.onLoad({ filter: ORIGINAL }, () => {
          replaced = true;
          return { contents: `export * from ${JSON.stringify(REPLACEMENT)};`, loader: "js" };
        });
      },
    },
    async check(executable) {
      const names = Object.keys(original).sort().join(", ");
      const own = new Bun.Transpiler({ loader: "ts" }).scan(await Bun.file(REPLACEMENT).text()).exports;
      const problem = !replaced
        ? "pi-ai no longer loads utils/oauth-page"
        : own.sort().join(", ") !== names
          ? `pi-ai's page now exports ${names}`
          : Buffer.from(await Bun.file(executable).arrayBuffer()).includes(PI_LOGO)
            ? "Pi's logo is still in the executable"
            : undefined;
      if (problem)
        throw new Error(`the sign-in page would not be Twinlex's: ${problem}. Update src/oauth-page.ts and scripts/sign-in-page.ts.`);
    },
  };
}
