// The list of edits in the "Xem lại trước khi dựng lại" dialog, the number of paragraphs to retranslate and the estimate, and cancelling unchecked edits. Pure functions
// (except `cancelChanges`, which writes through the store); the paragraph selection rules are exactly the core's (`edits.pending_keys`).
import type { GlossaryRow } from "../pdf/glossary-csv";
import type { ParagraphMap } from "../pdf/parmap";
import {
  normTerm,
  type OverrideEntry,
  type OverridesStore,
  type PendingChanges,
  pyStrip,
  tokenRanges,
  type UserGlossaryStore,
} from "../state/edits";
import { contains, occurrence, searchable } from "../state/term-match";
import { type Estimate, type EstimateInput, estimateWords } from "../translate/estimate";
import type { ParagraphRecord, RebuildBaseline, UserTerm } from "../translate/sidecar";
import { tokenLabel } from "./token-editor";

/** The core's raw text (still with placeholders and tags) to readable text: drop style tags, show formulas like the edit box chips (`ƒ1`). */
export function readable(raw: string): string {
  let out = "";
  let at = 0;
  for (const t of tokenRanges(raw)) {
    out += raw.slice(at, t.from) + (t.text.startsWith("<") ? "" : tokenLabel(t.text));
    at = t.to;
  }
  return (out + raw.slice(at)).replace(/[ \t]{2,}/g, " ").trim();
}

/** "Trang 3 · đoạn 2": the paragraph's position among the paragraphs of the same page in the map. */
export function paragraphLabel(map: ParagraphMap | null, p: Pick<ParagraphRecord, "id" | "page">): string {
  const index = map?.file.paragraphs.filter((x) => x.page === p.page).findIndex((x) => x.id === p.id) ?? -1;
  return index >= 0 ? `Trang ${p.page} · đoạn ${index + 1}` : `Trang ${p.page}`;
}

/**
 * Glossary terms to list for a paragraph; the user's terms win over the extracted ones. Takes the readable source text (`src_text`), which has the
 * characters of formulas. Only terms that are words of the text: "actor" is not listed for "factor", even though the core counts it (`contains`).
 */
export function termsIn(srcText: string, base: readonly UserTerm[], user: readonly UserTerm[]): UserTerm[] {
  const text = searchable(srcText);
  return [...byNorm([...base, ...user]).values()].filter((t) => occurrence(t.source, text) === "word");
}

/** One edited paragraph: "old → new" from the text currently in the PDF and the text it will have after the rebuild. */
export interface ParagraphItem {
  kind: "paragraph";
  key: string;
  paragraph: ParagraphRecord;
  /** Item key in overrides.json (edited paragraph); for a paragraph reverted to machine translation it is the paragraph id. */
  overrideId: string;
  /** Text currently in the PDF. */
  before: string;
  /** Text after the rebuild; null when the machine translation is unknown (translation memory broken). */
  after: string | null;
  /** Paragraph whose edit was dropped ("Về bản máy dịch"). */
  restore: boolean;
}

/** One glossary term changed since the most recent run. */
export interface TermItem {
  kind: "term";
  key: string;
  source: string;
  change: "added" | "changed" | "reverted" | "removed";
  /** Translation the previous run used; null when the term was newly added. */
  before: string | null;
  /** Translation that will be used; null when an added term was deleted. */
  after: string | null;
}

export type RebuildItem = ParagraphItem | TermItem;

const byNorm = (rows: readonly UserTerm[]) => new Map(rows.map((t) => [normTerm(t.source), t] as const));

/** Items of the preview dialog, from `pendingChanges`: paragraphs by page and map order, then glossary terms. */
export function rebuildItems(
  map: ParagraphMap | null,
  pending: PendingChanges,
  overrides: readonly OverrideEntry[],
  user: readonly UserTerm[],
  baseline: RebuildBaseline | null,
  base: readonly GlossaryRow[] | null,
): RebuildItem[] {
  if (!map) return [];
  const order = new Map(map.file.paragraphs.map((p, i) => [p.id, i] as const));
  const firstOf = (key: string) => map.file.paragraphs.find((p) => p.source_key === key) ?? null;
  const paragraphs: ParagraphItem[] = [];
  for (const id of pending.edited) {
    const o = overrides.find((x) => x.id === id);
    const p = o ? (map.byId(o.id) ?? firstOf(o.source_key)) : null;
    if (o && p)
      paragraphs.push({
        kind: "paragraph",
        key: `o:${o.id}`,
        paragraph: p,
        overrideId: o.id,
        before: p.dst_raw,
        after: o.translation,
        restore: false,
      });
  }
  for (const id of pending.restored) {
    const p = map.byId(id);
    const machine = p ? baseline?.memory?.[p.source_key] : undefined;
    if (p)
      paragraphs.push({
        kind: "paragraph",
        key: `r:${p.id}`,
        paragraph: p,
        overrideId: p.id,
        before: p.dst_raw,
        after: typeof machine === "string" ? machine : null,
        restore: true,
      });
  }
  paragraphs.sort((a, b) => a.paragraph.page - b.paragraph.page || (order.get(a.paragraph.id) ?? 0) - (order.get(b.paragraph.id) ?? 0));
  const now = byNorm(user);
  const applied = byNorm(baseline?.applied ?? []);
  const lot0 = new Map((base ?? []).map((r) => [normTerm(r.source), pyStrip(r.target)] as const));
  const terms: TermItem[] = pending.terms.map((source) => {
    const k = normTerm(source);
    const cur = now.get(k);
    const old = applied.get(k);
    const machine = lot0.get(k) || null;
    const item = { kind: "term" as const, key: `t:${k}`, source: cur?.source ?? old?.source ?? source };
    if (cur)
      return {
        ...item,
        change: old || machine ? ("changed" as const) : ("added" as const),
        before: old?.target ?? machine,
        after: cur.target,
      };
    return { ...item, change: machine ? ("reverted" as const) : ("removed" as const), before: old?.target ?? null, after: machine };
  });
  return [...paragraphs, ...terms];
}

/** Number of paragraphs to retranslate for the checked items, per the paragraph map, and the cost and time estimate of the LLM part. */
export interface RebuildSummary {
  /** Paragraphs (in the map) that will change: every paragraph with the same source text as an edited one, and paragraphs whose source text contains a changed term. */
  paragraphs: number;
  /** Paragraphs that apply a manual edit or revert to machine translation (no LLM call). */
  applied: number;
  /** Paragraphs containing a changed term without a manual edit: the core calls the LLM again. */
  llm: number;
  /** Estimate for the characters of the paragraphs that call the LLM again; null when no paragraph calls the LLM. */
  estimate: Estimate | null;
}

/**
 * Summarize the checked items. Paragraphs containing a term: the ones the core translates again (`contains` is the rule of its
 * `TranslationMemory.drop_matching`). Paragraphs with a valid manual edit use the edit in the core, with no LLM call. Characters are counted once per
 * source text (the translation memory returns duplicate paragraphs).
 */
export function summarize(
  map: ParagraphMap | null,
  selected: readonly RebuildItem[],
  overrides: readonly OverrideEntry[],
  input: Pick<EstimateInput, "history" | "model" | "review">,
): RebuildSummary {
  const rows = map?.file.paragraphs ?? [];
  const appliedKeys = new Set(selected.flatMap((i) => (i.kind === "paragraph" ? [i.paragraph.source_key] : [])));
  const terms = selected.flatMap((i) => (i.kind === "term" ? [i.source] : []));
  const overridden = new Set(overrides.map((o) => o.source_key));
  const termKeys = new Set(rows.filter((p) => contains(p.src_raw, terms)).map((p) => p.source_key));
  const llmKeys = new Set([...termKeys].filter((k) => !overridden.has(k) && !appliedKeys.has(k)));
  const llmRows = rows.filter((p) => llmKeys.has(p.source_key));
  const chars = [...llmKeys].reduce((n, k) => n + (rows.find((p) => p.source_key === k)?.src_text.length ?? 0), 0);
  return {
    paragraphs: rows.filter((p) => appliedKeys.has(p.source_key) || termKeys.has(p.source_key)).length,
    applied: rows.filter((p) => appliedKeys.has(p.source_key)).length,
    llm: llmRows.length,
    estimate: llmRows.length ? estimateWords(new Set(llmRows.map((p) => p.page)).size, { chars, imagePages: 0 }, input) : null,
  };
}

export interface CancelStores {
  overrides: Pick<OverridesStore, "get" | "save" | "restore" | "reinstate">;
  glossary: Pick<UserGlossaryStore, "items" | "setTarget" | "remove">;
}

/**
 * Cancel the edits of unchecked items, bringing each item back to exactly the text currently in the PDF: for an edited paragraph drop the edit (if the PDF carries an older edit,
 * restore that one), for a paragraph reverted to machine translation restore the edited text that is in the PDF, for a term go back to the translation the previous run used. Returns an Undo function
 * (true when everything could be restored); null when no item could be cancelled.
 */
export function cancelChanges(
  items: readonly RebuildItem[],
  stores: CancelStores,
  baseline: RebuildBaseline | null,
  base: readonly GlossaryRow[] | null,
): (() => boolean) | null {
  const rows = base ?? [];
  const undos: (() => boolean)[] = [];
  const applied = byNorm(baseline?.applied ?? []);
  for (const item of items) {
    if (item.kind === "paragraph") {
      const p = item.paragraph;
      if (item.restore) {
        if (stores.overrides.save(p, p.dst_raw) === null) undos.push(() => stores.overrides.restore(p.id));
        continue;
      }
      const entry = stores.overrides.get(item.overrideId);
      if (!entry || !stores.overrides.restore(item.overrideId)) continue;
      const machine = baseline?.memory?.[p.source_key];
      // the PDF carries an edit applied earlier (different from the machine translation): keep that one
      const older = typeof machine === "string" && pyStrip(machine) !== pyStrip(p.dst_raw) && stores.overrides.save(p, p.dst_raw) === null;
      undos.push(() => (!older || stores.overrides.restore(p.id)) && stores.overrides.reinstate(entry));
      continue;
    }
    const k = normTerm(item.source);
    const cur = stores.glossary.items.find((t) => normTerm(t.source) === k) ?? null;
    const old = applied.get(k) ?? null;
    const ok = old ? stores.glossary.setTarget(rows, old.source, old.target) : stores.glossary.remove(item.source);
    if (ok) undos.push(() => (cur ? stores.glossary.setTarget(rows, cur.source, cur.target) : stores.glossary.remove(item.source)));
  }
  if (!undos.length) return null;
  return () => undos.reduceRight((all, undo) => undo() && all, true);
}
