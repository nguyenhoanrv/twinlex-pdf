// Builds the core that the app ships, for the system it runs on: the engine and everything it needs beside it.
//   bun tools/build-core/build.ts [folder] [--max-packed-mb N]      (default folder: packages/engine/dist/core)
// Needs Rust with what MuPDF needs to compile (docs/development.md), Bun and the packages of `npm ci`, and the network for what is not in
// packages/engine/.build-cache yet.
//
//   bin/twinlex         the engine, which finds the rest from its own place. ONNX Runtime is part of it, except on Linux, where it loads
//                       bin/libonnxruntime.so; on Windows the Visual C++ runtime lies beside it
//   gateway/            twinlex-gateway, which calls the model providers, and the licenses of the software inside it
//   models/babeldoc/    the fonts translations are written with; the models are downloaded when they are needed
//   THIRD-PARTY-NOTICES.md   whose code, models and fonts the engine uses
//   licenses/           the license of Twinlex PDF, those the notices name, and those of the Rust libraries in the engine and in the app
//
// Then check it: TWINLEX_PACKAGE=<folder> cargo test --manifest-path packages/engine/Cargo.toml --test runs -- --ignored packaged
import { chmod, copyFile, cp, mkdir, readdir, rm, stat } from "node:fs/promises";
import path from "node:path";
import { parseArgs } from "node:util";
import { $ } from "bun";
import { fetchFonts } from "./fonts.ts";
import { checkLibraries } from "./linux-libraries.ts";
import { rustLicenses } from "./rust-licenses.ts";

const ROOT = path.resolve(import.meta.dir, "../..");
const ENGINE = path.join(ROOT, "packages/engine");
const CACHE = path.join(ENGINE, ".build-cache");
const EXE = process.platform === "win32" ? ".exe" : "";

// The version the crate `ort` is made for. Microsoft's build runs on glibc 2.28; the one `ort` links into an executable needs 2.38.
// licenses/ONNX-Runtime-*.txt in packages/engine are the files LICENSE and ThirdPartyNotices.txt of this version: replace them with it.
const ONNXRUNTIME = "1.32.0";
const ONNXRUNTIME_LINUX: Partial<Record<NodeJS.Architecture, { name: string; sha256: string }>> = {
  x64: { name: "x64", sha256: "bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503" },
  arm64: { name: "aarch64", sha256: "81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939" },
};
const VC_RUNTIME = ["msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll"];

/** Cargo says where it put the executable. On macOS it is built for the oldest version the app runs on, not for the one of this machine. */
async function buildEngine(bin: string): Promise<void> {
  const features = process.platform === "linux" ? ["--features", "onnxruntime-beside"] : [];
  const cargo = Bun.spawn(["cargo", "build", "--release", "--locked", ...features, "--message-format=json-render-diagnostics"], {
    cwd: ENGINE,
    env: { MACOSX_DEPLOYMENT_TARGET: "15.0", ...process.env },
    stdout: "pipe",
    stderr: "inherit",
  });
  const lines = (await new Response(cargo.stdout).text()).split("\n").filter(Boolean);
  if ((await cargo.exited) !== 0) throw new Error("the engine does not compile");
  const built = lines.map((line) => JSON.parse(line)).find((message) => message.executable && message.target.name === "twinlex");
  if (!built) throw new Error("cargo did not say where it put the executable twinlex");
  await copyFile(built.executable, path.join(bin, `twinlex${EXE}`));
}

/** The library the engine loads on Linux, under the name it looks for (packages/engine/src/onnx.rs). */
async function addOnnxRuntime(bin: string): Promise<void> {
  const build = ONNXRUNTIME_LINUX[process.arch];
  if (!build) throw new Error(`no ONNX Runtime for ${process.arch}`);
  const name = `onnxruntime-linux-${build.name}-${ONNXRUNTIME}`;
  const archive = path.join(CACHE, `${name}.tgz`);
  if (!(await Bun.file(archive).exists())) {
    const response = await fetch(`https://github.com/microsoft/onnxruntime/releases/download/v${ONNXRUNTIME}/${name}.tgz`);
    if (!response.ok) throw new Error(`${response.url}: HTTP ${response.status}`);
    await Bun.write(archive, await response.arrayBuffer());
  }
  if (new Bun.CryptoHasher("sha256").update(await Bun.file(archive).arrayBuffer()).digest("hex") !== build.sha256) {
    await rm(archive);
    throw new Error(`${name}.tgz has the wrong content; run again to download it again`);
  }
  const library = path.join(bin, "libonnxruntime.so");
  await $`tar -xzOf ${archive} ${`${name}/lib/libonnxruntime.so.${ONNXRUNTIME}`} > ${library}`;
  await $`strip --strip-unneeded ${library}`;
  await chmod(library, 0o755);
}

/** A machine may lack the Visual C++ runtime. Microsoft allows shipping these files beside a program; Visual Studio has them. */
async function addVisualCppRuntime(bin: string): Promise<void> {
  const found: string[] = [];
  const pattern = new Bun.Glob("*/*/VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT/vcruntime140.dll");
  for (const variable of ["ProgramFiles", "ProgramFiles(x86)"]) {
    const root = path.join(process.env[variable] ?? "", "Microsoft Visual Studio");
    if (!(await stat(root).catch(() => null))) continue;
    for await (const file of pattern.scan({ cwd: root, absolute: true })) found.push(path.dirname(file));
  }
  const version = (folder: string) => path.basename(path.resolve(folder, "../.."));
  const newest = found.sort((a, b) => version(a).localeCompare(version(b), "en", { numeric: true })).at(-1);
  if (!newest) throw new Error("no folder VC/Redist/MSVC/*/x64/Microsoft.VC*.CRT: install the Visual Studio Build Tools");
  for (const name of VC_RUNTIME) await copyFile(path.join(newest, name), path.join(bin, name));
}

async function megabytes(folder: string): Promise<number> {
  let bytes = 0;
  for (const entry of await readdir(folder, { recursive: true, withFileTypes: true })) {
    if (entry.isFile()) bytes += (await stat(path.join(entry.parentPath, entry.name))).size;
  }
  return bytes / 2 ** 20;
}

/** As a tar archive with gzip: about what it adds to an installer. */
async function packedMegabytes(folder: string): Promise<number> {
  const tar = Bun.spawn(["tar", "-cz", "-C", folder, "."], { stdout: "pipe", stderr: "inherit" });
  let bytes = 0;
  for await (const part of tar.stdout) bytes += part.byteLength;
  if ((await tar.exited) !== 0) throw new Error("tar failed");
  return bytes / 2 ** 20;
}

/** Whether an earlier run has made this folder: only then may it be deleted. */
async function isCore(folder: string): Promise<boolean> {
  const programs = [`bin/twinlex${EXE}`, `gateway/twinlex-gateway${EXE}`];
  return (await Promise.all(programs.map((program) => Bun.file(path.join(folder, program)).exists()))).every(Boolean);
}

const { values, positionals } = parseArgs({ options: { "max-packed-mb": { type: "string" } }, allowPositionals: true });
const limit = Number(values["max-packed-mb"] ?? Number.POSITIVE_INFINITY);
if (Number.isNaN(limit)) throw new Error(`--max-packed-mb ${values["max-packed-mb"]} is no number`);
const out = path.resolve(positionals[0] ?? path.join(ENGINE, "dist/core"));
const previous = await readdir(out).catch((): string[] => []);
if (previous.length > 0 && !(await isCore(out))) throw new Error(`${out} holds something else than a core; it would be deleted`);
await rm(out, { recursive: true, force: true });
const [bin, gateway, fonts] = [path.join(out, "bin"), path.join(out, "gateway"), path.join(out, "models/babeldoc/fonts")] as const;
for (const folder of [CACHE, bin, gateway, fonts]) await mkdir(folder, { recursive: true });

console.log("== fonts");
const kept = path.join(CACHE, "fonts");
for (const name of await fetchFonts(kept)) await copyFile(path.join(kept, name), path.join(fonts, name));
console.log("== gateway");
await $`bun ${path.join(ROOT, "packages/gateway/scripts/build.ts")} --outfile ${path.join(gateway, `twinlex-gateway${EXE}`)}`;
console.log("== engine");
await buildEngine(bin);

// Never strip the gateway: an executable compiled by Bun loses its program. Cargo has stripped the engine.
const programs = [path.join(bin, `twinlex${EXE}`), path.join(gateway, `twinlex-gateway${EXE}`)];
if (process.platform === "darwin") {
  for (const program of programs) {
    await $`codesign --force --sign - ${program}`.quiet();
    await $`codesign --verify --strict ${program}`;
  }
} else if (process.platform === "linux") {
  await addOnnxRuntime(bin);
  const missing = await checkLibraries([...programs, path.join(bin, "libonnxruntime.so")]);
  if (missing.length > 0) console.log(`::warning::the core needs system libraries this machine lacks: ${missing.join(", ")}`);
} else {
  await addVisualCppRuntime(bin);
}

await copyFile(path.join(ENGINE, "THIRD-PARTY-NOTICES.md"), path.join(out, "THIRD-PARTY-NOTICES.md"));
await cp(path.join(ENGINE, "licenses"), path.join(out, "licenses"), { recursive: true });
await copyFile(path.join(ROOT, "LICENSE"), path.join(out, "licenses/AGPL-3.0.txt"));
// The app is checked here too: its packages all hold this folder, and the same test looks into each of them.
await Bun.write(path.join(out, "licenses/rust-libraries.txt"), await rustLicenses(["packages/engine", "apps/desktop"]));

console.log("== size");
for (const folder of [bin, gateway, fonts, out]) console.log(`${(await megabytes(folder)).toFixed(0).padStart(6)} MB  ${folder}`);
const packed = await packedMegabytes(out);
console.log(`${packed.toFixed(0).padStart(6)} MB  compressed`);
if (packed > limit) throw new Error(`the core is larger than ${limit} MB compressed`);
