// Whether the executables of a built core start on the Linux systems the app supports.
import { $ } from "bun";

// Ubuntu 22.04, the oldest system of a release.
const NEWEST_GLIBC = "2.35";

function compare(a: string, b: string): number {
  return a.localeCompare(b, "en", { numeric: true });
}

/** The newest GLIBC_x.y among the symbols a file takes from the system, as `objdump -T` lists them. */
export function neededGlibc(symbols: string): string {
  const taken = symbols.split("\n").filter((line) => line.includes("*UND*"));
  const versions = taken.flatMap((line) => [...line.matchAll(/GLIBC_(\d+(?:\.\d+)+)/g)].map((found) => found[1]!));
  return versions.sort(compare).at(-1) ?? "0";
}

/** The libraries `ldd` does not find. */
export function missingLibraries(listing: string): string[] {
  return [...listing.matchAll(/^\s*(\S+)\s+=>\s+not found\s*$/gm)].map((found) => found[1]!);
}

/** Fails for a glibc that is too new, and returns the other libraries this machine lacks. */
export async function checkLibraries(files: string[]): Promise<string[]> {
  const missing = new Set<string>();
  for (const file of files) {
    const glibc = neededGlibc(await $`objdump -T ${file}`.text());
    if (compare(glibc, NEWEST_GLIBC) > 0) throw new Error(`${file} needs glibc ${glibc}, newer than ${NEWEST_GLIBC}`);
    for (const library of missingLibraries(await $`ldd ${file}`.text())) missing.add(library);
  }
  return [...missing];
}
