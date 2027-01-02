// The licenses of the Rust libraries inside the programs, and of the C code those libraries bring along, as one text. Cargo tells from
// Cargo.lock which libraries go into a program on this system; their texts are in the sources it compiles.
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dir, "../..");
const COPIES = path.join(ROOT, "packages/engine/licenses");
/** Texts that the libraries do not carry, or only name in another file. */
const ADDED = path.join(import.meta.dir, "licenses");
/** Both contain FreeType, whose own file only says where its license is. */
const WITH_FREETYPE = ["mupdf-sys", "freetype-sys"];
const TEXT = /^((un)?licen[sc]e|notice|copying|copyright)([._-]|$)/i;
const CODE = /\.(rs|c|h|py|html|toml|json)$/i;
/** How deep a library keeps the texts of the C code in it, for example `mupdf/thirdparty/freetype`. */
const DEPTH = 3;
/** Folders with code that is not compiled into the library. */
const UNUSED = /^(benches|contrib|docs?|examples|fuzz|target|tests?)$/;

export interface Package {
  id: string;
  name: string;
  version: string;
  license: string | null;
  repository: string | null;
  authors: string[];
  /** Null for the crates of this repository. */
  source: string | null;
  manifest_path: string;
}

export interface Metadata {
  packages: Package[];
  resolve: { root: string; nodes: { id: string; deps: { pkg: string; dep_kinds: { kind: string | null }[] }[] }[] };
}

/** What is compiled into the program, without what only its build or its tests need. */
export function linkedPackages({ packages, resolve }: Metadata): Package[] {
  const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
  const linked = new Set([resolve.root]);
  for (const id of linked) {
    for (const dep of nodes.get(id)?.deps ?? []) if (dep.dep_kinds.some(({ kind }) => kind === null)) linked.add(dep.pkg);
  }
  return packages.filter(({ id, source }) => linked.has(id) && source !== null);
}

function read(file: string): string {
  return readFileSync(file, "utf8").replaceAll("\r\n", "\n").trim();
}

function textsIn(folder: string, depth = 0): string[] {
  const entries = readdirSync(folder, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1));
  const files = entries.filter((entry) => entry.isFile() && TEXT.test(entry.name) && !CODE.test(entry.name));
  const folders = depth === 0 ? [] : entries.filter((entry) => entry.isDirectory() && !UNUSED.test(entry.name));
  return [
    ...files.map((file) => read(path.join(folder, file.name))),
    ...folders.flatMap(({ name }) => textsIn(path.join(folder, name), depth - 1)),
  ].filter(Boolean);
}

/** A crate of a git repository has its text where the repository begins: cargo keeps it in `checkouts/<name>/<commit>`. */
function textsAbove(folder: string): string[] {
  const parent = path.dirname(folder);
  if (parent === folder || path.basename(path.dirname(folder)) === "checkouts") return [];
  const texts = textsIn(parent);
  return texts.length ? texts : textsAbove(parent);
}

/** The text a crate names in its manifest but does not carry, with the authors it names there. */
function standardText({ name, license, authors }: Package): string[] {
  const holders = authors.map((author) => author.replace(/\s*<.*>$/, "")).join(", ") || `the authors of ${name}`;
  if (/\bMIT\b/.test(license ?? "")) return [read(path.join(COPIES, "ONNX-Runtime-MIT.txt")).replace("Microsoft Corporation", holders)];
  if (/\bApache-2\.0\b/.test(license ?? "")) return [read(path.join(COPIES, "Apache-2.0.txt"))];
  if (license === "MPL-2.0") return [read(path.join(ADDED, "MPL-2.0.txt"))];
  return [];
}

/** Throws when a library has no text, so that an upgrade cannot ship one without it. */
export function textsOf(crate: Package, all: Package[]): string[] {
  const folder = path.dirname(crate.manifest_path);
  const own = textsIn(folder, DEPTH);
  if (WITH_FREETYPE.includes(crate.name)) own.push(read(path.join(ADDED, "FreeType.txt")));
  if (own.length) return own;
  const siblings = all.filter(({ repository }) => repository !== null && repository === crate.repository);
  const sibling = siblings.map(({ manifest_path }) => textsIn(path.dirname(manifest_path))).find((texts) => texts.length);
  const inRepository = crate.source?.startsWith("git+") ? textsAbove(folder) : [];
  const found = [inRepository, sibling ?? [], standardText(crate)].find((texts) => texts.length);
  if (!found)
    throw new Error(`${crate.name} ${crate.version} (${crate.license}) has no license text: see tools/build-core/rust-licenses.ts`);
  return found;
}

async function output(command: string[]): Promise<string> {
  const run = Bun.spawn(command, { stdout: "pipe", stderr: "inherit" });
  const text = await new Response(run.stdout).text();
  if ((await run.exited) !== 0) throw new Error(`${command.join(" ")} failed`);
  return text;
}

/** For the programs in these folders of the repository; `target` is the system they run on, by default this one. */
export async function rustLicenses(programs: string[], target?: string): Promise<string> {
  const platform = target ?? /^host: (.+)$/m.exec(await output(["rustc", "-vV"]))?.[1];
  if (!platform) throw new Error("rustc did not say which system it compiles for");
  const names = new Map<string, Set<string>>();
  for (const program of programs) {
    const manifest = path.join(ROOT, program, "Cargo.toml");
    const command = ["cargo", "metadata", "--locked", "--format-version=1", `--filter-platform=${platform}`, `--manifest-path=${manifest}`];
    const metadata: Metadata = JSON.parse(await output(command));
    for (const crate of linkedPackages(metadata)) {
      const name = [`${crate.name} ${crate.version}`, crate.license && `(${crate.license})`, crate.repository].filter(Boolean).join(" ");
      for (const text of textsOf(crate, metadata.packages)) names.set(text, (names.get(text) ?? new Set()).add(name));
    }
  }
  const sections = [...names].map(([text, crates]) => [[...crates].sort().join("\n"), text] as const).sort(([a], [b]) => (a < b ? -1 : 1));
  const line = "=".repeat(80);
  const intro =
    "The programs of Twinlex PDF contain the Rust libraries below, and the C and C++ code these bring along, each under its own license.";
  return `${[intro, ...sections.map(([crates, text]) => `${line}\n${crates}\n${line}\n\n${text}`)].join("\n\n")}\n`;
}
