// Compiles src/main.ts into one executable, dist/twinlex-gateway[.exe], and writes THIRD-PARTY-LICENSES.txt beside it.
//   bun scripts/build.ts [--target bun-linux-x64-baseline] [--outfile path]
// Without --target it builds for this machine. The x64 targets for Windows and Linux are the `baseline` ones: they run on CPUs without AVX2.
import path from "node:path";
import { parseArgs } from "node:util";
import { licenseTexts } from "./licenses.ts";
import { signInPage } from "./sign-in-page.ts";

const TARGETS = ["bun-darwin-arm64", "bun-windows-x64-baseline", "bun-linux-x64-baseline", "bun-linux-arm64"] as const;
type Target = (typeof TARGETS)[number];

function hostTarget(): Target {
  const os = process.platform === "win32" ? "windows" : process.platform;
  const target = TARGETS.find((t) => t.startsWith(`bun-${os}-${process.arch}`));
  if (!target) throw new Error(`no gateway target for ${process.platform} ${process.arch}`);
  return target;
}

const { values } = parseArgs({ options: { target: { type: "string" }, outfile: { type: "string" } } });
const target = values.target === undefined ? hostTarget() : TARGETS.find((t) => t === values.target);
if (!target) throw new Error(`unknown target ${values.target}: use ${TARGETS.join(", ")}`);
const root = path.resolve(import.meta.dir, "..");
const name = target.includes("windows") ? "twinlex-gateway.exe" : "twinlex-gateway";
const outfile = path.resolve(values.outfile ?? path.join(root, "dist", name));

const page = signInPage();
const result = await Bun.build({
  entrypoints: [path.join(root, "src", "main.ts")],
  plugins: [page.plugin],
  // Without it Bun runs dynamically imported modules at start too, which doubles the start time.
  splitting: true,
  // Names stay as they are: SDKs compare some of them at run time.
  minify: { whitespace: true, syntax: true, identifiers: false },
  // The working directory belongs to the user: a dotenv file or bunfig.toml lying there must not reach the gateway.
  compile: { target, outfile, autoloadDotenv: false, autoloadBunfig: false },
  metafile: true, // names the bundled files, for the licenses
});
for (const log of result.logs) console.error(String(log));
if (!result.success) process.exit(1);
await page.check(outfile);
await Bun.write(path.join(path.dirname(outfile), "THIRD-PARTY-LICENSES.txt"), licenseTexts(Object.keys(result.metafile?.inputs ?? {})));
console.log(`${outfile} (${(Bun.file(outfile).size / 1e6).toFixed(1)} MB, ${target})`);
