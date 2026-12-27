import { createContext, type Dispatch, useContext } from "react";
import type { ParagraphMap } from "../pdf/parmap";
import type { AssistState } from "../translate/assist";
import type { CoreInfo, EnvCheck, ModelConfigPath, RecentView, TranslateResult } from "../translate/client";
import { translatedPdfOf } from "../translate/client";
import type { RunStats } from "../translate/sidecar";
import type { ChatContext } from "./chat";
import {
  actionJobId,
  activeJob,
  emptyQueue,
  isFinishedPhase,
  type QueueAction,
  type QueueJob,
  type QueueState,
  queueReducer,
} from "./queue";

export interface Translation {
  mono: string;
  result: TranslateResult;
  /** Translation date (ISO 8601). */
  date: string;
}

export interface AppError {
  message: string;
  logPath: string | null;
  tail: string[];
}

export interface Settings {
  /** The managed model file once the model is configured in the app; an older user's own env file may still be here and is ignored. */
  envFile: string | null;
  /** Model for both translation and review. */
  model: string;
  corePath: string | null;
  pages: string;
  noReview: boolean;
  /** Notification of the operating system when a job ends while the app is not in front. */
  notify: boolean;
  ignoreCache: boolean;
  /** UI theme; `system` follows `prefers-color-scheme`. */
  theme: "system" | "light" | "dark";
  /** Provider id from the core's catalog, chosen in the app's own model configuration (`envFile` is then the managed file). */
  provider: string | null;
  /** Base URL of the self-chosen OpenAI-compatible endpoint ("Khác"); the managed file holds the copy the core reads. */
  apiBase: string | null;
}

/** Paragraph map of the open translation (`paragraphs.json`). */
export interface ParmapState {
  /** none: no translation yet; missing: no map because the core could not build it (`paragraph_map_error` in result.json; cross-highlighting off); error: broken file. */
  status: "none" | "loading" | "ready" | "missing" | "error";
  outDir: string | null;
  map: ParagraphMap | null;
  /** Previous map of the same folder (before retranslating), for rebinding highlights; null if none. */
  previous: ParagraphMap | null;
  error: string | null;
  /** The user dismissed the "dịch lại để bật" (retranslate to enable) hint. */
  hintHidden: boolean;
}

export const noParmap: ParmapState = { status: "none", outDir: null, map: null, previous: null, error: null, hintHidden: false };

export interface AppState {
  doc: { path: string } | null;
  translation: Translation | null;
  recents: RecentView[];
  /** Run log of the documents in the Library (Statistics, estimates); null when not read yet. */
  runStats: RunStats | null;
  /** Translation queue, separate from the open document: opening another document does not touch it. */
  queue: QueueState;
  error: AppError | null;
  notice: string | null;
  settings: Settings;
  settingsLoaded: boolean;
  /** Result of checking the env file for the selected model (Rust), null when not checked yet. */
  envCheck: EnvCheck | null;
  /** Path of the managed model file (Rust `model_config_path`); null until known or when Rust cannot give one. */
  modelConfig: ModelConfigPath | null;
  /** `model_config_path` has answered (with a path or an error): the env file in use is known. */
  modelConfigLoaded: boolean;
  core: { status: "checking" | "ok" | "missing"; info?: CoreInfo; error?: string };
  sidebar: { open: boolean; tab: SidebarTab };
  /** Incremented on each request to put the cursor in the search box (Cmd+F). */
  searchFocus: number;
  parmap: ParmapState;
  /** State of the assistant process (Explain, Chat); null when nothing has been heard from Rust yet. */
  assist: AssistState | null;
  /** Quote card attached to the Chat tab's input box (the toolbar's Ask button). */
  chatContext: ChatContext | null;
  /** Incremented each time the cursor needs to go into the chat input box. */
  chatFocus: number;
}

/** Sidebar tabs: the Reading group (contents, search, pages) and the Working group (translation, glossary, notes, ask AI). */
export type SidebarTab = "outline" | "search" | "pages" | "report" | "glossary" | "notes" | "chat";

export const initialState: AppState = {
  doc: null,
  translation: null,
  recents: [],
  runStats: null,
  queue: emptyQueue,
  error: null,
  notice: null,
  settings: {
    envFile: null,
    model: "",
    corePath: null,
    pages: "",
    noReview: true,
    notify: true,
    ignoreCache: false,
    theme: "system",
    provider: null,
    apiBase: null,
  },
  settingsLoaded: false,
  envCheck: null,
  modelConfig: null,
  modelConfigLoaded: false,
  core: { status: "checking" },
  sidebar: { open: false, tab: "outline" },
  searchFocus: 0,
  parmap: noParmap,
  assist: null,
  chatContext: null,
  chatFocus: 0,
};

export type Action =
  | { type: "open_doc"; path: string }
  /** Close the document, back to the library. The queue keeps running. */
  | { type: "close_doc" }
  | { type: "settings_loaded"; settings: Partial<Settings> }
  | { type: "settings_changed"; settings: Partial<Settings> }
  | { type: "core_checked"; info?: CoreInfo; error?: string }
  | { type: "env_checked"; check: EnvCheck }
  /** null: Rust could not give a location. */
  | { type: "model_config_loaded"; config: ModelConfigPath | null }
  | { type: "recents_loaded"; recents: RecentView[] }
  | { type: "run_stats_loaded"; stats: RunStats }
  | { type: "translation_found"; path: string; mono: string; result: TranslateResult; date: string }
  | { type: "queue"; action: QueueAction }
  | { type: "set_sidebar"; open?: boolean; tab?: SidebarTab }
  | { type: "focus_search" }
  | { type: "dismiss_error" }
  | { type: "set_error"; message: string }
  | { type: "set_notice"; message: string }
  | { type: "dismiss_notice" }
  | { type: "parmap_loading"; outDir: string }
  | { type: "parmap_loaded"; outDir: string; map: ParagraphMap | null; error?: string }
  | { type: "parmap_hint_hidden" }
  | { type: "assist_state"; state: AssistState }
  | { type: "open_chat"; context?: ChatContext | null }
  | { type: "set_chat_context"; context: ChatContext | null };

export { TAIL_LINES } from "./queue";

/** Running job (starting, running, cancelling) for the open document; null if none. */
export const docJob = (state: AppState): QueueJob | null => {
  const job = activeJob(state.queue);
  return job && state.doc && job.pdf === state.doc.path ? job : null;
};

/** Pending job in the queue for the open document. */
export const docWaiting = (state: AppState): QueueJob | null =>
  (state.doc && state.queue.jobs.find((j) => j.pdf === state.doc!.path && j.phase === "waiting")) || null;

/**
 * The core is translating the open document: editing is locked, because it reads edits at start and the paragraphs may change. A rebuild does
 * not lock: it never writes the user's files, and an edit made meanwhile simply waits for the next rebuild.
 */
export const editsLocked = (state: AppState): boolean => {
  const job = docJob(state);
  return job !== null && job.kind !== "rebuild";
};

const translationOf = (result: TranslateResult): Translation | null => {
  const mono = translatedPdfOf(result.outputs);
  return mono ? { mono, result, date: result.finished_at ?? new Date().toISOString() } : null;
};

/** Apply a queue operation; when a job of the open document finishes, update the translation and report errors/notices as before. */
function onQueue(state: AppState, action: QueueAction): AppState {
  const queue = queueReducer(state.queue, action);
  if (queue === state.queue) return state;
  const next = { ...state, queue };
  const id = actionJobId(action);
  const job = queue.jobs.find((j) => j.id === id);
  const mine = !!job && !!state.doc && job.pdf === state.doc.path;
  if (!mine || !job) return next;
  if (action.type === "starting") return { ...next, error: null, notice: null };
  const before = state.queue.jobs.find((j) => j.id === id);
  const ended = !!before && !isFinishedPhase(before.phase) && isFinishedPhase(job.phase);
  if (!ended) return next;
  const rebuild = job.kind === "rebuild";
  const append = job.kind === "append";
  const appendWhat = job.options.retranslate ? "Dịch lại trang" : "Dịch thêm";
  if (job.phase === "done" && job.result) {
    const translation = translationOf(job.result);
    // the map in memory is the previous translation's until the new file is read: "ready" here would count as a map that does not match the PDF
    const parmap: ParmapState =
      translation && state.parmap.outDir === translation.result.out_dir ? { ...state.parmap, status: "loading" } : state.parmap;
    const parts = append
      ? [
          job.result.appended ? `dịch thêm trang ${job.result.appended}` : "",
          job.result.retranslated ? `dịch lại trang ${job.result.retranslated}` : "",
        ].filter(Boolean)
      : [];
    return { ...next, translation, parmap, ...(parts.length ? { notice: `Đã ${parts.join(", ")}.` } : {}) };
  }
  if (job.phase === "cancelled")
    return {
      ...next,
      notice: rebuild
        ? "Đã dừng dựng lại. Bản dịch cũ vẫn còn nguyên."
        : append
          ? `Đã dừng ${appendWhat.toLowerCase()}. Bản dịch cũ vẫn còn nguyên.`
          : "Đã dừng việc dịch.",
    };
  const err = job.error ?? { message: "Không rõ lỗi.", logPath: null, tail: [] };
  if (rebuild) return { ...next, error: { ...err, message: `Dựng lại không thành công: ${err.message} Bản dịch cũ vẫn còn nguyên.` } };
  return {
    ...next,
    error: append ? { ...err, message: `${appendWhat} không thành công: ${err.message} Bản dịch cũ vẫn còn nguyên.` } : err,
  };
}

export function reducer(state: AppState, action: Action): AppState {
  switch (action.type) {
    case "open_doc":
      return { ...state, doc: { path: action.path }, translation: null, error: null, notice: null, parmap: noParmap, chatContext: null };
    case "close_doc":
      return { ...state, doc: null, translation: null, error: null, notice: null, parmap: noParmap, chatContext: null };
    case "settings_loaded":
      return { ...state, settings: { ...state.settings, ...action.settings }, settingsLoaded: true };
    case "settings_changed":
      return { ...state, settings: { ...state.settings, ...action.settings } };
    case "core_checked":
      // neither a result nor an error: being re-checked (not a missing core)
      return {
        ...state,
        core: action.info
          ? { status: "ok", info: action.info }
          : action.error !== undefined
            ? { status: "missing", error: action.error }
            : { status: "checking" },
      };
    case "env_checked":
      return { ...state, envCheck: action.check };
    case "model_config_loaded":
      return { ...state, modelConfig: action.config, modelConfigLoaded: true };
    case "recents_loaded":
      return { ...state, recents: action.recents };
    case "run_stats_loaded":
      return { ...state, runStats: action.stats };
    case "translation_found":
      // the user has opened another document, or a job that just finished has set a newer translation
      if (state.doc?.path !== action.path || state.translation) return state;
      return { ...state, translation: { mono: action.mono, result: action.result, date: action.date } };
    case "queue":
      return onQueue(state, action.action);
    case "set_sidebar":
      return { ...state, sidebar: { open: action.open ?? state.sidebar.open, tab: action.tab ?? state.sidebar.tab } };
    case "focus_search":
      return { ...state, sidebar: { open: true, tab: "search" }, searchFocus: state.searchFocus + 1 };
    case "dismiss_error":
      return { ...state, error: null };
    case "set_error":
      return { ...state, error: { message: action.message, logPath: null, tail: [] } };
    case "set_notice":
      return { ...state, notice: action.message };
    case "dismiss_notice":
      return { ...state, notice: null };
    case "parmap_loading": {
      const same = state.parmap.outDir === action.outDir;
      return {
        ...state,
        parmap: {
          ...noParmap,
          status: "loading",
          outDir: action.outDir,
          map: same ? state.parmap.map : null,
          hintHidden: same && state.parmap.hintHidden,
        },
      };
    }
    case "parmap_loaded": {
      if (state.parmap.outDir !== action.outDir) return state; // another translation has been opened
      const previous =
        state.parmap.map && action.map && state.parmap.map.file.run_started_at !== action.map.file.run_started_at ? state.parmap.map : null;
      const status = action.map ? "ready" : action.error ? "error" : "missing";
      return { ...state, parmap: { ...state.parmap, status, map: action.map, previous, error: action.error ?? null } };
    }
    case "parmap_hint_hidden":
      return { ...state, parmap: { ...state.parmap, hintHidden: true } };
    case "assist_state":
      return { ...state, assist: action.state };
    case "open_chat":
      return {
        ...state,
        sidebar: { open: true, tab: "chat" },
        chatContext: action.context === undefined ? state.chatContext : action.context,
        chatFocus: state.chatFocus + 1,
      };
    case "set_chat_context":
      return { ...state, chatContext: action.context };
  }
}

export const StateContext = createContext<AppState>(initialState);
export const DispatchContext = createContext<Dispatch<Action>>(() => undefined);
export const useAppState = () => useContext(StateContext);
export const useDispatch = () => useContext(DispatchContext);
