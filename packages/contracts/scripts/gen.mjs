#!/usr/bin/env node
// Generates the Rust types of every schema in packages/contracts/schema/.
//
//   npm run gen --workspace @twinlex/contracts             write the generated files
//   npm run gen --workspace @twinlex/contracts -- --check  generate into a temporary directory and compare with
//                                                                 the committed files; exit 1 with a diff when they differ
//
// Output (committed, each file starts with a "generated — do not edit" header, no timestamps):
//   packages/contracts/rust/src/generated/ serde types (cargo-typify, maps as BTreeMap, rustfmt of a pinned toolchain)
//
// Both tools are pinned: cargo-typify by `cargo install --locked --version` into packages/contracts/.tools/ (never into
// ~/.cargo), rustfmt by the toolchain below.
//
// A schema may point at another schema file (`"$ref": "result.schema.json"`); such references are inlined into
// `definitions` first, because typify only follows references inside one document.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";

const PKG = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ROOT = path.resolve(PKG, "../..");
const SCHEMA_DIR = path.join(PKG, "schema");
const TOOLS = path.join(PKG, ".tools");

export const TYPIFY_VERSION = "0.10.2";
export const RUSTFMT_TOOLCHAIN = "1.100.0";

/** Relative to the repository root. */
export const OUTPUT = "packages/contracts/rust/src/generated";

const HEADER = "generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.";

class GenError extends Error {}

/** Schema files, sorted, with the name of their module. */
export function schemaFiles() {
  return readdirSync(SCHEMA_DIR)
    .filter((f) => f.endsWith(".schema.json"))
    .sort()
    .map((file) => {
      const stem = file.slice(0, -".schema.json".length);
      return { file, stem, module: stem.replaceAll("-", "_") };
    });
}

export function loadSchema(file) {
  try {
    return JSON.parse(readFileSync(path.join(SCHEMA_DIR, file), "utf8"));
  } catch (e) {
    throw new GenError(`cannot read schema ${file}: ${e.message}`);
  }
}

/**
 * The schema with every reference to another schema file inlined as `#/definitions/<title of that file>`, together with
 * that file's own definitions. Two definitions with the same name must be identical.
 */
export function bundle(file, seen = new Set()) {
  if (seen.has(file)) throw new GenError(`schema reference cycle through ${file}`);
  const schema = structuredClone(loadSchema(file));
  const definitions = { ...(schema.definitions ?? {}) };
  const addDefinition = (name, value, from) => {
    if (name in definitions && !isDeepStrictEqual(definitions[name], value)) {
      throw new GenError(`${file}: definition ${name} from ${from} differs from the one already there`);
    }
    definitions[name] = value;
  };
  const walk = (node) => {
    if (Array.isArray(node)) return node.map(walk);
    if (!node || typeof node !== "object") return node;
    const out = {};
    for (const [key, value] of Object.entries(node)) {
      if (key === "$ref" && typeof value === "string" && !value.startsWith("#")) {
        const other = bundle(value, new Set([...seen, file]));
        const { $schema: _s, $id: _i, definitions: otherDefs = {}, ...root } = other;
        if (!root.title) throw new GenError(`${value} needs a title to be referenced from ${file}`);
        for (const [name, def] of Object.entries(otherDefs)) addDefinition(name, def, value);
        addDefinition(root.title, root, value);
        out.$ref = `#/definitions/${root.title}`;
      } else {
        out[key] = key === "definitions" ? value : walk(value);
      }
    }
    return out;
  };
  const body = walk(schema);
  for (const [name, def] of Object.entries(schema.definitions ?? {})) definitions[name] = walk(def);
  return Object.keys(definitions).length ? { ...body, definitions } : body;
}

function run(command, args, options = {}) {
  const proc = spawnSync(command, args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024, ...options });
  if (proc.error) throw new GenError(`cannot run ${command}: ${proc.error.message}`);
  if (proc.status !== 0) {
    throw new GenError(`${command} ${args.join(" ")} failed (exit ${proc.status}):\n${proc.stderr || proc.stdout}`);
  }
  return proc.stdout;
}

/** `cargo` and `rustup` from PATH, else from ~/.cargo/bin (rustup installed without touching PATH). */
function rustTool(name) {
  const onPath = spawnSync(name, ["--version"], { encoding: "utf8" });
  if (!onPath.error && onPath.status === 0) return name;
  const home = path.join(process.env.CARGO_HOME ?? path.join(homedir(), ".cargo"), "bin", name);
  if (existsSync(home)) return home;
  throw new GenError(`${name} not found (needed to generate the Rust types)`);
}

function ensureTypify() {
  const bin = path.join(TOOLS, "cargo", "bin", process.platform === "win32" ? "cargo-typify.exe" : "cargo-typify");
  const version = existsSync(bin) ? spawnSync(bin, ["typify", "--version"], { encoding: "utf8" }).stdout?.trim() : "";
  if (version !== `cargo-typify ${TYPIFY_VERSION}`) {
    console.error(`installing cargo-typify ${TYPIFY_VERSION} into ${path.relative(ROOT, TOOLS)}/cargo`);
    run(rustTool("cargo"), ["install", "--locked", "--version", TYPIFY_VERSION, "--root", path.join(TOOLS, "cargo"), "cargo-typify"], {
      stdio: ["ignore", "inherit", "inherit"],
    });
  }
  return bin;
}

function ensureRustfmt() {
  const rustup = rustTool("rustup");
  const which = () => spawnSync(rustup, ["which", "--toolchain", RUSTFMT_TOOLCHAIN, "rustfmt"], { encoding: "utf8" });
  let found = which();
  if (found.status !== 0) {
    console.error(`installing toolchain ${RUSTFMT_TOOLCHAIN} (minimal, with rustfmt) for the generated Rust code`);
    run(rustup, ["toolchain", "install", RUSTFMT_TOOLCHAIN, "--profile", "minimal", "--component", "rustfmt"], {
      stdio: ["ignore", "inherit", "inherit"],
    });
    found = which();
  }
  if (found.status !== 0) throw new GenError(`rustfmt of toolchain ${RUSTFMT_TOOLCHAIN} not found: ${found.stderr}`);
  return found.stdout.trim();
}

function genRust(bundles, outDir, work) {
  const typify = ensureTypify();
  const env = { ...process.env, RUSTFMT: ensureRustfmt() };
  const input = path.join(work, "rust-input");
  mkdirSync(input);
  const mods = [];
  for (const { module, schema } of bundles) {
    const src = path.join(input, `${module}.json`);
    const dst = path.join(work, `${module}.rs`);
    writeFileSync(src, JSON.stringify(schema, null, 2));
    run(
      typify,
      ["typify", "--no-builder", "--map-type", "::std::collections::BTreeMap", "--additional-derive", "PartialEq", src, "--output", dst],
      { env },
    );
    writeFileSync(path.join(outDir, `${module}.rs`), `// ${HEADER}\n${readFileSync(dst, "utf8")}`);
    mods.push(`pub mod ${module};`);
  }
  const modRs = [`// ${HEADER}`, "//! Shapes of the files and streams shared with the core, one module per schema.", "", ...mods, ""];
  writeFileSync(path.join(outDir, "mod.rs"), modRs.join("\n"));
}

/** Generates the types into `root` (a directory standing for the repository root). */
export function generate(root) {
  const bundles = schemaFiles().map((s) => ({ ...s, schema: bundle(s.file) }));
  const work = mkdtempSync(path.join(tmpdir(), "contracts-gen-"));
  try {
    const outDir = path.join(root, OUTPUT);
    rmSync(outDir, { recursive: true, force: true });
    mkdirSync(outDir, { recursive: true });
    genRust(bundles, outDir, work);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function check(tmpRoot) {
  const committed = path.join(ROOT, OUTPUT);
  if (!existsSync(committed)) {
    console.error(`missing: ${OUTPUT} (run gen)`);
    return false;
  }
  const proc = spawnSync("diff", ["-ruN", committed, path.join(tmpRoot, OUTPUT)], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (proc.error) throw new GenError(`cannot run diff: ${proc.error.message}`);
  if (proc.status > 1) throw new GenError(`diff failed: ${proc.stderr}`);
  process.stdout.write(proc.stdout.replaceAll(tmpRoot + path.sep, "<generated>/").replaceAll(ROOT + path.sep, ""));
  return proc.status === 0;
}

function main(argv) {
  const unknown = argv.filter((a) => a !== "--check");
  if (unknown.length) throw new GenError(`unknown argument(s): ${unknown.join(" ")} (only --check)`);
  if (!argv.includes("--check")) {
    generate(ROOT);
    console.log(`generated ${schemaFiles().length} schemas into ${OUTPUT}`);
    return 0;
  }
  const tmpRoot = mkdtempSync(path.join(tmpdir(), "contracts-check-"));
  try {
    generate(tmpRoot);
    if (check(tmpRoot)) {
      console.log("generated code matches the schemas");
      return 0;
    }
    console.error("generated code differs from the schemas: run `npm run gen --workspace @twinlex/contracts` and commit the result");
    return 1;
  } finally {
    rmSync(tmpRoot, { recursive: true, force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exit(main(process.argv.slice(2)));
  } catch (e) {
    console.error(e instanceof GenError ? `gen: ${e.message}` : e);
    process.exit(2);
  }
}
