import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useCallback, useEffect, useRef, useState } from "react";
import { useMediaQuery } from "@/hooks/use-media-query";
import { useAppDialogs } from "../dialogs/app-dialogs";
import { useEditDialogs } from "../dialogs/edit-dialogs";
import { useSaveCopy } from "../dialogs/save-copy";
import { useBookPlan } from "../dialogs/use-book-plan";
import { docView, type LibraryFilter, matchesFilter } from "../library/library-model";
import { LibraryScreen } from "../library/library-screen";
import { NotebookScreen } from "../notebook/notebook-screen";
import { useAllNotes } from "../notebook/use-all-notes";
import { CommandPalette } from "../palette/command-palette";
import { commandsOf } from "../palette/commands";
import { chapterOf } from "../pdf/chapters";
import { has } from "../pdf/page-set";
import type { Reader } from "../pdf/reader";
import { QueueScreen } from "../queue/queue-screen";
import { useJobToasts } from "../queue/use-job-toasts";
import { ReaderScreen } from "../reader/reader-screen";
import { ChatRuntimeHost, type ChatThread } from "../reader/sidebar/chat-runtime";
import { type Solo, toggleSolo } from "../reader/split-view";
import { useGoTo } from "../reader/use-go-to";
import { useReading } from "../reader/use-reading";
import type { Controller } from "../state/controller";
import { activeJob } from "../state/queue";
import { DispatchContext, docJob, docWaiting, StateContext } from "../state/store";
import { toasts } from "../state/toasts";
import { StatsScreen } from "../stats/stats-screen";
import { onAppMenu } from "../translate/client";
import { useUpdateCheck } from "../update/update-context";
import type { UpdateActions } from "../update/use-app-update";
import { AppSidebar, type View } from "./app-sidebar";
import { LogDialog, type LogSnapshot } from "./log-dialog";
import { QueueMini } from "./queue-mini";
import { dialogOpen, escapeStep, useShortcuts } from "./shortcuts";
import { ShortcutsDialog } from "./shortcuts-dialog";
import { linkOffReason, StatusButton, statusOf } from "./status-button";
import { type NarrowPane, ReaderTitleBar } from "./title-bar";
import { useNoticeToasts } from "./use-notice-toasts";
import { DragStrip, useWindowButtons } from "./window-chrome";

/** The screen currently shown; App picks it from state. */
export type Screen = View | "reader";

/**
 * App breakpoints of the redesign, written with the Tailwind prefix `max-[…px]:` (width below the value):
 * 1180 hides the document name subline; 1024 hides the zoom group; 900 hides the document name and
 * the sidebar overlays the page; 760 is single-pane, the Translate and status buttons become icon-only; 560 hides Focus and Open PDF
 * becomes icon-only. Only the 760 breakpoint (single pane) is needed in JS here.
 */
const NARROW_QUERY = "(max-width: 759.98px)";
/** The swipe hint in single-pane mode is only shown the first time (persisted across app launches). */
const SWIPE_HINT_KEY = "twinlex.swipe-hint-shown";

function swipeHintShown(): boolean {
  try {
    if (window.localStorage.getItem(SWIPE_HINT_KEY)) return true;
    window.localStorage.setItem(SWIPE_HINT_KEY, "1");
  } catch {
    // localStorage is unavailable: still show the hint (once per app launch)
  }
  return false;
}

/** Drag and drop PDFs onto the window: `onDrop` receives the list of paths; returns the dragging state to show the overlay. */
function useFileDrop(onDrop: (paths: string[]) => void): boolean {
  const [dragging, setDragging] = useState(false);
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        setDragging(payload.type === "enter" || payload.type === "over");
        if (payload.type === "drop") onDrop(payload.paths);
      })
      .then((fn) => (disposed ? fn() : (unlisten = fn)))
      .catch((error) => console.warn("Không nghe được kéo thả file:", error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [onDrop]);
  return dragging;
}

/** Items of the macOS app menu. "Check for Updates…" opens the update dialog, which shows the check and its result. */
function useAppMenu(openSettings: () => void, checkUpdates: UpdateActions["check"] | null): void {
  const latest = useRef({ openSettings, checkUpdates });
  latest.current = { openSettings, checkUpdates };
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    onAppMenu((item) => {
      if (item === "check-updates") void latest.current.checkUpdates?.({ dialog: true });
      else latest.current.openSettings();
    })
      .then((fn) => (disposed ? fn() : (unlisten = fn)))
      .catch((error) => console.warn("Không nghe được menu:", error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);
}

/** Application shell: title bar, current screen, dialogs, notification toasts, shortcuts, Focus mode, drag and drop. */
export function AppShell({
  controller,
  screen,
  onNavigate,
  onOnboarding,
}: {
  controller: Controller;
  screen: Screen;
  onNavigate?(view: View): void;
  onOnboarding?(): void;
}) {
  const { state, dispatch } = controller;
  const [libraryFilter, setLibraryFilter] = useState<LibraryFilter>("all");
  const windowButtons = useWindowButtons();
  const [reader, setReader] = useState<Reader | null>(null);
  const [helpOpen, setHelpOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [log, setLog] = useState<{ open: boolean; snapshot: LogSnapshot | null }>({ open: false, snapshot: null });
  const [focusMode, setFocusMode] = useState(false);
  const narrow = useMediaQuery(NARROW_QUERY);
  const [pane, setPane] = useState<NarrowPane>("dst");
  // View one side only in wide windows (narrow windows are already single-pane, per `pane`).
  const [soloPick, setSolo] = useState<Solo>(null);
  const solo = narrow ? null : soloPick;
  const [mountedChat, setChatThread] = useState<ChatThread | null>(null);
  // A thread published by the host of a document that has since closed is never handed on.
  const chat = mountedChat && mountedChat.store === controller.chat ? mountedChat : null;
  const reading = useReading(reader, controller, chat);
  const book = useBookPlan(reader, state.translation, state.queue, state.doc?.path ?? null);
  const inReader = screen === "reader";
  const focus = focusMode && inReader;

  // Translate dialog (one document, or a batch) and Settings: every translation goes through here
  // A translation asked for from the Library goes to the Queue; one asked for while reading stays with the page.
  const fromLibrary = useRef(false);
  const dialogs = useAppDialogs(controller, book, {
    onOnboarding,
    onStarted: () => {
      if (!fromLibrary.current) return;
      fromLibrary.current = false;
      controller.closeDoc();
      onNavigate?.("queue");
    },
  });
  const { openSettings, openTranslate: openOptions } = dialogs;
  const openFromReader = (...args: Parameters<typeof openOptions>) => {
    fromLibrary.current = false;
    openOptions(...args);
  };
  const showLog = useCallback((snapshot: LogSnapshot | null) => setLog({ open: true, snapshot }), []);
  useAppMenu(openSettings, useUpdateCheck());
  useJobToasts(controller);
  useNoticeToasts(state, dispatch, { onShowLog: showLog, onOpenSettings: openSettings, onTranslate: () => openFromReader() });

  // Dropping or picking one file opens it; several files are only added to the Library (all translations go through the Translate dialog).
  const { openOrAdd } = controller;
  const dragging = useFileDrop(useCallback((paths: string[]) => void openOrAdd(paths), [openOrAdd]));

  // The "chưa dịch" band in the translation pane: only when the translation does not cover the whole book; the page set belongs to the
  // open translation, so it resets when that changes
  const partial = state.translation !== null && state.translation.result.pages != null && book.numPages > 0;
  const { translated: translatedPages, queued: queuedPages, chapters: bookChapters } = book;
  // biome-ignore lint/correctness/useExhaustiveDependencies: openOptions only sets state, so it need not be in the dependency list
  useEffect(() => {
    reader?.overlay.setTranslatedPages(
      partial ? translatedPages : null,
      partial
        ? {
            titleOf: (page) => chapterOf(bookChapters, page)?.title ?? null,
            queued: (page) => has(queuedPages, page),
            onTranslate: (page) => openFromReader(page),
          }
        : null,
    );
  }, [reader, partial, translatedPages, queuedPages, bookChapters]);

  // Single pane: a document with a translation opens on the translation, otherwise on the original. The swipe hint shows only once.
  const translatedDoc = state.translation?.result.out_dir ?? null;
  useEffect(() => setPane(translatedDoc ? "dst" : "src"), [translatedDoc]);
  // Opening another document returns to two panes
  const docPath = state.doc?.path ?? null;
  useEffect(() => setSolo(null), [docPath]);
  useEffect(() => {
    if (narrow && inReader && translatedDoc && !swipeHintShown()) toasts.show("Vuốt ngang trên trang để chuyển giữa bản gốc và bản dịch.");
  }, [narrow, inReader, translatedDoc]);

  const floatingOpen = !!(reading.selection || reading.card || reading.composing || reading.explain);
  const toggleSidebar = () => {
    if (!state.doc) return;
    setFocusMode(false);
    dispatch({ type: "set_sidebar", open: !(state.sidebar.open && !focus) });
  };
  // ⇧⌘1, ⇧⌘2: in wide windows toggle viewing one side only; in narrow windows (already single-pane) switch to that side
  const soloKey = (side: NarrowPane) => {
    if (!inReader) return;
    if (narrow) setPane(side);
    else setSolo((current) => toggleSolo(current, side));
  };
  const turn = (delta: number) => {
    if (!inReader || !reader) return;
    reader.goToPage(reader.getSnapshot().page + delta);
  };

  useShortcuts({
    open: () => void controller.pickPdf(),
    settings: openSettings,
    find: () => {
      if (!state.doc) return;
      setFocusMode(false);
      dispatch({ type: "focus_search" });
    },
    findNext: () => reader?.search.next(),
    findPrev: () => reader?.search.prev(),
    zoomIn: () => reader?.zoomBy(1),
    zoomOut: () => reader?.zoomBy(-1),
    zoomFit: () => reader?.setZoom("page-width"),
    sidebar: toggleSidebar,
    help: () => setHelpOpen(true),
    save: () => {
      if (inReader && !dialogOpen()) saveCopy.actions.save?.();
    },
    palette: () => setPaletteOpen((on) => !on && !dialogOpen()),
    nextPage: () => turn(1),
    prevPage: () => turn(-1),
    focus: () => inReader && setFocusMode((on) => !on),
    soloSource: () => soloKey("src"),
    soloTranslation: () => soloKey("dst"),
    bothPanes: () => setSolo(null),
    // Esc closes floating toolbars and cards first, then exits Focus, then returns to two panes
    escape: () => {
      const step = escapeStep({ floatingOpen, focus, solo: solo !== null });
      if (step === "focus") setFocusMode(false);
      else if (step === "solo") setSolo(null);
    },
  });

  const allNotes = useAllNotes(!inReader, state.recents, controller.notes);
  const goTo = useGoTo(reader, state.doc?.path ?? null, controller.openPdf);
  const running = activeJob(state.queue);
  const mini =
    running && screen !== "queue" ? (
      <QueueMini job={running} recent={state.recents.find((r) => r.pdf === running.pdf)} onOpen={() => onNavigate?.("queue")} />
    ) : null;

  const status = statusOf({
    job: docJob(state),
    waiting: docWaiting(state),
    rejected: reading.rejected,
    map: reading.map,
    pending: reading.pending.total,
    mapLoading: state.parmap.status === "loading",
    linkOff: linkOffReason(state),
  });
  const showRejected = (id: string) => {
    if (narrow) setPane("dst");
    reader?.overlay.revealParagraph(id);
  };
  // Edit the translation, preview before rebuilding ("Dựng lại · N" opens this dialog), the spots the review pass fixed
  const editDialogs = useEditDialogs(controller, reading, { onGo: showRejected });

  const saveCopy = useSaveCopy(state.translation, reading.pending.total, editDialogs.openRebuild);
  const openScreen = (view: View) => {
    if (inReader) controller.closeDoc();
    onNavigate?.(view);
  };
  const commands = commandsOf({
    dark: typeof document !== "undefined" && document.documentElement.classList.contains("dark"),
    go: openScreen,
    openPdf: () => void controller.pickPdf(),
    settings: openSettings,
    theme: (theme) => controller.changeSettings({ theme }),
    shortcuts: () => setHelpOpen(true),
    reader: inReader
      ? {
          translate: () => openFromReader(),
          find: () => {
            setFocusMode(false);
            dispatch({ type: "focus_search" });
          },
          focus: () => setFocusMode((on) => !on),
          chat: () => {
            setFocusMode(false);
            dispatch({ type: "set_sidebar", open: true, tab: "chat" });
          },
          ...saveCopy.actions,
        }
      : null,
  });

  return (
    <StateContext.Provider value={state}>
      <DispatchContext.Provider value={dispatch}>
        <div className="flex h-full flex-col overflow-clip" data-app-shell>
          {/* One chat runtime per open translation, outside the sidebar: an answer keeps streaming while the tab is hidden, and a document change unmounts it */}
          {controller.chat && (
            <ChatRuntimeHost
              key={controller.chat.outDir}
              store={controller.chat}
              assistDown={reading.assistDown}
              onThread={setChatThread}
            />
          )}
          {inReader && !focus && (
            <ReaderTitleBar
              onLibrary={controller.closeDoc}
              onToggleFocus={() => setFocusMode(true)}
              onTranslate={() => openFromReader()}
              onSettings={openSettings}
              narrow={narrow}
              pane={pane}
              onPane={setPane}
              solo={solo}
              onSolo={setSolo}
              onSave={saveCopy.actions.save}
              windowButtons={windowButtons}
              status={
                <StatusButton
                  view={status}
                  onStop={() => void controller.cancel()}
                  onUnqueue={(id) => void controller.cancelJob(id)}
                  onShowRejected={showRejected}
                  onRebuild={editDialogs.openRebuild}
                  onShowLog={() => showLog(null)}
                />
              }
            />
          )}
          {screen === "reader" ? (
            <ReaderScreen
              controller={controller}
              reader={reader}
              onReader={setReader}
              reading={reading}
              chat={chat}
              focus={focus}
              onExitFocus={() => setFocusMode(false)}
              narrow={narrow}
              isPageDone={state.translation ? (page) => !partial || has(translatedPages, page) : undefined}
              pane={pane}
              onPane={setPane}
              solo={solo}
              onSolo={setSolo}
              onTranslate={() => openFromReader()}
              onTranslatePage={openFromReader}
              onOpenSettings={openSettings}
              onShowLog={showLog}
              onOpenReview={editDialogs.openReview}
            />
          ) : (
            <div className="flex min-h-0 flex-1 bg-sidebar max-[760px]:flex-col">
              <AppSidebar
                view={screen}
                counts={{ notes: allNotes.count, queue: state.queue.jobs.filter((j) => j.phase !== "done").length }}
                mini={mini}
                issues={state.recents.filter((r) => matchesFilter(docView(r, state.queue), "issue")).length}
                windowButtons={windowButtons}
                narrow={narrow}
                onNavigate={(view) => onNavigate?.(view)}
                onSearch={() => setPaletteOpen(true)}
                onOpen={() => void controller.pickPdf()}
                onIssues={() => {
                  setLibraryFilter("issue");
                  onNavigate?.("library");
                }}
                onSettings={openSettings}
                onShortcuts={() => setHelpOpen(true)}
              />
              <div className="flex min-h-0 min-w-0 flex-1 flex-col">
                {windowButtons && <DragStrip className="hidden max-[760px]:block" />}
                <div className="my-2 mr-2 min-h-0 flex-1 overflow-hidden rounded-lg bg-background shadow-sheet max-[760px]:m-0 max-[760px]:rounded-none">
                  {screen === "stats" ? (
                    <StatsScreen stats={state.runStats} recents={state.recents} onOpen={() => void controller.pickPdf()} />
                  ) : screen === "notes" ? (
                    <NotebookScreen notes={allNotes} recents={state.recents} onOpen={goTo} onLibrary={() => onNavigate?.("library")} />
                  ) : screen === "queue" ? (
                    <QueueScreen
                      controller={controller}
                      onSettings={openSettings}
                      onShowLog={showLog}
                      onPickNew={() => {
                        setLibraryFilter("new");
                        onNavigate?.("library");
                      }}
                    />
                  ) : (
                    <LibraryScreen
                      controller={controller}
                      filter={libraryFilter}
                      onFilter={setLibraryFilter}
                      onTranslate={(pdf) => {
                        fromLibrary.current = true;
                        controller.openPdf(pdf);
                        openOptions();
                      }}
                      onTranslateMany={(pdfs) => {
                        fromLibrary.current = true;
                        dialogs.openBatch(pdfs);
                      }}
                    />
                  )}
                </div>
              </div>
            </div>
          )}
        </div>
        {dragging && (
          <div className="pt-ui pointer-events-none fixed inset-0 z-50 flex items-center justify-center border-2 border-dashed border-primary bg-background/80 text-lg font-medium">
            Thả PDF để thêm vào Thư viện
          </div>
        )}
        {dialogs.element}
        {saveCopy.element}
        <CommandPalette
          open={paletteOpen}
          onClose={() => setPaletteOpen(false)}
          recents={state.recents}
          commands={commands}
          onOpenDoc={(pdf) => controller.openPdf(pdf)}
          onOpenHit={(hit) => goTo({ pdf: hit.pdf, page: hit.page, paragraphId: hit.paragraph_id })}
        />
        {inReader && editDialogs.element}
        <ShortcutsDialog open={helpOpen} onClose={() => setHelpOpen(false)} />
        <LogDialog open={log.open} snapshot={log.snapshot} onClose={() => setLog((l) => ({ ...l, open: false }))} />
      </DispatchContext.Provider>
    </StateContext.Provider>
  );
}
