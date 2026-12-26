import { readFile } from "@tauri-apps/plugin-fs";
import { useEffect, useRef, useState } from "react";
import { Reader } from "../pdf/reader";
import type { NarrowPane } from "../shell/title-bar";
import type { QueueJob } from "../state/queue";
import { useAppState, useDispatch } from "../state/store";
import { baseName } from "../translate/client";
import { sourceLangOf } from "../translate/source-lang";
import { PageBackdrop } from "./page-backdrop";
import { PaneHead, translationDetail } from "./pane-head";
import { announceResume, resumePageOf, usePageReport } from "./resume-reading";
import { type Solo, SplitView } from "./split-view";
import { TranslatedPaneState, translatedPaneViewOf } from "./translated-pane-state";
import { translationTag } from "./use-reading";

interface Props {
  onReader: (reader: Reader | null) => void;
  /** Narrow window: only the `pane` pane is shown. */
  narrow: boolean;
  pane: NarrowPane;
  onPane(pane: NarrowPane): void;
  /** Show one side alone in a wide window (the caller already ignores it in a narrow window). */
  solo: Solo;
  onSolo(solo: Solo): void;
  /** Focus mode: pane headers fade out. */
  focus?: boolean;
  /** The current page of the original changed (written to the Library). */
  onReportPage(page: number): void;
  /** Translation pane with no translation yet: open the Translate dialog, retry a failed job, open Settings, view the log. */
  onTranslate(): void;
  onRetry(id: string, model?: string): void;
  onOpenSettings(): void;
  onShowLog(job: QueueJob): void;
}

/**
 * Two panes (original and translation) with synchronized scrolling, each with a header. Without a translation the translation pane
 * shows the status (not translated, translating, queued, failed).
 */
export function Panes({
  onReader,
  narrow,
  pane,
  onPane,
  solo,
  onSolo,
  focus = false,
  onReportPage,
  onTranslate,
  onRetry,
  onOpenSettings,
  onShowLog,
}: Props) {
  const state = useAppState();
  const { doc, translation, recents } = state;
  const dispatch = useDispatch();
  const leftEl = useRef<HTMLDivElement>(null);
  const rightEl = useRef<HTMLDivElement>(null);
  const reader = useRef<Reader | null>(null);
  const [mounted, setMounted] = useState<Reader | null>(null);
  /** The left pane finished opening the original (including the jump to the previously read page): only from now on is the current page recorded. */
  const [sourceReady, setSourceReady] = useState(false);
  /** Document already checked for "resume reading" (only once per document open). */
  const resumedDoc = useRef<string | null>(null);
  const recentsRef = useRef(recents);
  recentsRef.current = recents;

  const leftPath = doc?.path ?? null;
  const rightPath = translation?.mono ?? null;
  // A re-translation overwrites the same file name: the translation date is part of the tag so the pane reopens the new file
  // (the original needs no reopen).
  const rightTag = rightPath ? translationTag(rightPath, translation?.date) : null;

  // biome-ignore lint/correctness/useExhaustiveDependencies: onReader is a stable setter from App
  useEffect(() => {
    if (!leftEl.current || !rightEl.current) return;
    const r = new Reader(leftEl.current, rightEl.current);
    reader.current = r;
    setMounted(r);
    onReader(r);
    return () => {
      r.destroy();
      reader.current = null;
      setMounted(null);
      onReader(null);
    };
  }, []);

  const paneView = translatedPaneViewOf(state);
  const single = narrow;
  /** When only one pane is visible (narrow window or solo view): that pane; with two panes, "src". */
  const oneShown = single || solo !== null;
  const shown: NarrowPane = single ? pane : (solo ?? "src");

  // A pane's width changed (dragging the divider, opening the sidebar, Focus, resizing the window): each pane refits to its own width.
  // Coalesce consecutive changes.
  useEffect(() => {
    if (typeof ResizeObserver === "undefined" || !leftEl.current || !rightEl.current) return;
    let timer = 0;
    const observer = new ResizeObserver(() => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => void reader.current?.relayout(), 120);
    });
    // the frame around the scrolling element: that element also changes width when its scrollbar hides (while a dialog is open), and refitting
    // then drew every visible page again
    for (const el of [leftEl.current, rightEl.current]) observer.observe(el.parentElement ?? el);
    return () => {
      observer.disconnect();
      window.clearTimeout(timer);
    };
  }, []);

  // Single pane (including returning to two panes from translation-only): switching panes brings the new pane to the position being
  // read in the old one (even with synchronized scrolling off).
  // Not when going from two panes to one side: both panes are visible, the chosen pane keeps its own position.
  const lastShown = useRef({ shown, one: oneShown });
  useEffect(() => {
    const r = reader.current;
    const from = lastShown.current;
    lastShown.current = { shown, one: oneShown };
    if (!r || !from.one || from.shown === shown || !r.left.doc || !r.right.doc) return;
    const [leader, follower] = shown === "dst" ? [r.left, r.right] : [r.right, r.left];
    r.sync.align(leader, follower);
  }, [shown, oneShown]);

  // Single pane: jumping to a highlight on the hidden side (notes list) switches to that side.
  const onPaneRef = useRef(single ? onPane : onSolo);
  onPaneRef.current = single ? onPane : onSolo;
  useEffect(() => {
    const r = reader.current;
    if (!r || !oneShown) return;
    return r.overlay.onJump((side) => onPaneRef.current(side));
  }, [oneShown]);

  const read = async (path: string | null) => (path ? await readFile(path) : null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: doc is leftPath; recents are read through a ref and are not a reason to reopen the file
  useEffect(() => {
    const r = reader.current;
    if (!r) return;
    let current = true;
    // first open of the document: go to the previously read page
    const resume = doc && resumedDoc.current !== doc.path ? resumePageOf(recentsRef.current, doc.path) : null;
    if (doc) resumedDoc.current = doc.path;
    setSourceReady(false);
    void (async () => {
      try {
        const bytes = await read(leftPath);
        if (!current) return;
        await r.openLeft(bytes, resume);
        if (!current) return;
        if (resume && r.left.viewer.currentPageNumber === resume) announceResume(resume, () => r.goToPage(1));
        setSourceReady(!!bytes);
      } catch (error) {
        if (current) dispatch({ type: "set_error", message: `Không mở được ${leftPath}: ${String(error)}` });
      }
    })();
    return () => {
      current = false;
    };
  }, [leftPath, dispatch]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: rightTag already includes rightPath
  useEffect(() => {
    const r = reader.current;
    if (!r) return;
    let current = true;
    // a rebuild: the text of the edits stays over the old pages until the new ones are open
    const release = r.isNewVersion(rightTag) ? r.overlay.holdTranslation() : null;
    void (async () => {
      try {
        const bytes = await read(rightPath);
        if (!current) return;
        await r.openRight(bytes, rightTag);
      } catch (error) {
        if (current) dispatch({ type: "set_error", message: `Không mở được ${rightPath}: ${String(error)}` });
      } finally {
        release?.();
      }
    })();
    return () => {
      current = false;
    };
  }, [rightTag, dispatch]);

  usePageReport(mounted, sourceReady, onReportPage);

  const detailOf = (side: NarrowPane) =>
    side === "src" ? (doc ? baseName(doc.path) : null) : translation ? translationDetail(translation.result.model, translation.date) : null;

  const section = (side: NarrowPane, ref: React.RefObject<HTMLDivElement | null>, label: string) => (
    <section className="group/pane flex h-full min-w-0 flex-col bg-desk" aria-label={label} inert={oneShown && shown !== side}>
      <PaneHead side={side} single={single} detail={detailOf(side)} focus={focus} sourceLang={sourceLangOf(translation?.result)} />
      <div className="relative min-h-0 flex-1">
        <div className="absolute inset-0 overflow-auto" data-pane-scroll={side} ref={ref} />
        {side === "dst" && paneView && (
          <div className="absolute inset-0 bg-desk">
            {doc && <PageBackdrop reader={mounted} pdf={doc.path} title={baseName(doc.path)} />}
            <div className="relative h-full overflow-auto">
              <TranslatedPaneState
                view={paneView}
                settingsModel={state.settings.model}
                onTranslate={onTranslate}
                onRetry={onRetry}
                onOpenSettings={onOpenSettings}
                onShowLog={onShowLog}
              />
            </div>
          </div>
        )}
      </div>
    </section>
  );

  return (
    <SplitView
      narrow={narrow}
      pane={shown}
      solo={solo}
      onSwipe={(direction) => onPane(direction === "next" ? "dst" : "src")}
      left={section("src", leftEl, "Bản gốc")}
      right={section("dst", rightEl, "Bản dịch")}
    />
  );
}
