import { open, save } from "@tauri-apps/plugin-dialog";
import type { Dispatch } from "react";
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { covers } from "../library/doc-cover";
import { emptySet, intersect, isEmpty, minus, type PageSet, parseSpec, toSpec, union } from "../pdf/page-set";
import { ParagraphMap, parseParagraphMap } from "../pdf/parmap";
import { assistConfigure, onAssistState } from "../translate/assist";
import {
  addRecent,
  baseName,
  cancelTranslate,
  checkEnvFile,
  coreInfo,
  defaultOutDir,
  dirName,
  type EnvCheck,
  type ExportReport,
  exitAfterFlush,
  exportNotes as exportNotesCmd,
  joinPath,
  listRecents,
  modelConfigPath,
  onExitRequested,
  onTranslate,
  probeTranslation,
  type RecentEntry,
  type RecentView,
  type RetranslateMode,
  removeRecent,
  startTranslate,
  stem,
  type TranslateResult,
} from "../translate/client";
import type { Estimate } from "../translate/estimate";
import { listRunStats, loadParagraphMap, loadRebuildBaseline, type RebuildBaseline } from "../translate/sidecar";
import type { SourceChoice } from "../translate/source-lang";
import { ChatStore } from "./chat";
import { OverridesStore, UserGlossaryStore } from "./edits";
import { LastPageSaver } from "./library";
import { NotesStore } from "./notes";
import {
  activeJob,
  appendPlan,
  isFinishedPhase,
  type JobOptions,
  newJobId,
  nextJob,
  pendingFor,
  pendingNonAppendFor,
  pendingPagesFor,
  type QueueAction,
  type QueueJob,
  queueReducer,
} from "./queue";
import { loadSettings, managedEnvFile, modelArg, saveSettings, translateBlocker } from "./settings";
import { type Action, type AppState, initialState, reducer, type Settings } from "./store";
import { toasts } from "./toasts";

/** pdf2zh_next `--pages` syntax: 1,2,5-8. */
export function isValidPages(text: string): boolean {
  return /^\d+(-\d+)?(,\d+(-\d+)?)*$/.test(text.replace(/\s+/g, ""));
}

const pagesError = (pages: string) =>
  `Khoảng trang "${pages.trim()}" chưa đúng. Hãy nhập số trang, khoảng trang hoặc nhiều mục cách nhau bằng dấu phẩy, ví dụ 1-3,7. Để trống nếu muốn dịch cả tài liệu.`;

/** Page string of a job (may contain open ranges "5-", "-3"): exactly the core's syntax. */
export function isValidPagesSpec(text: string): boolean {
  try {
    parseSpec(text, 1);
    return true;
  } catch {
    return false;
  }
}

const isPdf = (p: string) => p.toLowerCase().endsWith(".pdf");

/**
 * Whether the Welcome screen shows itself at startup: true when no model was ever set up in the app; null until the settings are read. Only the
 * two settings files count, which takes a moment: asking the core takes seconds, and the Library would be on screen by then and be replaced
 * under the user's hands. A missing key or core after a finished setup is reported where it matters (toast, Settings, the Translate dialog).
 */
export function onboardingNeeded(
  state: Pick<AppState, "settingsLoaded" | "settings" | "modelConfigLoaded" | "modelConfig">,
): boolean | null {
  const { settings, modelConfig } = state;
  if (!state.settingsLoaded || !state.modelConfigLoaded) return null;
  return !managedEnvFile(settings.envFile, modelConfig?.path) || !modelConfig?.exists || !modelArg(settings.model);
}

/** Files next to the open translation that the user can edit: notes, chat, paragraph edits, glossary. */
export interface DocStores {
  notes: NotesStore;
  chat: ChatStore;
  overrides: OverridesStore;
  glossary: UserGlossaryStore;
}

/** Job just removed from the queue, with its position, for Undo. */
export interface RemovedJob {
  job: QueueJob;
  index: number;
}

/** Translate dialog choices for one translation; not saved to Settings. */
export interface TranslateChoice {
  /** Whether there is a review pass (the dialog's default comes from Settings). */
  review: boolean;
  /** "Dịch lại từ đầu" (retranslate from scratch): discard the cached translation (`--ignore-cache`). */
  fresh: boolean;
  /** Page range of the translation (null is the whole document); when absent, the Settings page field is used. */
  pages?: string | null;
  /** Source language the user chose in the dialog; missing or `auto` lets the core detect it. */
  sourceLang?: SourceChoice;
}

/** One document in a multi-file translation: whole document, with the estimate made at enqueue time. */
export interface BatchItem {
  pdf: string;
  estimate: Estimate | null;
}

/** Job choices captured at enqueue time: model from Settings; review pass and cache bypass from the Translate dialog when present, otherwise from Settings. */
export const jobOptionsOf = (settings: Settings, choice?: TranslateChoice | null): JobOptions => ({
  model: modelArg(settings.model),
  noReview: choice ? !choice.review : settings.noReview,
  ignoreCache: choice ? choice.fresh : settings.ignoreCache,
  ...(choice?.sourceLang && choice.sourceLang !== "auto" ? { sourceLang: choice.sourceLang } : {}),
});

export interface Controller {
  state: AppState;
  dispatch: Dispatch<Action>;
  /** Waits until every write still pending has reached the disk. */
  flushAll(): Promise<void>;
  /** Open dialog: one file is opened, several files are only added to the Library. */
  pickPdf(): Promise<void>;
  forgetRecent(pdf: string): Promise<void>;
  /** Open a PDF; without a translation it goes into the Library with status "chưa dịch" (untranslated). */
  openPdf(path: string): void;
  /** Drag-and-drop or file pick: one file opens it; several files are only added to the Library (every translation goes through the Translate dialog with an estimate). */
  openOrAdd(paths: string[]): Promise<void>;
  /**
   * Add the open document to the translation queue, capturing the current choices (model from Settings; review pass, cache bypass and page range from `choice` of
   * the Translate dialog, otherwise from Settings) and `estimate`. A book translated in several parts only retranslates its translated pages.
   * Returns true if it was enqueued.
   */
  translate(estimate?: Estimate | null, choice?: TranslateChoice): Promise<boolean>;
  /**
   * Append pages `spec` (page string; `numPages` is the document's page count) of the open document: into the existing translation (core `--append`),
   * or as the book's first translation when there is no translation yet. Pages already translated or already queued are skipped. Returns true if anything was enqueued.
   */
  /** Append the untranslated pages of `spec`; with `retranslate`, its already translated pages are translated again in that mode. */
  appendPages(
    spec: string,
    numPages: number,
    estimate?: Estimate | null,
    choice?: TranslateChoice,
    retranslate?: RetranslateMode | null,
  ): Promise<boolean>;
  /** Translate whole documents for several items (the Library's batch Translate dialog) with the same choices; items already in the queue are skipped. Returns the number enqueued. */
  translateFiles(items: readonly BatchItem[], choice: TranslateChoice): Promise<number>;
  /** Rebuild the open translation from translation memory plus edits; jumps to the front of the queue. */
  rebuild(estimate?: Estimate | null): Promise<void>;
  /** Stop the job (translating) or remove it from the queue (pending: returns the job and its old position for Undo). */
  cancelJob(id: string): Promise<RemovedJob | null>;
  /** Remove a finished or pending item from the queue list; returns the job and its old position for Undo. */
  removeJob(id: string): RemovedJob | null;
  /** Undo removing a pending job: put it back in exactly its old place. False when it cannot be restored (the document already has another job). */
  restoreJob(removed: RemovedJob): boolean;
  /** Retry a failed or cancelled job: same kind and choices, no cache bypass (not through the Translate dialog); with `model`, go on with that model. */
  retryJob(id: string, model?: string): void;
  /** Current reading page of the open document; written to the Library 1 second after the last change. */
  reportPage(page: number): void;
  /** Reload the Library's run log (Statistics, estimates). */
  refreshRunStats(): Promise<void>;
  /** Stop the job of the open document. */
  cancel(): Promise<void>;
  closeDoc(): void;
  changeSettings(patch: Partial<Settings>): void;
  pickCore(): Promise<void>;
  recheckCore(): Promise<void>;
  /** Re-check the managed model file (after a key was saved or removed). */
  recheckEnv(): Promise<void>;
  /** Export highlights and notes to an annotated PDF; null if the user closed the save dialog. */
  exportNotes(side: "src" | "dst"): Promise<ExportReport | null>;
  /** Highlights/notes, chat and edits of the open translation; null when there is no translation. Changing documents swaps in a new set. */
  notes: NotesStore | null;
  chat: ChatStore | null;
  overrides: OverridesStore | null;
  userGlossary: UserGlossaryStore | null;
  /** What the core applied on the most recent run of the open translation (to count changes not yet rebuilt). */
  baseline: RebuildBaseline | null;
}

/** Load the paragraph map of a translation folder: null when there is none (the core could not build the map; a malformed file reports an error). */
export async function readParagraphMap(outDir: string, load = loadParagraphMap): Promise<{ map: ParagraphMap | null; error?: string }> {
  try {
    const raw = await load(outDir);
    if (raw === null || raw === undefined) return { map: null };
    const file = parseParagraphMap(raw);
    if (!file) return { map: null, error: "paragraphs.json sai dạng" };
    return { map: new ParagraphMap(file) };
  } catch (error) {
    return { map: null, error: String(error) };
  }
}

/** Library entry for a translation just finished or just opened. The reading page is not sent: Rust keeps the old entry's value. */
const recentOf = (pdf: string, result: TranslateResult): RecentEntry => ({
  pdf,
  out_dir: result.out_dir,
  date: result.finished_at,
  total_pages: result.total_pages ?? null,
  model: result.model ?? null,
  pages: result.pages ?? null,
  status: result.status === "ok" ? "ok" : "error",
  opened_at: new Date().toISOString(),
  last_page: null,
  last_read_at: null,
  title: result.title,
  title_vi: result.title_vi,
});

/** Library entry for a PDF without a readable translation: keep the existing entry (only the open time changes), otherwise a new "chưa dịch" entry. The reading
 * page is not sent (like `recentOf`): the copy in `recents` may be older than the latest `set_last_page`, and Rust keeps the saved value. */
const untranslatedOf = (pdf: string, existing: RecentView | undefined, status: RecentEntry["status"] = "new"): RecentEntry => {
  const now = new Date().toISOString();
  if (existing) {
    const { pdf_exists: _p, outputs_exist: _o, ...entry } = existing;
    return { ...entry, status: status === "new" ? entry.status : status, opened_at: now, last_page: null, last_read_at: null };
  }
  return {
    pdf,
    out_dir: defaultOutDir(pdf),
    date: now,
    total_pages: null,
    model: null,
    pages: null,
    status,
    opened_at: now,
    last_page: null,
    last_read_at: null,
    title: null,
    title_vi: null,
  };
};

export function useController(): Controller {
  const [state, dispatch] = useReducer(reducer, initialState);
  const queue = useCallback((action: QueueAction) => dispatch({ type: "queue", action }), []);
  // Latest values for async tasks (a job starting a few seconds later still uses the Settings of that moment).
  const latest = useRef(state);
  latest.current = state;

  // Reading page: written to the library 1 second after the last change; on a document change the previous document's page is written right away.
  const pageSaver = useRef<LastPageSaver | null>(null);
  pageSaver.current ??= new LastPageSaver();
  const reportPage = useCallback((page: number) => {
    const doc = latest.current.doc;
    if (doc) pageSaver.current?.report(doc.path, page);
  }, []);

  // Load saved settings, then check the core.
  useEffect(() => {
    void loadSettings().then((settings) => dispatch({ type: "settings_loaded", settings }));
  }, []);

  // Where the app's own model file lives (it tells the app's configuration mode from the env file mode); never its content.
  useEffect(() => {
    void (async () => {
      try {
        const config = await modelConfigPath();
        const valid = !!config && typeof config.path === "string" && config.path !== "";
        dispatch({ type: "model_config_loaded", config: valid ? { path: config.path, exists: !!config.exists } : null });
      } catch (error) {
        console.warn("Không tìm được file cấu hình model của ứng dụng:", error);
        dispatch({ type: "model_config_loaded", config: null });
      }
    })();
  }, []);

  const recheckCore = useCallback(async () => {
    dispatch({ type: "core_checked" });
    try {
      dispatch({ type: "core_checked", info: await coreInfo(state.settings.corePath) });
    } catch (error) {
      dispatch({ type: "core_checked", error: String(error) });
    }
  }, [state.settings.corePath]);

  useEffect(() => {
    if (state.settingsLoaded) void recheckCore();
  }, [state.settingsLoaded, recheckCore]);

  // Check that the managed file has a key for the selected model whenever either changes; stale results arriving late are dropped.
  // Only the managed file is ever checked or handed to the core: a user's old env file counts as no file.
  const { model, corePath } = state.settings;
  const envFile = managedEnvFile(state.settings.envFile, state.modelConfig?.path);
  const envKnown = state.settingsLoaded && state.modelConfigLoaded;
  const recheckEnv = useCallback(async () => {
    try {
      dispatch({ type: "env_checked", check: await checkEnvFile(envFile, modelArg(model), corePath) });
    } catch (error) {
      console.warn("Không kiểm được file cấu hình:", error);
    }
  }, [envFile, model, corePath]);

  useEffect(() => {
    if (!envKnown) return;
    let stale = false;
    void checkEnvFile(envFile, modelArg(model), corePath)
      .then((check) => stale || dispatch({ type: "env_checked", check }))
      .catch((error) => console.warn("Không kiểm được file cấu hình:", error));
    return () => {
      stale = true;
    };
  }, [envKnown, envFile, model, corePath]);

  // Assistant (Explain, Chat): report the env file and core at startup and whenever either changes; Rust restarts the
  // process itself when needed. The model travels with each request, so it need not be reported.
  useEffect(() => {
    if (!envKnown) return;
    assistConfigure({ envFile, corePath }).catch((error) => console.warn("Không cấu hình được trợ lý:", error));
  }, [envKnown, envFile, corePath]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    onAssistState((s) => {
      dispatch({ type: "assist_state", state: s });
      if (s.status === "failed")
        dispatch({
          type: "set_notice",
          message: `Trợ lý Explain/Chat không chạy được${s.message ? `: ${s.message}` : "."} Kiểm tra lõi và cấu hình model trong Cài đặt.`,
        });
    })
      .then((fn) => (disposed ? fn() : (unlisten = fn)))
      .catch((error) => console.warn("Không nghe được trạng thái trợ lý:", error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // Paragraph map: load whenever a translation is opened or has just been retranslated / rebuilt (including the same folder).
  const outDir = state.translation?.result.out_dir ?? null;
  // Document change: close the previous document's toasts (their Undo buttons are bound to the old store).
  useEffect(() => toasts.setDocument(outDir), [outDir]);
  useEffect(() => {
    if (!outDir) return;
    let stale = false;
    dispatch({ type: "parmap_loading", outDir });
    void readParagraphMap(outDir).then(({ map, error }) => {
      if (error) console.warn("Không đọc được paragraphs.json:", error);
      if (!stale) dispatch({ type: "parmap_loaded", outDir, map, error });
    });
    return () => {
      stale = true;
    };
  }, [outDir, state.translation]);

  // Baseline of the most recent run (glossary applied, translation memory): reload after every translation or rebuild.
  const [baseline, setBaseline] = useState<{ outDir: string; value: RebuildBaseline | null } | null>(null);
  useEffect(() => {
    if (!outDir) return;
    let stale = false;
    loadRebuildBaseline(outDir)
      .then((value) => stale || setBaseline({ outDir, value }))
      .catch((error) => {
        console.warn("Không đọc được mốc của lần chạy gần nhất:", error);
        if (!stale) setBaseline({ outDir, value: null });
      });
    return () => {
      stale = true;
    };
  }, [outDir, state.translation]);

  // Notes, chat and edits are bound to the translation folder. On a document change the old set is closed (the running answer is cancelled, writes
  // already queued still finish into the right old folder), and the new set loads from the new folder.
  const [stores, setStores] = useState<DocStores | null>(null);
  const storesRef = useRef(stores);
  storesRef.current = stores;
  // Writes still pending (including retries) of closed sets, by folder: reopening that same translation waits for them to finish before
  // reading, so the new set does not load the old copy from disk and then overwrite the previous set's last change.
  const flushing = useRef(new Map<string, Promise<void>>());
  useEffect(() => {
    if (!outDir) {
      setStores(null);
      return;
    }
    const report = (message: string) => dispatch({ type: "set_notice", message });
    const next: DocStores = {
      notes: new NotesStore(outDir, report),
      chat: new ChatStore(outDir, report),
      overrides: new OverridesStore(outDir, report),
      glossary: new UserGlossaryStore(outDir, report),
    };
    const pending = flushing.current.get(outDir) ?? Promise.resolve();
    void pending.then(() => {
      for (const s of Object.values(next)) void s.load();
    });
    setStores(next);
    return () => {
      for (const s of Object.values(next)) s.dispose();
      // Includes the writes of earlier sets (this set may have been closed before it got to load).
      const done = Promise.all([pending, ...Object.values(next).map((s) => s.flush())]).then(() => undefined);
      flushing.current.set(outDir, done);
      void done.then(() => {
        if (flushing.current.get(outDir) === done) flushing.current.delete(outDir);
      });
    };
  }, [outDir]);

  // Finishes every pending write (the open set, the writes of closed sets and the reading page); used before exit and before an app update.
  const flushAll = useCallback(async () => {
    const open = Object.values(storesRef.current ?? {});
    const page = pageSaver.current?.flush() ?? Promise.resolve();
    await Promise.allSettled([...flushing.current.values(), ...open.map((s) => s.flush()), page]);
  }, []);

  // App exit: finish everything still pending (the open set and the writes of closed sets) before letting Rust exit.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    onExitRequested(() => {
      void flushAll().then(() => exitAfterFlush().catch(() => undefined));
    })
      .then((fn) => (disposed ? fn() : (unlisten = fn)))
      .catch((error) => console.warn("Không nghe được yêu cầu thoát app:", error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [flushAll]);

  // Events from the core process; each event carries `job_id`, and the queue drops events of jobs no longer running.
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void onTranslate({
      onEvent: (id, event) => queue({ type: "event", id, event }),
      onStderr: (id, line) => queue({ type: "stderr", id, line }),
      onExit: (id, info) => queue({ type: "exit", id, code: info.code, cancelled: info.cancelled }),
    })
      .then((fn) => (disposed ? fn() : (unlisten = fn)))
      .catch((error) => console.warn("Không nghe được sự kiện của lõi dịch:", error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [queue]);

  const changeSettings = useCallback((patch: Partial<Settings>) => {
    dispatch({ type: "settings_changed", settings: patch });
    void saveSettings(patch);
  }, []);

  const refreshRecents = useCallback(async () => {
    try {
      dispatch({ type: "recents_loaded", recents: await listRecents() });
    } catch (error) {
      console.warn("Không đọc được danh sách gần đây:", error);
    }
  }, []);

  useEffect(() => void refreshRecents(), [refreshRecents]);

  const refreshRunStats = useCallback(async () => {
    try {
      const stats = await listRunStats();
      if (stats && Array.isArray(stats.runs)) dispatch({ type: "run_stats_loaded", stats });
    } catch (error) {
      console.warn("Không đọc được sổ lần chạy:", error);
    }
  }, []);

  useEffect(() => void refreshRunStats(), [refreshRunStats]);

  // Open a PDF: if a translation already sits next to it, open both panes right away, with no LLM call.
  /** Record a PDF without a readable translation in the library ("chưa dịch"). */
  const rememberUntranslated = useCallback(
    async (path: string) => {
      try {
        await addRecent(
          untranslatedOf(
            path,
            latest.current.recents.find((r) => r.pdf === path),
          ),
        );
        await refreshRecents();
      } catch (error) {
        console.warn("Không ghi được thư viện:", error);
      }
    },
    [refreshRecents],
  );

  const openPdf = useCallback(
    (path: string) => {
      // already on screen: opening it again would drop the translation, the paragraph map and the chat context until probed again
      if (latest.current.doc?.path === path) return;
      dispatch({ type: "open_doc", path });
      void probeTranslation(path)
        .then((probe) => {
          if (probe) dispatch({ type: "translation_found", path, mono: probe.mono, result: probe.result, date: probe.result.finished_at });
          else void rememberUntranslated(path);
        })
        .catch((error) => console.warn("Không dò được bản dịch có sẵn:", error));
    },
    [rememberUntranslated],
  );

  // Record in the library whenever a translation is opened, whether just translated or reopened.
  // biome-ignore lint/correctness/useExhaustiveDependencies: only write when the translation changes, not on every other state change
  useEffect(() => {
    const { doc, translation } = state;
    if (!doc || !translation) return;
    void addRecent(recentOf(doc.path, translation.result))
      .then(refreshRecents)
      .catch((error) => console.warn("Không ghi được danh sách gần đây:", error));
  }, [state.translation]);

  // A job finishing in the queue (including for a document that is not open), once per job: on success write it to the library; if a first translation fails the library
  // entry shows the error (a failed append or rebuild leaves the old version intact). The run log has a new line: reload it.
  const recorded = useRef(new Set<string>());
  useEffect(() => {
    for (const job of state.queue.jobs) {
      if (!isFinishedPhase(job.phase) || recorded.current.has(job.id)) continue;
      recorded.current.add(job.id);
      void refreshRunStats();
      // the translated PDF may have been rewritten under the same name: page images of it are stale
      if (job.phase === "done") covers.forgetTranslations?.();
      const existing = latest.current.recents.find((r) => r.pdf === job.pdf);
      const entry =
        job.phase === "done" && job.result
          ? recentOf(job.pdf, job.result)
          : job.phase === "error" && job.kind === "translate" && (!existing || existing.status === "new")
            ? untranslatedOf(job.pdf, existing, "error")
            : null;
      if (entry)
        void addRecent(entry)
          .then(refreshRecents)
          .catch((error) => console.warn("Không ghi được thư viện:", error));
    }
  }, [state.queue, refreshRecents, refreshRunStats]);

  /** Why it cannot run with the current Settings (env file, model) and page range `pages` (null: the job has no pages), or null. `jobModel` is the
   * model captured by a job, which Settings may have moved on from. Re-checks the env file at call time. */
  const blockerNow = useCallback(async (pages: string | null, jobModel: string | null = null): Promise<string | null> => {
    const { settings: saved, modelConfig } = latest.current;
    const settings = jobModel ? { ...saved, model: jobModel } : saved;
    let check: EnvCheck;
    try {
      check = await checkEnvFile(managedEnvFile(settings.envFile, modelConfig?.path), modelArg(settings.model), settings.corePath);
    } catch (error) {
      return `Không kiểm được file cấu hình: ${String(error)}`;
    }
    if (settings.model === saved.model) dispatch({ type: "env_checked", check });
    const blocker = translateBlocker(settings, check, { managedPath: modelConfig?.path ?? null });
    if (blocker) return blocker;
    if (pages?.trim() && !isValidPagesSpec(pages)) return pagesError(pages);
    return null;
  }, []);

  // Run the next queued job when no job is running. Each job is started only once.
  const begun = useRef(new Set<string>());
  const cancelled = useRef(new Set<string>());
  const next = nextJob(state.queue);
  useEffect(() => {
    if (!state.settingsLoaded || !next || begun.current.has(next.id)) return;
    const job: QueueJob = next;
    begun.current.add(job.id);
    queue({ type: "starting", id: job.id });
    void (async () => {
      // page range and choices captured at enqueue time; Settings are only used for the env file and the core
      const jobPages = job.kind === "rebuild" ? null : job.pages;
      const blocker = await blockerNow(jobPages, job.options.model);
      if (cancelled.current.has(job.id)) return queue({ type: "start_failed", id: job.id, message: "Đã hủy" });
      if (blocker) return queue({ type: "start_failed", id: job.id, message: blocker });
      // the core reads edits at start: wait for the queued writes of this translation to finish
      const docStores = storesRef.current;
      if (docStores && docStores.overrides.outDir === job.outDir)
        await Promise.all([docStores.overrides.flush(), docStores.glossary.flush()]);
      const { settings } = latest.current;
      try {
        await startTranslate(job.id, job.pdf, {
          envFile: managedEnvFile(settings.envFile, latest.current.modelConfig?.path),
          model: job.options.model,
          pages: jobPages,
          noReview: job.options.noReview,
          ignoreCache: job.options.ignoreCache,
          sourceLang: job.options.sourceLang ?? "auto",
          corePath: settings.corePath,
          rebuild: job.kind === "rebuild",
          append: job.kind === "append",
          retranslate: job.kind === "append" ? (job.options.retranslate ?? null) : null,
          out: job.kind === "translate" && job.outDir === defaultOutDir(job.pdf) ? null : job.outDir,
        });
        queue({ type: "started", id: job.id });
        // the stop command arrived while Rust was spawning (before the job held the slot): send it again to be sure
        if (cancelled.current.has(job.id)) void cancelTranslate(job.id).catch(() => undefined);
      } catch (error) {
        queue({ type: "start_failed", id: job.id, message: String(error) });
      }
    })();
  }, [next, state.settingsLoaded, queue, blockerNow]);

  const forgetRecent = useCallback(
    async (pdf: string) => {
      await removeRecent(pdf);
      await refreshRecents();
    },
    [refreshRecents],
  );

  /** Enqueue document `pdf` with the current Settings choices; reports when it is already in the queue. Settings are checked first so errors show right away. */
  const enqueue = useCallback(
    async (
      pdf: string,
      estimate: Estimate | null,
      retranslate?: { pages: string; outDir: string },
      choice?: TranslateChoice,
    ): Promise<boolean> => {
      const { settings } = latest.current;
      const pages = retranslate?.pages ?? (choice && choice.pages !== undefined ? choice.pages : settings.pages.trim() || null);
      const blocker = await blockerNow(pages);
      if (blocker) {
        dispatch({ type: "set_error", message: blocker });
        return false;
      }
      if (pendingFor(latest.current.queue, pdf)) {
        dispatch({ type: "set_notice", message: "File này đã có trong hàng đợi." });
        return false;
      }
      const busy = activeJob(latest.current.queue) !== null;
      queue({
        type: "add",
        id: newJobId(),
        pdf,
        outDir: retranslate?.outDir ?? defaultOutDir(pdf),
        pages,
        options: jobOptionsOf(latest.current.settings, choice),
        estimate,
      });
      dispatch({
        type: "set_notice",
        message: busy ? "Đã thêm vào hàng đợi; nó chạy khi file đang dịch xong. Xem tiến độ trong Thư viện." : "Đã thêm vào hàng đợi.",
      });
      return true;
    },
    [blockerNow, queue],
  );

  /** Add PDFs to the Library without translating: those with a translation are recorded as translated, the rest as "chưa dịch". */
  const addToLibrary = useCallback(
    async (pdfs: string[]) => {
      const unique = [...new Set(pdfs)];
      const entries = await Promise.all(
        unique.map(async (pdf) => {
          const probe = await probeTranslation(pdf).catch(() => null);
          return probe
            ? recentOf(pdf, probe.result)
            : untranslatedOf(
                pdf,
                latest.current.recents.find((r) => r.pdf === pdf),
              );
        }),
      );
      const failed: string[] = [];
      for (const entry of entries)
        await addRecent(entry).catch((error) => (console.warn("Không ghi được thư viện:", error), failed.push(baseName(entry.pdf))));
      await refreshRecents();
      const added = entries.length - failed.length;
      if (failed.length) dispatch({ type: "set_error", message: `Không thêm được ${failed.join(", ")} vào Thư viện.` });
      if (added)
        dispatch({ type: "set_notice", message: `Đã thêm ${added} file vào Thư viện. Mở từng file rồi bấm Dịch để xem ước tính và dịch.` });
    },
    [refreshRecents],
  );

  const openOrAdd = useCallback(
    async (paths: string[]) => {
      const pdfs = paths.filter(isPdf);
      if (!pdfs.length) {
        dispatch({ type: "set_error", message: "Chỉ mở được file PDF. Hãy chọn hoặc thả file có đuôi .pdf." });
        return;
      }
      if (new Set(pdfs).size === 1) openPdf(pdfs[0]);
      else await addToLibrary(pdfs);
    },
    [addToLibrary, openPdf],
  );

  const pickPdf = useCallback(async () => {
    const picked = await open({ multiple: true, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    const paths = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
    if (paths.length) await openOrAdd(paths);
  }, [openOrAdd]);

  const pickCore = useCallback(async () => {
    const path = await open({ multiple: false, title: "Chọn chương trình twinlex" });
    if (typeof path === "string") changeSettings({ corePath: path });
  }, [changeSettings]);

  const translate = useCallback(
    async (estimate: Estimate | null = null, choice?: TranslateChoice): Promise<boolean> => {
      const { doc, translation } = latest.current;
      if (!doc) return false;
      // a book translated in several parts: "Dịch lại" only retranslates the translated pages, not the Settings page field (translating the whole book is ~8 USD)
      const book =
        translation && (translation.result.segments?.length ?? 0) > 1 && translation.result.pages
          ? { pages: translation.result.pages, outDir: translation.result.out_dir }
          : undefined;
      return enqueue(doc.path, estimate, book, choice);
    },
    [enqueue],
  );

  const translateFiles = useCallback(
    async (items: readonly BatchItem[], choice: TranslateChoice): Promise<number> => {
      const fresh = items.filter((item, i) => items.findIndex((x) => x.pdf === item.pdf) === i);
      if (!fresh.length) return 0;
      const blocker = await blockerNow(null);
      if (blocker) {
        dispatch({ type: "set_error", message: blocker });
        return 0;
      }
      const busy = activeJob(latest.current.queue) !== null;
      let added = 0;
      for (const { pdf, estimate } of fresh) {
        if (pendingFor(latest.current.queue, pdf)) continue;
        queue({
          type: "add",
          id: newJobId(),
          pdf,
          outDir: defaultOutDir(pdf),
          pages: null,
          options: jobOptionsOf(latest.current.settings, choice),
          estimate,
        });
        added++;
      }
      const skipped = fresh.length - added;
      const tail = skipped ? ` ${skipped} bài đã có trong hàng đợi nên được bỏ qua.` : "";
      dispatch({
        type: "set_notice",
        message: added
          ? `Đã thêm ${added} bài vào hàng đợi${busy ? "; chúng chạy khi file đang dịch xong" : ""}.${tail}`
          : "Các bài đã chọn đều đã có trong hàng đợi.",
      });
      return added;
    },
    [blockerNow, queue],
  );

  const appendPages = useCallback(
    async (
      spec: string,
      numPages: number,
      estimate: Estimate | null = null,
      choice?: TranslateChoice,
      retranslate: RetranslateMode | null = null,
    ): Promise<boolean> => {
      const { doc, translation, queue: q } = latest.current;
      if (!doc) return false;
      let wanted: PageSet;
      try {
        wanted = parseSpec(spec, numPages);
      } catch {
        dispatch({ type: "set_error", message: pagesError(spec) });
        return false;
      }
      const done: PageSet = translation ? parseSpec(translation.result.pages ?? null, numPages) : emptySet;
      const queued = pendingPagesFor(q, doc.path).reduce<PageSet>((acc, j) => union(acc, parseSpec(j.pages, numPages)), emptySet);
      const redo = retranslate && translation ? minus(intersect(wanted, done), queued) : emptySet; // pages translated again
      const fresh = minus(minus(wanted, done), queued);
      const run = union(fresh, redo);
      if (isEmpty(run)) {
        const why = isEmpty(wanted)
          ? "Khoảng trang này không có trang nào trong tài liệu."
          : isEmpty(minus(wanted, done)) && !retranslate
            ? "Các trang này đã được dịch rồi."
            : "Các trang này đã có trong hàng đợi dịch.";
        dispatch({ type: "set_notice", message: why });
        return false;
      }
      const mode = isEmpty(redo) ? null : retranslate;
      const newSpec = toSpec(run, numPages) ?? `1-${numPages}`;
      const blocker = await blockerNow(newSpec);
      if (blocker) {
        dispatch({ type: "set_error", message: blocker });
        return false;
      }
      // the core reads edits at job start: wait for the queued writes to finish
      await Promise.all([stores?.overrides.flush(), stores?.glossary.flush()]);
      const pending = pendingFor(latest.current.queue, doc.path);
      const outDir = translation?.result.out_dir ?? pending?.outDir ?? defaultOutDir(doc.path);
      if (!translation && !pending) {
        // the book's first translation: a normal translation with exactly this page range
        queue({
          type: "add",
          id: newJobId(),
          pdf: doc.path,
          outDir,
          pages: newSpec,
          options: jobOptionsOf(latest.current.settings, choice),
          estimate,
        });
        dispatch({ type: "set_notice", message: `Đã thêm vào hàng đợi: dịch trang ${newSpec}.` });
        return true;
      }
      const plan = appendPlan(latest.current.queue, doc.path, mode);
      queue({
        type: "append",
        id: newJobId(),
        pdf: doc.path,
        outDir,
        pages: newSpec,
        numPages,
        options: { ...jobOptionsOf(latest.current.settings, choice), retranslate: mode },
        estimate,
      });
      const what = [
        isEmpty(fresh) ? "" : `dịch thêm trang ${toSpec(fresh, numPages)}`,
        isEmpty(redo) ? "" : `dịch lại trang ${toSpec(redo, numPages)}`,
      ]
        .filter(Boolean)
        .join(", ");
      dispatch({
        type: "set_notice",
        message:
          plan === "merge"
            ? "Đã thêm vào lần dịch đang chờ."
            : activeJob(latest.current.queue)
              ? "Đã thêm vào hàng đợi; lần dịch chạy khi lần dịch hiện tại xong."
              : `Đã thêm vào hàng đợi: ${what}.`,
      });
      return true;
    },
    [blockerNow, queue, stores],
  );

  const rebuild = useCallback(
    async (estimate: Estimate | null = null) => {
      const { doc, translation } = latest.current;
      if (!doc || !translation) return;
      const blocker = await blockerNow(null);
      if (blocker) {
        dispatch({ type: "set_error", message: blocker });
        return;
      }
      // Wait for the queued edit writes to finish, so the core reads the latest version.
      await Promise.all([stores?.overrides.flush(), stores?.glossary.flush()]);
      if (pendingNonAppendFor(latest.current.queue, doc.path)) return; // a translation or rebuild is already pending: it applies the edits as well
      const own = pendingFor(latest.current.queue, doc.path); // an append job (it does not rebuild old pages) or a running rebuild (it already read the edits)
      queue({
        type: "rebuild",
        id: newJobId(),
        pdf: doc.path,
        outDir: translation.result.out_dir,
        options: jobOptionsOf(latest.current.settings),
        estimate,
      });
      if (own?.kind === "rebuild")
        dispatch({ type: "set_notice", message: "Đã lưu chỗ sửa. PDF được dựng lại thêm một lần ngay sau lần đang chạy." });
      else if (own) dispatch({ type: "set_notice", message: "Đã xếp lần dựng lại sau lần dịch thêm; nó chạy khi lần dịch thêm xong." });
      else if (activeJob(latest.current.queue))
        dispatch({ type: "set_notice", message: "Đã xếp lần dựng lại lên đầu hàng đợi; nó chạy ngay khi file đang dịch xong." });
    },
    [blockerNow, queue, stores],
  );

  /** Pending or finished job `id` with its position, before it is removed from the list. */
  const removable = useCallback((id: string): RemovedJob | null => {
    const jobs = latest.current.queue.jobs;
    const index = jobs.findIndex((j) => j.id === id);
    return index >= 0 ? { job: jobs[index], index } : null;
  }, []);

  const cancelJob = useCallback(
    async (id: string): Promise<RemovedJob | null> => {
      const removed = removable(id);
      if (!removed) return null;
      cancelled.current.add(id);
      queue({ type: "cancel", id });
      if (removed.job.phase === "waiting") return removed;
      await cancelTranslate(id).catch((error) => console.warn("Không dừng được:", error));
      return null;
    },
    [queue, removable],
  );

  const removeJob = useCallback(
    (id: string): RemovedJob | null => {
      const removed = removable(id);
      if (!removed || queueReducer(latest.current.queue, { type: "remove", id }) === latest.current.queue) return null;
      queue({ type: "remove", id });
      return removed;
    },
    [queue, removable],
  );

  const restoreJob = useCallback(
    ({ job, index }: RemovedJob): boolean => {
      const action: QueueAction = { type: "restore", job, index };
      if (queueReducer(latest.current.queue, action) === latest.current.queue) return false;
      // the restored job is a new job with the same id: allow it to run again
      cancelled.current.delete(job.id);
      queue(action);
      return true;
    },
    [queue],
  );

  const retryJob = useCallback(
    (id: string, model?: string) => {
      const job = latest.current.queue.jobs.find((j) => j.id === id);
      if (job) queue({ type: "retry", id: newJobId(), job, model });
    },
    [queue],
  );

  const cancel = useCallback(async () => {
    const { doc, queue: q } = latest.current;
    const job = activeJob(q);
    if (job && doc && job.pdf === doc.path) await cancelJob(job.id);
  }, [cancelJob]);

  const closeDoc = useCallback(() => {
    void pageSaver.current?.flush();
    dispatch({ type: "close_doc" });
  }, []);

  const exportNotes = useCallback(
    async (side: "src" | "dst"): Promise<ExportReport | null> => {
      const { doc, translation, settings } = latest.current;
      const notesStore = stores?.notes;
      if (!doc || !translation || !notesStore) throw new Error("Chưa có bản dịch.");
      const pdf = side === "src" ? doc.path : translation.mono;
      const suggested = `${stem(doc.path)}-ghi-chu-${side === "src" ? "ban-goc" : "ban-dich"}.pdf`;
      const outPath = await save({
        title: "Lưu PDF có ghi chú",
        defaultPath: joinPath(dirName(doc.path), suggested),
        filters: [{ name: "PDF", extensions: ["pdf"] }],
      });
      if (!outPath) return null;
      await notesStore.flush(); // notes.json on disk must be the latest version before the core reads it
      return exportNotesCmd({ pdf, outDir: translation.result.out_dir, side, outPath, corePath: settings.corePath });
    },
    [stores],
  );

  const current = stores && stores.notes.outDir === outDir ? stores : null;
  const base = baseline && baseline.outDir === outDir ? baseline.value : null;
  return useMemo(
    () => ({
      state,
      dispatch,
      flushAll,
      pickPdf,
      forgetRecent,
      openPdf,
      openOrAdd,
      translate,
      appendPages,
      translateFiles,
      rebuild,
      cancelJob,
      removeJob,
      restoreJob,
      retryJob,
      reportPage,
      refreshRunStats,
      cancel,
      closeDoc,
      changeSettings,
      pickCore,
      recheckCore,
      recheckEnv,
      exportNotes,
      notes: current?.notes ?? null,
      chat: current?.chat ?? null,
      overrides: current?.overrides ?? null,
      userGlossary: current?.glossary ?? null,
      baseline: base,
    }),
    [
      state,
      flushAll,
      pickPdf,
      forgetRecent,
      openPdf,
      openOrAdd,
      translate,
      appendPages,
      translateFiles,
      rebuild,
      cancelJob,
      removeJob,
      restoreJob,
      retryJob,
      reportPage,
      refreshRunStats,
      cancel,
      closeDoc,
      changeSettings,
      pickCore,
      recheckCore,
      recheckEnv,
      exportNotes,
      current,
      base,
    ],
  );
}
