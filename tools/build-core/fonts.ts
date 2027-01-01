// Gets the BabelDOC fonts that the app ships, about 30 MB:
//   bun tools/build-core/fonts.ts [folder]
// Without a folder they go to ~/.cache/babeldoc/fonts, where the engine reads them: needed once on a machine that builds the engine but has
// no app installed. A font that is already there is left alone.
import { mkdir, rename } from "node:fs/promises";
import { homedir } from "node:os";
import path from "node:path";
import table from "../../packages/engine/src/pipeline/fonts.json";

const MIRRORS = [
  "https://raw.githubusercontent.com/funstory-ai/BabelDOC-Assets/1eeeec2a63b05fe6fe7a1f45f0955a8fa98793c4/fonts",
  "https://huggingface.co/datasets/awwaawwa/BabelDOC-Assets/resolve/5f1a97ad776b502f1d967bfd9cc88860761e34fd/fonts",
];
// The engine downloads these itself when a document needs them (JAPANESE_FONTS in packages/engine/src/downloads.rs).
const DOWNLOADED_LATER = ["SourceHanSansJP-Regular.ttf", "SourceHanSansJP-Bold.ttf", "GoNotoKurrent-Bold.ttf"];

function hasHash(content: ArrayBuffer, sha3: string): boolean {
  return new Bun.CryptoHasher("sha3-256").update(content).digest("hex") === sha3;
}

async function download(name: string, sha3: string, target: string): Promise<void> {
  console.log(`downloading ${name}`);
  const problems: string[] = [];
  for (const mirror of MIRRORS) {
    try {
      const response = await fetch(`${mirror}/${name}`, { signal: AbortSignal.timeout(120_000) });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      // Not Bun.write(file, response): that sometimes never ends (Bun 1.3.14).
      const content = await response.arrayBuffer();
      if (!hasHash(content, sha3)) throw new Error("wrong content");
      const partial = `${target}.${process.pid}.part`;
      await Bun.write(partial, content);
      await rename(partial, target);
      return;
    } catch (error) {
      problems.push(`${mirror}/${name}: ${error}`);
    }
  }
  throw new Error(`cannot download ${name}\n${problems.join("\n")}`);
}

/** Returns the names of the fonts that are in the folder then. */
export async function fetchFonts(folder: string): Promise<string[]> {
  await mkdir(folder, { recursive: true });
  const fonts = Object.entries(table.fonts).filter(([name]) => !DOWNLOADED_LATER.includes(name));
  for (const [name, { sha3_256 }] of fonts) {
    const target = path.join(folder, name);
    const found = Bun.file(target);
    if (!(await found.exists()) || !hasHash(await found.arrayBuffer(), sha3_256)) await download(name, sha3_256, target);
  }
  return fonts.map(([name]) => name);
}

if (import.meta.main) {
  const folder = process.argv[2] ?? path.join(homedir(), ".cache", "babeldoc", "fonts");
  console.log(`${(await fetchFonts(folder)).length} fonts in ${folder}`);
}
