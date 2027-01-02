import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { linkedPackages, type Package, textsOf } from "./rust-licenses.ts";

const crate = (name: string, more: Partial<Package> = {}): Package => ({
  id: name,
  name,
  version: "1.0.0",
  license: null,
  repository: null,
  authors: [],
  source: "registry+x",
  manifest_path: `/none/${name}/Cargo.toml`,
  ...more,
});

test("what only the build or the tests need is not in the program", () => {
  const dep = (pkg: string, ...kinds: (string | null)[]) => ({ pkg, dep_kinds: kinds.map((kind) => ({ kind })) });
  const nodes = [
    { id: "app", deps: [dep("linked", null), dep("build", "build"), dep("dev", "dev"), dep("both", "dev", null), dep("own", null)] },
    { id: "own", deps: [dep("below", null)] },
    { id: "build", deps: [dep("of-build", null)] },
  ];
  const packages = ["linked", "build", "dev", "both", "below", "of-build"].map((name) => crate(name));
  const metadata = {
    packages: [crate("app", { source: null }), crate("own", { source: null }), ...packages],
    resolve: { root: "app", nodes },
  };
  expect(linkedPackages(metadata).map(({ name }) => name)).toEqual(["linked", "both", "below"]);
});

test("a library without a text takes it from its repository or its manifest, and is refused when neither has one", () => {
  const root = mkdtempSync(path.join(tmpdir(), "licenses-"));
  const write = (file: string, text: string) => {
    mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
    writeFileSync(path.join(root, file), text);
  };
  const at = (folder: string) => ({ manifest_path: path.join(root, folder, "Cargo.toml") });
  try {
    for (const folder of ["bare", "checkouts/repo/1234567/crates/one"]) write(`${folder}/Cargo.toml`, "");
    write("with/LICENSE-MIT", "the MIT text\r\n");
    write("with/src/license.rs", "code");
    write("with/vendor/c/COPYING", "of the C code");
    write("with/tests/LICENSE", "of test data");
    write("checkouts/repo/1234567/LICENSE", "of the repository");
    const [own, bare] = [crate("with", { ...at("with"), repository: "https://x" }), at("bare")];
    expect(textsOf(own, [])).toEqual(["the MIT text", "of the C code"]);
    expect(textsOf(crate("sibling", { ...bare, repository: "https://x" }), [own])).toEqual(["the MIT text"]);
    expect(textsOf(crate("one", { ...at("checkouts/repo/1234567/crates/one"), source: "git+https://x" }), [])).toEqual([
      "of the repository",
    ]);
    const named = textsOf(crate("named", { ...bare, license: "Apache-2.0 OR MIT", authors: ["A. Uthor <a@example.com>", "B"] }), []);
    expect(named[0]).toContain("Copyright (c) A. Uthor, B\n");
    expect(() => textsOf(crate("none", { ...bare, license: "ISC" }), [])).toThrow("none 1.0.0 (ISC) has no license text");
  } finally {
    rmSync(root, { recursive: true });
  }
});
