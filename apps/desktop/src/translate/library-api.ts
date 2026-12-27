// The commands that read or write across the whole library (`library_notes.rs`, `library_search.rs`, `save_copy.rs`).
import { invoke } from "@tauri-apps/api/core";
import type { Highlight } from "./sidecar";

export interface DocNotes {
  pdf: string;
  out_dir: string;
  highlights: Highlight[];
  /** Why the notes of this document cannot be read; `highlights` is then empty. */
  error: string | null;
}

export interface SearchHit {
  pdf: string;
  page: number;
  paragraph_id: string;
  side: "src" | "dst";
  before: string;
  hit: string;
  after: string;
}

export const listAllNotes = () => invoke<DocNotes[]>("list_all_notes");
export const searchLibrary = (query: string, limit: number) => invoke<SearchHit[]>("search_library", { query, limit });
export const saveTranslationCopy = (outDir: string, dest: string) => invoke<string>("save_translation_copy", { outDir, dest });
export const saveGlossaryCsv = (outDir: string, dest: string, csv: string) => invoke<string>("save_glossary_csv", { outDir, dest, csv });
