#!/usr/bin/env node
// Generates the Python, Rust and TS types of every schema in packages/contracts/schema/.
//
//   npm run gen --workspace @twinlex/contracts             write the generated files
//   npm run gen --workspace @twinlex/contracts -- --check  generate into a temporary directory and compare with
//                                                                 the committed files; exit 1 with a diff when they differ
//
// Outputs (committed, each file starts with a "generated — do not edit" header, no timestamps):
//   packages/core/src/twinlex/contracts/   pydantic v2 models (datamodel-code-generator, uv group `codegen`, ruff format)
//   apps/desktop/src-tauri/src/contracts/        serde types (cargo-typify, maps as BTreeMap, rustfmt of a pinned toolchain)
//   packages/contracts/gen/ts/                    TS types (json-schema-to-typescript) and zod validators (`z.fromJSONSchema`)
//
// Every tool is pinned: the npm ones in this package's devDependencies (package-lock.json), datamodel-code-generator and
// ruff in the `codegen` group of the root pyproject.toml (uv.lock), cargo-typify by `cargo install --locked --version`
// into packages/contracts/.tools/ (never into ~/.cargo), rustfmt by the toolchain below.
//
// A schema may point at another schema file (`"$ref": "result.schema.json"`); such references are inlined into
// `definitions` first, because typify only follows references inside one document.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { compile } from "json-schema-to-typescript";

const PKG = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ROOT = path.resolve(PKG, "../..");
const SCHEMA_DIR = path.join(PKG, "schema");
const TOOLS = path.join(PKG, ".tools");

export const TYPIFY_VERSION = "0.10.2";
export const RUSTFMT_TOOLCHAIN = "1.100.0";

/** Output directory of each language, relative to the repository root. */
export const OUTPUTS = {
  python: "packages/core/src/twinlex/contracts",
  rust: "apps/desktop/src-tauri/src/contracts",
  ts: "packages/contracts/gen/ts",
};

const HEADER = "generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.";

class GenError extends Error {}

/** Schema files, sorted, with the module name each language uses for them. */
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

const pascal = (s) => s.replace(/(^|[_-])([a-z])/g, (_, __, c) => c.toUpperCase());

async function genTs(bundles, outDir) {
  const index = [`// ${HEADER}`, "// One namespace per contract: names such as `Side` exist in several of them.", ""];
  for (const { file, stem, schema } of bundles) {
    const title = schema.title;
    const types = await compile(schema, title, {
      bannerComment: "",
      additionalProperties: false,
      unreachableDefinitions: true,
      strictIndexSignatures: true,
      cwd: SCHEMA_DIR,
      style: { printWidth: 120, singleQuote: false, semi: true, trailingComma: "all", bracketSpacing: true },
    });
    const body = [
      `// ${HEADER}`,
      `// Types of ${file}, and \`${title}Schema\`: a zod validator built from the same schema. The validator checks the shape`,
      "// only; the hand-written readers of the app keep their own handling of bad data. The cast is checked by the corpus",
      "// tests of packages/contracts, which run every corpus file through this validator and through ajv.",
      'import * as z from "zod";',
      "",
      types.trim(),
      "",
      `/** ${file}, with references to other schema files inlined. */`,
      `export const ${title}JsonSchema: z.core.JSONSchema.JSONSchema = ${JSON.stringify(schema, null, 2)};`,
      "",
      `export const ${title}Schema = z.fromJSONSchema(${title}JsonSchema) as z.ZodType<${title}>;`,
      "",
    ].join("\n");
    writeFileSync(path.join(outDir, `${stem}.ts`), body);
    index.push(`export * as ${pascal(stem).replace(/^./, (c) => c.toLowerCase())} from "./${stem}.ts";`);
  }
  writeFileSync(path.join(outDir, "index.ts"), index.join("\n") + "\n");
}

// No ruff cache inside the output directory; no bytecode next to the generated modules.
const pythonEnv = { ...process.env, RUFF_NO_CACHE: "true", PYTHONDONTWRITEBYTECODE: "1" };

function genPython(bundles, outDir, work) {
  const input = path.join(work, "python-input");
  mkdirSync(input);
  for (const { module, schema } of bundles) writeFileSync(path.join(input, `${module}.json`), JSON.stringify(schema, null, 2));
  const header = `# ${HEADER}`;
  run(
    "uv",
    [
      "run",
      "--frozen",
      "--group",
      "codegen",
      "--project",
      ROOT,
      "datamodel-codegen",
      "--input",
      input,
      "--input-file-type",
      "jsonschema",
      "--output",
      outDir,
      "--output-model-type",
      "pydantic_v2.BaseModel",
      "--target-python-version",
      "3.12",
      "--disable-timestamp",
      "--use-standard-collections",
      "--use-union-operator",
      "--use-annotated",
      "--field-constraints",
      "--use-title-as-name",
      "--use-schema-description",
      "--use-field-description",
      "--enum-field-as-literal",
      "all",
      // Python readers drop or fix bad items by hand and never refuse unknown keys; core-written models must keep them.
      "--extra-fields",
      "allow",
      // No coercion: "2" is not the version 2, 2.0 is not a page, true is not a count (the hand-written readers check
      // `isinstance` the same way). An int still validates as a float (JSON has one number type).
      "--strict-types",
      "str",
      "int",
      "float",
      "bool",
      "--formatters",
      "ruff-format",
      "--custom-file-header",
      header,
    ],
    { cwd: ROOT, env: pythonEnv },
  );
  const modules = bundles.map((b) => b.module);
  const init = [
    header,
    '"""Shapes of the files and streams shared by the core, the desktop shell and the web UI, one module per schema."""',
    "",
    `__all__ = [${modules.map((m) => `"${m}"`).join(", ")}]`,
    "",
  ].join("\n");
  writeFileSync(path.join(outDir, "__init__.py"), init);
  // --isolated: ruff's defaults, never the lint config of packages/core (line-length 140) that `gen` would find when it
  // writes in place, so in-place and `--check` output are the same bytes.
  run("uv", ["run", "--frozen", "--group", "codegen", "--project", ROOT, "ruff", "format", "--isolated", "--quiet", outDir], {
    cwd: ROOT,
    env: pythonEnv,
  });
  // A second pass must not change anything: the committed files are exactly what ruff format leaves.
  run("uv", ["run", "--frozen", "--group", "codegen", "--project", ROOT, "ruff", "format", "--isolated", "--check", "--quiet", outDir], {
    cwd: ROOT,
    env: pythonEnv,
  });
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
  const modRs = [
    `// ${HEADER}`,
    "//! Shapes of the files and streams shared with the core and the web UI, one module per schema.",
    "",
    ...mods,
    "",
  ];
  writeFileSync(path.join(outDir, "mod.rs"), modRs.join("\n"));
}

/** Generates every language into `root` (a directory standing for the repository root). */
export async function generate(root) {
  const bundles = schemaFiles().map((s) => ({ ...s, schema: bundle(s.file) }));
  const work = mkdtempSync(path.join(tmpdir(), "contracts-gen-"));
  try {
    for (const dir of Object.values(OUTPUTS)) {
      rmSync(path.join(root, dir), { recursive: true, force: true });
      mkdirSync(path.join(root, dir), { recursive: true });
    }
    await genTs(bundles, path.join(root, OUTPUTS.ts));
    genPython(bundles, path.join(root, OUTPUTS.python), work);
    genRust(bundles, path.join(root, OUTPUTS.rust), work);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function check(tmpRoot) {
  let same = true;
  for (const dir of Object.values(OUTPUTS)) {
    const committed = path.join(ROOT, dir);
    if (!existsSync(committed)) {
      console.error(`missing: ${dir} (run gen)`);
      same = false;
      continue;
    }
    const proc = spawnSync("diff", ["-ruN", "-x", "__pycache__", "-x", ".ruff_cache", committed, path.join(tmpRoot, dir)], {
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    });
    if (proc.error) throw new GenError(`cannot run diff: ${proc.error.message}`);
    if (proc.status === 1) {
      process.stdout.write(proc.stdout.replaceAll(tmpRoot + path.sep, "<generated>/").replaceAll(ROOT + path.sep, ""));
      same = false;
    } else if (proc.status !== 0) {
      throw new GenError(`diff failed: ${proc.stderr}`);
    }
  }
  return same;
}

async function main(argv) {
  const unknown = argv.filter((a) => a !== "--check");
  if (unknown.length) throw new GenError(`unknown argument(s): ${unknown.join(" ")} (only --check)`);
  if (!argv.includes("--check")) {
    await generate(ROOT);
    console.log(`generated ${schemaFiles().length} schemas into ${Object.values(OUTPUTS).join(", ")}`);
    return 0;
  }
  const tmpRoot = mkdtempSync(path.join(tmpdir(), "contracts-check-"));
  try {
    await generate(tmpRoot);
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
  main(process.argv.slice(2)).then(
    (code) => process.exit(code),
    (e) => {
      console.error(e instanceof GenError ? `gen: ${e.message}` : e);
      process.exit(2);
    },
  );
}
