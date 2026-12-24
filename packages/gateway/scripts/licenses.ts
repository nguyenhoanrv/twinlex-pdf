// The license texts that ship beside the executable: Bun's own notice, the LGPL texts of the libraries linked into Bun, and one entry for
// every npm package that ended up in the bundle.
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";

// Copied from the projects' repositories, because their npm packages carry no text: update them together with .bun-version and pi-ai.
const COPIES = path.resolve(import.meta.dir, "..", "THIRD-PARTY-LICENSES");
const COPIED: Record<string, string> = {
  "@earendil-works/pi-ai": "pi.txt",
  "@earendil-works/pi-schema": "pi.txt",
  "@earendil-works/pi-telemetry": "pi.txt",
};
/** Bun's notice names these LGPL libraries without the text, which has to come with every copy of them: [what it covers, file]. */
const LGPL: readonly (readonly [string, string])[] = [
  ["JavaScriptCore and WebKit, linked into Bun: GNU Library General Public License, version 2", "lgpl-2.txt"],
  ["tinycc, linked into Bun, and parts of WebKit: GNU Lesser General Public License, version 2.1", "lgpl-2.1.txt"],
];
/** Packages without a text of their own whose repository gives its other packages the same one: [name, package to take it from]. */
const SAME_REPOSITORY: [RegExp, string][] = [
  [/^@aws-sdk\//, "@aws-sdk/core"],
  [/^proxy-agent-negotiate$/, "https-proxy-agent"],
];

interface Package {
  dir: string;
  name: string;
  version: string;
  license: string;
}

/** The packages that the bundled files belong to; `inputs` are the file names of Bun's metafile, relative to the working directory. */
function packagesOf(inputs: string[]): Package[] {
  const dirs = new Set<string>();
  for (const input of inputs) {
    const dir = /^.*node_modules\/(?:@[^/]+\/)?[^/]+/.exec(input.replaceAll("\\", "/"))?.[0];
    if (dir) dirs.add(path.resolve(dir));
  }
  return [...dirs].map((dir) => {
    const { name, version, license } = JSON.parse(readFileSync(path.join(dir, "package.json"), "utf8"));
    return { dir, name, version, license };
  });
}

/** The license and notice files at the root of a package; undefined when it has none. */
function textIn(dir: string): string | undefined {
  const files = readdirSync(dir).filter((f) => /^(licen[sc]e|notice|copying)([.-]|$)/i.test(f));
  return files.length
    ? files
        .sort()
        .map((f) => clean(readFileSync(path.join(dir, f), "utf8")))
        .join("\n\n")
    : undefined;
}

/** A text kept in this repository. */
function copy(file: string): string {
  return clean(readFileSync(path.join(COPIES, file), "utf8"));
}

function clean(text: string): string {
  return text.replaceAll("\r\n", "\n").trim();
}

/** Throws when a package has no license text, so an upgrade cannot ship one without it. */
export function licenseTexts(inputs: string[]): string {
  const packages = packagesOf(inputs);
  if (!packages.length) throw new Error("no npm package among the bundled files: the names in Bun's metafile have changed");
  const byText = new Map<string, string[]>();
  for (const { dir, name, version, license } of packages) {
    const sibling = SAME_REPOSITORY.find(([pattern]) => pattern.test(name))?.[1];
    const siblingDir = sibling && packages.find((p) => p.name === sibling)?.dir;
    const copied = COPIED[name] && copy(COPIED[name]);
    const text = textIn(dir) ?? copied ?? (siblingDir ? textIn(siblingDir) : undefined);
    if (!text) throw new Error(`${name} ${version} has no license text: add it to scripts/licenses.ts`);
    byText.set(text, [...(byText.get(text) ?? []), `${name} ${version} (${license})`]);
  }
  const sections = [...byText].map(([text, names]) => [names.sort().join("\n"), text] as const).sort(([a], [b]) => (a < b ? -1 : 1));
  const bun = [`Bun ${Bun.version}, the runtime inside the executable`, copy("bun.md")] as const;
  const lgpl = LGPL.map(([covers, file]) => [covers, copy(file)] as const);
  const line = "=".repeat(80);
  const intro = "twinlex-gateway contains the software below, each under its own license.";
  return [intro, ...[bun, ...lgpl, ...sections].map(([names, text]) => `${line}\n${names}\n${line}\n\n${text}`)].join("\n\n") + "\n";
}
