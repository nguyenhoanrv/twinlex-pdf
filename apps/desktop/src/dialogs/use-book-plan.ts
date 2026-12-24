// Data for a book's Translate dialog: chapters (from the original's table of contents in the left pane), character count per page (counted with pdf.js
// on the original), sets of translated and pending pages. Everything is tied to the open document: when the document changes, or reloads after an append or
// rebuild, chapters and character counts are recomputed.

import type { PDFDocumentProxy } from "pdfjs-dist";
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { buildChapters, type Chapter } from "../pdf/chapters";
import { loadOutline } from "../pdf/outline";
import { emptySet, type PageSet, parseSpec, union } from "../pdf/page-set";
import type { Reader } from "../pdf/reader";
import { pendingPagesFor, type QueueState } from "../state/queue";
import type { Translation } from "../state/store";
import type { Segment } from "../translate/client";
import { type Detection, detectPages, NO_COUNTS, type ScriptCounts, scriptCounts } from "../translate/source-lang";

export interface BookView {
  /** Page count of the original; 0 when nothing is open. */
  numPages: number;
  chapters: Chapter[];
  /** Pages already translated (the open translation) and pages already in the queue. */
  translated: PageSet;
  queued: PageSet;
  segments: Segment[];
  /** Character count of a page (1-based) from the app's single counter; null while not counted yet. */
  chars(page: number): number | null;
  /** Request character counts for these pages (pages already counted are skipped). */
  request(pages: PageSet): void;
  /** Changes whenever more counts arrive, so the UI recomputes the estimate. */
  version: number;
  /** Source language guessed from the pdf.js text of the counted pages (same rules as the core); `lang` is null when there is not enough text. */
  detected: Detection;
}

export const COUNT_CONCURRENCY = 6;

/** Character count of a page: total length of the text items pdf.js reads (the app's single counter for estimates). */
export async function countPage(doc: PDFDocumentProxy, page: number): Promise<number> {
  return (await countPageText(doc, page)).chars;
}

/** Character count of a page together with counts per script (kana, kanji, Latin) on that same text, to guess the source language without rereading the page. */
export async function countPageText(doc: PDFDocumentProxy, page: number): Promise<{ chars: number; script: ScriptCounts }> {
  const content = await (await doc.getPage(page)).getTextContent();
  const text = content.items.map((item) => ("str" in item ? item.str : "")).join("");
  return { chars: content.items.reduce((n, item) => n + ("str" in item ? item.str.length : 0), 0), script: scriptCounts(text) };
}

export function useBookPlan(reader: Reader | null, translation: Translation | null, queue: QueueState, pdf: string | null): BookView {
  const snap = useSyncExternalStore(reader?.subscribe ?? NO_SUBSCRIBE, reader?.getSnapshot ?? NO_SNAPSHOT);
  const doc = reader?.left.doc ?? null;
  const numPages = doc ? snap.pages || doc.numPages : 0;
  const stamp = `${translation?.result.out_dir ?? ""}#${translation?.date ?? ""}`;

  const [chapters, setChapters] = useState<Chapter[]>([]);
  useEffect(() => {
    let stale = false;
    setChapters([]);
    if (doc) {
      void loadOutline(doc)
        .then((outline) => stale || setChapters(buildChapters(outline, doc.numPages)))
        .catch((error) => console.warn("Không đọc được mục lục của bản gốc:", error));
    }
    return () => {
      stale = true;
    };
  }, [doc, snap.docs, stamp]);

  // Cache of character counts per page, for the current document and translation.
  const cache = useRef({
    key: "",
    doc: null as PDFDocumentProxy | null,
    counts: new Map<number, number>(),
    scripts: new Map<number, ScriptCounts>(),
    pending: new Set<number>(),
  });
  const [version, setVersion] = useState(0);
  if (cache.current.doc !== doc || cache.current.key !== stamp)
    cache.current = { key: stamp, doc, counts: new Map(), scripts: new Map(), pending: new Set() };

  const request = useCallback(
    (pages: PageSet) => {
      const state = cache.current;
      if (!state.doc) return;
      const wanted: number[] = [];
      for (const [a, b] of pages) for (let p = a; p <= b; p++) if (!state.counts.has(p) && !state.pending.has(p)) wanted.push(p);
      if (!wanted.length) return;
      wanted.forEach((p) => state.pending.add(p));
      const target = state.doc;
      let next = 0;
      const worker = async () => {
        while (next < wanted.length && cache.current === state) {
          const page = wanted[next++];
          try {
            const counted = await countPageText(target, page);
            state.scripts.set(page, counted.script);
            state.counts.set(page, counted.chars);
          } catch {
            state.counts.set(page, 0); // page with no readable text: counted as an image page
          }
          state.pending.delete(page);
          if (next % 10 === 0) setVersion((v) => v + 1);
        }
      };
      void Promise.all(Array.from({ length: Math.min(COUNT_CONCURRENCY, wanted.length) }, worker)).then(
        () => cache.current === state && setVersion((v) => v + 1),
      );
    },
    // cache.current changes with doc and stamp
    [doc, stamp],
  );

  const translated = useMemo<PageSet>(() => {
    if (!translation || !numPages) return emptySet;
    try {
      return parseSpec(translation.result.pages ?? null, numPages);
    } catch {
      return emptySet;
    }
  }, [translation, numPages]);

  const queued = useMemo<PageSet>(() => {
    if (!pdf || !numPages) return emptySet;
    return pendingPagesFor(queue, pdf).reduce<PageSet>((acc, job) => {
      try {
        return union(acc, parseSpec(job.pages, numPages));
      } catch {
        return acc;
      }
    }, emptySet);
  }, [queue, pdf, numPages]);

  const chars = useCallback((page: number) => cache.current.counts.get(page) ?? null, [version, doc, stamp]);

  const detected = useMemo(
    () =>
      detectPages(
        [...cache.current.counts]
          .sort(([a], [b]) => a - b)
          .map(([page, n]) => ({ chars: n, script: cache.current.scripts.get(page) ?? NO_COUNTS })),
      ),
    // cache.current changes with doc and stamp; `version` changes when more counts arrive
    [version, doc, stamp],
  );

  return useMemo(
    () => ({ numPages, chapters, translated, queued, segments: translation?.result.segments ?? [], chars, request, version, detected }),
    [numPages, chapters, translated, queued, translation, chars, request, version, detected],
  );
}

const NO_SUBSCRIBE = () => () => undefined;
const EMPTY_SNAPSHOT = { page: 0, pages: 0, scale: 1, syncOn: true, docs: 0 };
const NO_SNAPSHOT = () => EMPTY_SNAPSHOT;
