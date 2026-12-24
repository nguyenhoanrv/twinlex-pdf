// Files next to a translation that the app writes (`<name>-vi/`). The webview has no write permission: every write goes through typed Rust commands
// (apps/desktop/src-tauri/src/sidecar_files.rs) with fixed file names, a known `out_dir`, and atomic writes.
// The format contracts live in packages/contracts/schema/ (notes, chat, overrides, paragraphs, review, runs). The types here are generated
// from it (@twinlex/contracts) under their old names; handling of corrupt data is still hand-written in state/{notes,chat,edits}.ts and pdf/parmap.ts.
import { invoke } from "@tauri-apps/api/core";
import type * as chat from "@twinlex/contracts/chat";
import type * as notes from "@twinlex/contracts/notes";
import type * as overrides from "@twinlex/contracts/overrides";
import type * as paragraphs from "@twinlex/contracts/paragraphs";
import type * as review from "@twinlex/contracts/review";
import type * as runs from "@twinlex/contracts/runs";
import type { PassName, PassUsage, RunTiming } from "./client";

/** Rectangle normalized to 0..1 against the page viewport (origin top left): [x0, y0, x1, y1]. */
export type Box = notes.Box4;

/** Four highlight colors: yellow is a key point, blue needs another look, red is a mistranslation, green is a reminder (the core exports annotations in exactly these colors). */
export type HighlightColor = notes.HighlightColor;
/** Colors at runtime (zod of `sanitizeNotes`, the palette); a test checks this list matches the schema's `enum`. */
export const HIGHLIGHT_COLORS = ["yellow", "blue", "red", "green"] as const satisfies readonly HighlightColor[];

/** `text` and `offset`: the selected text and its position within the paragraph text, to re-anchor after a rebuild. */
export type Highlight = notes.Highlight;

/** The app only writes version 2. */
export type NotesFile = notes.NotesFile & { version: 2 };

export type ChatEntry = chat.ChatEntry;
export type ChatCitation = chat.ChatCitation;
export type ChatScope = chat.ChatScope;
/** The app only writes version 2 (Rust upgrades a version 1 file on read). */
export type ChatFile = chat.ChatFile & { version: 2 };

export type OverrideItem = overrides.OverrideItem;
/** The app only writes version 1. */
export type OverridesFile = overrides.OverridesFile & { version: 1 };

/** One row of `glossary-user.csv` (it is CSV so it is not in the contracts package). */
export interface UserTerm {
  source: string;
  target: string;
}

const empty = {
  notes: (): NotesFile => ({ version: 2, highlights: [] }),
  chat: (): ChatFile => ({ version: 2, messages: [] }),
  overrides: (): OverridesFile => ({ version: 1, items: {} }),
};

export { empty as emptySidecar };

/** A missing file returns an empty one. A corrupt file: Rust reports an error (it does not overwrite a user file it could not open). */
export const loadNotes = (outDir: string) => invoke<NotesFile>("load_notes", { outDir });
export const saveNotes = (outDir: string, notes: NotesFile) => invoke<void>("save_notes", { outDir, notes });
export const loadChat = (outDir: string) => invoke<ChatFile>("load_chat", { outDir });
export const saveChat = (outDir: string, chat: ChatFile) => invoke<void>("save_chat", { outDir, chat });
export const loadOverrides = (outDir: string) => invoke<OverridesFile>("load_overrides", { outDir });
export const saveOverrides = (outDir: string, overrides: OverridesFile) => invoke<void>("save_overrides", { outDir, overrides });
export const loadUserGlossary = (outDir: string) => invoke<UserTerm[]>("load_user_glossary", { outDir });
export const saveUserGlossary = (outDir: string, terms: UserTerm[]) => invoke<void>("save_user_glossary", { outDir, terms });

/** Reads the core's paragraph map `paragraphs.json` (read-only); null when the core could not build the map (`paragraph_map_error`). */
export type ParagraphRecord = paragraphs.ParagraphRecord;

/**
 * Paragraph map as returned by `parseParagraphMap`: version 1, without the core's `generator`. `book_rev` is the commit count of a book
 * translated in parts (same value as `result.json` when both files belong to the same commit); 0 when missing.
 */
export type ParagraphMapFile = Omit<paragraphs.ParagraphMapFile, "version" | "generator"> & { version: 1 };

export const loadParagraphMap = (outDir: string) => invoke<ParagraphMapFile | null>("load_paragraph_map", { outDir });

/** What the core applied in the last successful run, to count changes not yet rebuilt (read-only). */
export interface RebuildBaseline {
  /** `glossary-user.applied.json`; null when missing or corrupt (the core treats it as empty). */
  applied: UserTerm[] | null;
  /** `translations.json`: source_key → machine translation; null when missing or corrupt. */
  memory: Record<string, string> | null;
}

export const loadRebuildBaseline = (outDir: string) => invoke<RebuildBaseline>("load_rebuild_baseline", { outDir });

/**
 * A place the review pass changed (`changed`) or the guard rejected (`rejected`), from `review.jsonl`. Rust only returns lines from the runs
 * in `result.run_ids`, and one newest line per `source_key`.
 */
export type ReviewEntry = review.ReviewEntry;

export const loadReview = (outDir: string) => invoke<ReviewEntry[]>("load_review", { outDir });

/**
 * One line of `runs.jsonl` with its document (`pdf`, `out_dir`: only in the `list_run_stats` IPC, not in the file).
 * Rust always sends `model`, `review_model` (null when the review pass is off) and `cost_usd` (null when some pass has an unknown price), so here they
 * are required even though the schema allows them to be absent; `usage` and `timing` keep their known-key types as before.
 */
export type RunRecord = Omit<runs.RunRecord, "model" | "review_model" | "cost_usd" | "usage" | "timing"> & {
  pdf: string;
  out_dir: string;
  model: string | null;
  review_model: string | null;
  cost_usd: number | null;
  usage: Record<PassName, PassUsage>;
  timing: RunTiming & Record<string, number | null>;
};

export interface RunStats {
  runs: RunRecord[];
  /** Number of documents whose runs.jsonl could not be read. */
  skipped: number;
}

/** All runs of the documents in the Library (Rust reads runs.jsonl, cached by mtime). */
export const listRunStats = () => invoke<RunStats>("list_run_stats");
