import { expect, test } from "bun:test";
import { missingLibraries, neededGlibc } from "./linux-libraries.ts";

test("only what a file takes from the system counts, and versions are compared as numbers", () => {
  const symbols = [
    "0000000000000000      DF *UND*  0000000000000000 (GLIBC_2.9)  getaddrinfo",
    "0000000000000000      DF *UND*  0000000000000000 (GLIBC_2.34) __libc_start_main",
    "0000000000000000      DF *UND*  0000000000000000 (GLIBC_2.2.5) memcpy",
    "0000000000001120 g    DF .text  0000000000000010  GLIBC_2.38  exported",
  ];
  expect(neededGlibc(symbols.join("\n"))).toBe("2.34");
  expect(neededGlibc("")).toBe("0");
});

test("a library the system lacks is named", () => {
  const listing = "\tlibm.so.6 => /lib/libm.so.6 (0x00007f)\n\tlibvulkan.so.1 => not found\n\t/lib64/ld-linux-x86-64.so.2 (0x00007f)\n";
  expect(missingLibraries(listing)).toEqual(["libvulkan.so.1"]);
});
