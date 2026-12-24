import Papa from "papaparse";

export interface GlossaryRow {
  source: string;
  target: string;
}

/** Parse CSV per RFC 4180 (double quotes, commas and newlines inside cells); drop rows whose cells are all empty. */
export function parseCsv(text: string): string[][] {
  // Papa guesses one newline style for the whole file; a hand-edited file may mix \r\n, \n and \r, so normalize first.
  return Papa.parse<string[]>(text.replace(/\r\n?/g, "\n"), { delimiter: ",", newline: "\n", skipEmptyLines: "greedy" }).data.filter((r) =>
    r.some((v) => v.trim() !== ""),
  );
}

/** Glossary written by the core: columns `source,target,tgt_lng`, the first row is the header. */
export function parseGlossary(text: string): GlossaryRow[] {
  const [header, ...body] = parseCsv(text.replace(/^﻿/, ""));
  if (!header) return [];
  const source = Math.max(header.indexOf("source"), 0);
  const target = header.indexOf("target") >= 0 ? header.indexOf("target") : 1;
  return body.map((r) => ({ source: r[source] ?? "", target: r[target] ?? "" }));
}
