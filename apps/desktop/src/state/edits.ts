// The user's edits to a translation: per-paragraph manual edits (`overrides.json`) and glossary terms (`glossary-user.csv`), plus
// pure functions to validate an edit before saving and to count "changes not yet rebuilt".
//
// The app only writes these two files (through typed Rust commands); the core reads them on EVERY run (packages/core/src/twinlex/edits.py).
// The guard here must match the core exactly (`review.override_problem`): an edit the core rejects silently falls back to the machine
// translation for that paragraph, so the app blocks it at save time. Case set cross-checked against Python: apps/desktop/scripts/gen-override-guard-cases.py (writes packages/contracts/fixtures/override-guard-cases.json).
import { z } from "zod";
import type { GlossaryRow } from "../pdf/glossary-csv";
import type { ParagraphMap } from "../pdf/parmap";
import {
  loadOverrides,
  loadUserGlossary,
  type OverrideItem,
  type OverridesFile,
  type ParagraphRecord,
  type RebuildBaseline,
  saveOverrides,
  saveUserGlossary,
  type UserTerm,
} from "../translate/sidecar";
import { type ListSnapshot, SidecarList } from "./sidecar-list";

// ---------- Guard (TS version of review.py: STRICT_RE, NUMBER_RE, SEPARATOR_RE, override_problem) ----------

/** Whitespace per Python's `str.isspace` (differs from JS `\s`: includes \x1c–\x1f and \x85, excludes ﻿). */
const PY_SPACE = "\\t\\n\\x0b\\x0c\\r\\x1c-\\x1f \\x85\\xa0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000";
const PY_STRIP_RE = new RegExp(`^[${PY_SPACE}]+|[${PY_SPACE}]+$`, "gu");
const PY_SPACES_RE = new RegExp(`[${PY_SPACE}]+`, "gu");

/** Python's `str.strip()`. */
export const pyStrip = (s: string): string => s.replace(PY_STRIP_RE, "");

// Python's `\d` (str) is every Unicode digit (Nd); `.` does not match a line break.
const STRICT_RE = /\{v?\p{Nd}+\}|\[\[[^\n]*?\]\]|%%[^\n]*?%%|<[^>]+>/gu;
const NUMBER_RE = /\p{Nd}+(?:[.,]\p{Nd}+)?/gu;
const SEPARATOR_RE = /(?<=\p{Nd})[.,](?=\p{Nd})/gu;

/** Placeholders and tags (`{v1}`, `<style id='2'>`, `[[…]]`, `%%…%%`) in order of appearance. */
export const tokensOf = (s: string): string[] => s.match(STRICT_RE) ?? [];

/** Positions `[from, to)` (UTF-16 units, like JS string indices) of each placeholder/tag in order; same rules as `tokensOf`. */
export function tokenRanges(s: string): { from: number; to: number; text: string }[] {
  return [...s.matchAll(STRICT_RE)].map((m) => ({ from: m.index, to: m.index + m[0].length, text: m[0] }));
}

// NFKC before counting digits, like the core's `override_problem`: full-width digits (４ in 「４章」) and normal ones (4 in "Chương 4") are the same.
const digitsOf = (s: string): string[] =>
  (s.replace(STRICT_RE, " ").normalize("NFKC").match(NUMBER_RE) ?? []).map((n) => n.replace(SEPARATOR_RE, ""));

function sameMultiset(a: string[], b: string[]): boolean {
  if (a.length !== b.length) return false;
  const x = [...a].sort();
  const y = [...b].sort();
  return x.every((v, i) => v === y[i]);
}

export const REASON_EMPTY = "bản dịch rỗng";
export const REASON_TOKENS = "placeholder hoặc thẻ khác chữ nguồn";
export const REASON_NUMBERS = "số khác chữ nguồn";

/**
 * The core's `override_problem`: null if the edit is usable, otherwise the reason (the core's exact text). Placeholders and tags must
 * stay exactly as in the source text; digits stay unchanged (decimal or thousands separators may change freely); the translation must not be empty.
 * `source` null: no source text to compare against yet (the core accepts it without checking).
 */
export function overrideProblem(source: string | null, text: string): string | null {
  if (!pyStrip(text)) return REASON_EMPTY;
  if (source === null) return null;
  if (!sameMultiset(tokensOf(text), tokensOf(source))) return REASON_TOKENS;
  if (!sameMultiset(digitsOf(text), digitsOf(source))) return REASON_NUMBERS;
  return null;
}

/** The core checks an edit after `strip()` (`edits.load_overrides`): the app checks it exactly the same way. */
export const editProblem = (srcRaw: string, translation: string): string | null => overrideProblem(srcRaw, pyStrip(translation));

/** Placeholders/tags missing and extra compared with the source text (counting occurrences), to tell the user before saving. */
export function tokenDiff(source: string, text: string): { missing: string[]; extra: string[] } {
  const left = new Map<string, number>();
  for (const t of tokensOf(source)) left.set(t, (left.get(t) ?? 0) + 1);
  const extra: string[] = [];
  for (const t of tokensOf(text)) {
    const n = left.get(t) ?? 0;
    if (n > 0) left.set(t, n - 1);
    else extra.push(t);
  }
  const missing = [...left.entries()].flatMap(([t, n]) => Array<string>(n).fill(t));
  return { missing, extra };
}

/**
 * Digits missing and extra compared with the source text, same rules as `overrideProblem` (numbers inside placeholders or tags are ignored, decimal
 * or thousands separators may change freely). Returns numbers exactly as written in the source text (missing) and in the edit (extra), to tell the user.
 */
export function numberDiff(source: string, text: string): { missing: string[]; extra: string[] } {
  const numbers = (s: string) =>
    (s.replace(STRICT_RE, " ").normalize("NFKC").match(NUMBER_RE) ?? []).map((raw) => ({ raw, key: raw.replace(SEPARATOR_RE, "") }));
  const left = new Map<string, string[]>();
  for (const n of numbers(source)) left.set(n.key, [...(left.get(n.key) ?? []), n.raw]);
  const extra: string[] = [];
  for (const n of numbers(text)) {
    const rest = left.get(n.key);
    if (rest?.length) rest.shift();
    else extra.push(n.raw);
  }
  return { missing: [...left.values()].flat(), extra };
}

// ---------- Glossary ----------

/** The core's `glossary.norm`: trim both ends, lowercase, collapse whitespace. Key for comparing terms. */
export const normTerm = (s: string): string => pyStrip(s).toLowerCase().replace(PY_SPACES_RE, " ");

export interface MergedTerm {
  /** Displayed source term (the user's if edited, like the core's effective table). */
  source: string;
  /** Translation in use (the user's if edited). */
  target: string;
  /** Translation from pass 0; null when the user added a new term. */
  base: string | null;
  /** The row exists in `glossary-user.csv`. */
  edited: boolean;
}

/** Merged table = pass 0's table with the user's rows overriding the same terms, new terms appended at the end (`edits.merge_glossary`). */
export function mergeGlossary(base: readonly GlossaryRow[], user: readonly UserTerm[]): MergedTerm[] {
  const rows = new Map<string, MergedTerm>();
  for (const r of base) {
    const source = pyStrip(r.source);
    const target = pyStrip(r.target);
    if (!source || !target) continue;
    rows.set(normTerm(source), { source, target, base: target, edited: false });
  }
  for (const u of user) {
    const key = normTerm(u.source);
    const old = rows.get(key);
    rows.set(key, { source: pyStrip(u.source), target: pyStrip(u.target), base: old?.base ?? null, edited: true });
  }
  return [...rows.values()];
}

/**
 * Set the translation of a term. If it equals pass 0's translation, drop the user's row (back to pass 0); otherwise add or
 * replace that row, keeping its position. Returns `null` when the translation or the term is empty (nothing changes).
 */
export function setTerm(user: readonly UserTerm[], base: readonly GlossaryRow[], source: string, target: string): UserTerm[] | null {
  const src = pyStrip(source);
  const tgt = pyStrip(target);
  if (!src || !tgt) return null;
  const key = normTerm(src);
  const baseRow = base.find((r) => normTerm(r.source) === key && pyStrip(r.target));
  const i = user.findIndex((u) => normTerm(u.source) === key);
  if (baseRow && pyStrip(baseRow.target) === tgt) return i < 0 ? [...user] : user.filter((_, j) => j !== i);
  const entry = { source: i >= 0 ? user[i].source : baseRow ? pyStrip(baseRow.source) : src, target: tgt };
  return i >= 0 ? user.map((u, j) => (j === i ? entry : u)) : [...user, entry];
}

/** Drop the user's row for a term: the table goes back to pass 0's translation (a term the user added disappears entirely). */
export const removeTerm = (user: readonly UserTerm[], source: string): UserTerm[] =>
  user.filter((u) => normTerm(u.source) !== normTerm(source));

/** Terms changed since the most recent successful run (`edits.changed_terms`): added, translation changed, or removed. */
export function changedTerms(current: readonly UserTerm[], applied: readonly UserTerm[] | null): string[] {
  const now = new Map(current.map((t) => [normTerm(t.source), t] as const));
  const before = new Map((applied ?? []).map((t) => [normTerm(t.source), t] as const));
  const changed = [...now].filter(([k, t]) => before.get(k)?.target !== t.target).map(([, t]) => t.source);
  const removed = [...before].filter(([k]) => !now.has(k)).map(([, t]) => t.source);
  return [...changed, ...removed];
}

// ---------- Changes not yet rebuilt ----------

export interface OverrideEntry {
  /** Paragraph id (key in overrides.json). */
  id: string;
  source_key: string;
  src_text: string;
  translation: string;
}

export interface PendingChanges {
  /** Paragraphs with a valid edit that the PDF does not have yet (`dst_raw` differs from the edit). */
  edited: string[];
  /** Paragraphs whose edit was dropped ("Khôi phục bản máy dịch") while the PDF still has the edited text: `dst_raw` differs from translation memory. */
  restored: string[];
  /** Terms changed since the most recent run. */
  terms: string[];
  total: number;
}

/**
 * Number of OTHER paragraphs in the map with the same `source_key` as `paragraph`. Edits are keyed by source text, so saving an edit for
 * this paragraph also changes those paragraphs (repeated captions, headings or footers).
 */
export function sameSourceCount(map: ParagraphMap | null, paragraph: ParagraphRecord): number {
  if (!map || !paragraph.source_key) return 0;
  return (map.bySourceKey.get(paragraph.source_key) ?? []).filter((p) => p.id !== paragraph.id).length;
}

/** Edits already checked against a paragraph's source text (an edit is replaced, never changed). */
const checked = new WeakMap<OverrideEntry, { source: string; refused: boolean }>();

/** The guard refuses edit `edit` for paragraph `p` (`editProblem`). */
export function refused(p: ParagraphRecord, edit: OverrideEntry): boolean {
  const known = checked.get(edit);
  if (known?.source === p.src_raw) return known.refused;
  const answer = editProblem(p.src_raw, edit.translation) !== null;
  checked.set(edit, { source: p.src_raw, refused: answer });
  return answer;
}

/** Whether an edit waits for a rebuild, per map and per edit: saving one edit of a book with thousands must not compare all of them again. */
const waiting = new WeakMap<ParagraphMap, WeakMap<OverrideEntry, boolean>>();

function waits(map: ParagraphMap, edit: OverrideEntry): boolean {
  let known = waiting.get(map);
  if (!known) waiting.set(map, (known = new WeakMap()));
  let answer = known.get(edit);
  if (answer === undefined) {
    const rows = map.bySourceKey.get(edit.source_key);
    // some paragraph of this source text does not carry the exact edit yet
    answer = !!rows && !refused(rows[0]!, edit) && rows.some((p) => pyStrip(edit.translation) !== pyStrip(p.dst_raw));
    known.set(edit, answer);
  }
  return answer;
}

/** Source texts none of whose paragraphs carries the machine translation, with their first paragraph; computed once per map and memory. */
const strayed = new WeakMap<ParagraphMap, { memory: object; list: { key: string; id: string }[] }>();

function notMachine(map: ParagraphMap, memory: NonNullable<RebuildBaseline["memory"]>): { key: string; id: string }[] {
  const known = strayed.get(map);
  if (known?.memory === memory) return known.list;
  const list: { key: string; id: string }[] = [];
  for (const [key, rows] of map.bySourceKey) {
    const machine = memory[key];
    // With the same source text, some paragraphs having different machine translations (two duplicate requests at the same time) is not a
    // user change: one paragraph matching memory is enough.
    if (typeof machine === "string" && rows.every((p) => pyStrip(machine) !== pyStrip(p.dst_raw))) list.push({ key, id: rows[0]!.id });
  }
  strayed.set(map, { memory, list });
  return list;
}

/**
 * Count changes not yet rebuilt, against the snapshot the core wrote on the most recent successful run:
 * - paragraph edits: compared with `dst_raw` of every paragraph with the same source text in the latest `paragraphs.json` (the core writes the exact edit there after applying it); edits blocked by the
 *   guard (file edited by hand) or with no paragraph left having that `source_key` are not counted, since a rebuild could not apply them either;
 * - just-restored paragraphs: paragraphs without an edit whose `dst_raw` differs from translation memory (the core does not write edits into memory);
 * - terms: `glossary-user.csv` against `glossary-user.applied.json`, exactly how the core picks the paragraphs to retranslate.
 */
export function pendingChanges(
  map: ParagraphMap | null,
  overrides: readonly OverrideEntry[],
  user: readonly UserTerm[],
  baseline: RebuildBaseline | null,
): PendingChanges {
  const edited = map ? overrides.filter((o) => waits(map, o)).map((o) => o.id) : [];
  const overridden = new Set(overrides.map((o) => o.source_key));
  const restored =
    map && baseline?.memory
      ? notMachine(map, baseline.memory)
          .filter((r) => !overridden.has(r.key))
          .map((r) => r.id)
      : [];
  const terms = baseline ? changedTerms(user, baseline.applied) : [];
  return { edited, restored, terms, total: edited.length + restored.length + terms.length };
}

/** Edits the core rejected on the most recent run that are still in overrides.json (paragraph id → reason). */
export function rejectedOverrides(
  rejected: readonly { id: string; reason: string }[] | undefined,
  overrides: readonly OverrideEntry[],
): Map<string, string> {
  const ids = new Set(overrides.map((o) => o.id));
  return new Map(
    (rejected ?? []).filter((r) => r && typeof r.id === "string" && ids.has(r.id)).map((r) => [r.id, String(r.reason)] as const),
  );
}

// ---------- Store ----------

/**
 * Data-salvage rules for one overrides.json item (the shape is the `OverrideItem` type generated from the schema; `satisfies` forces every field to have a
 * rule): a missing `source_key` or `translation` drops the item, a wrongly typed `src_text` becomes "" (only for people reading the file).
 */
const overrideSchema = z.object({
  source_key: z.string().min(1),
  translation: z.string(),
  src_text: z.string().catch(""),
} satisfies Record<keyof OverrideItem, z.ZodType>);

/** Validate overrides.json: `items` is a record keyed by paragraph id; malformed items are dropped. Never throws. */
export function sanitizeOverrides(raw: unknown): OverrideEntry[] {
  const items = raw && typeof raw === "object" ? (raw as Partial<OverridesFile>).items : undefined;
  if (!items || typeof items !== "object") return [];
  return Object.entries(items).flatMap(([id, item]) => {
    const parsed = id ? overrideSchema.safeParse(item) : null;
    return parsed?.success
      ? [{ id, source_key: parsed.data.source_key, src_text: parsed.data.src_text, translation: parsed.data.translation }]
      : [];
  });
}

export const overridesFile = (items: readonly OverrideEntry[]): OverridesFile => ({
  version: 1,
  items: Object.fromEntries(items.map((o) => [o.id, { source_key: o.source_key, src_text: o.src_text, translation: o.translation }])),
});

export interface OverridesIO {
  load(outDir: string): Promise<OverridesFile>;
  save(outDir: string, file: OverridesFile): Promise<void>;
}

/** Manual edits of a translation (`overrides.json`), bound to one `outDir`; writes are sequential and coalesced. */
export class OverridesStore extends SidecarList<OverrideEntry> {
  constructor(outDir: string, onError: (message: string) => void, io: OverridesIO = { load: loadOverrides, save: saveOverrides }) {
    super(
      {
        outDir,
        label: "bản sửa (overrides.json)",
        load: io.load,
        save: (dir, items) => io.save(dir, overridesFile(items)),
        sanitize: sanitizeOverrides,
        onError,
      },
      { status: "loading", items: [], error: null } as ListSnapshot<OverrideEntry>,
    );
  }

  get(id: string): OverrideEntry | null {
    return this.items.find((o) => o.id === id) ?? null;
  }

  /** Save the edit of paragraph `p`. Returns the reason if the guard refuses (nothing is saved), or null when accepted. */
  save(p: ParagraphRecord, translation: string): string | null {
    if (!p.source_key) return "Đoạn này chưa có khóa nối với lõi (bản dịch cũ); dịch lại để sửa được.";
    const problem = editProblem(p.src_raw, translation);
    if (problem) return problem;
    const entry: OverrideEntry = { id: p.id, source_key: p.source_key, src_text: p.src_text, translation };
    const ok = this.apply((items) => {
      const i = items.findIndex((o) => o.id === p.id);
      if (i >= 0 && items[i].translation === translation && items[i].source_key === p.source_key) return items;
      return i >= 0 ? items.map((o, j) => (j === i ? entry : o)) : [...items, entry];
    });
    return ok ? null : (this.snap.error ?? "Không lưu được bản sửa.");
  }

  /** "Khôi phục bản máy dịch" (restore machine translation): drop the paragraph's edit. */
  restore(id: string): boolean {
    return this.apply((items) => (items.some((o) => o.id === id) ? items.filter((o) => o.id !== id) : items));
  }

  /**
   * Undo dropping an edit: restore exactly the old item, even when the guard rejects it (a rejected edit is still text the user typed).
   * If the paragraph already has a different edit (the user just edited it again), do not overwrite; return false.
   */
  reinstate(entry: OverrideEntry): boolean {
    if (this.items.some((o) => o.id === entry.id)) return false;
    return this.apply((items) => (items.some((o) => o.id === entry.id) ? items : [...items, entry]));
  }
}

export interface UserGlossaryIO {
  load(outDir: string): Promise<UserTerm[]>;
  save(outDir: string, terms: UserTerm[]): Promise<void>;
}

const userTermSchema = z.object({ source: z.string(), target: z.string() });

/** Validate glossary-user.csv as read: trim whitespace like the core, drop rows with an empty side. Never throws. */
export const sanitizeUserTerms = (raw: unknown): UserTerm[] =>
  (Array.isArray(raw) ? raw : []).flatMap((item) => {
    const parsed = userTermSchema.safeParse(item);
    if (!parsed.success) return [];
    const source = pyStrip(parsed.data.source);
    const target = pyStrip(parsed.data.target);
    return source && target ? [{ source, target }] : [];
  });

/** Glossary terms the user edited or added (`glossary-user.csv`), bound to one `outDir`. */
export class UserGlossaryStore extends SidecarList<UserTerm> {
  constructor(outDir: string, onError: (message: string) => void, io: UserGlossaryIO = { load: loadUserGlossary, save: saveUserGlossary }) {
    super(
      { outDir, label: "thuật ngữ đã sửa (glossary-user.csv)", load: io.load, save: io.save, sanitize: sanitizeUserTerms, onError },
      { status: "loading", items: [], error: null },
    );
  }

  /** Set the translation of a term; returns false if the translation is empty or could not be saved. */
  setTarget(base: readonly GlossaryRow[], source: string, target: string): boolean {
    if (!setTerm(this.items, base, source, target)) return false;
    return this.apply((items) => {
      const next = setTerm(items, base, source, target);
      return !next || (next.length === items.length && next.every((t, i) => t.source === items[i].source && t.target === items[i].target))
        ? items
        : next;
    });
  }

  /** Drop the term's edit: back to pass 0's translation. */
  remove(source: string): boolean {
    return this.apply((items) => {
      const next = removeTerm(items, source);
      return next.length === items.length ? items : next;
    });
  }
}
