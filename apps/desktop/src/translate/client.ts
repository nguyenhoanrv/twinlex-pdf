// The contract between the app and the core `twinlex translate --progress-json` lives in packages/contracts/schema/ (progress-event, result,
// recents). The types here are generated from it (@twinlex/contracts) under their old names, narrowed where the app already relies on it.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { type ModelCatalog, ModelCatalogSchema } from "@twinlex/contracts/model-catalog";
import type * as progressEvent from "@twinlex/contracts/progress-event";
import type * as recents from "@twinlex/contracts/recents";
import type * as result from "@twinlex/contracts/result";
import type { SourceChoice } from "./source-lang";

export type Stage = progressEvent.Stage;

/** The passes present in `usage` (the map keys in the schema). */
export type PassName = "glossary" | "draft" | "review";

/** `cost_usd`: money (USD) reported by the provider; null when the price is unknown. The writer always writes this key, so it is required here. */
export type PassUsage = Omit<result.PassUsage, "cost_usd"> & { cost_usd: number | null };

/** Counters of the review proxy in one run (`proxy_stats` of result.json). `reviewed`, `rejected` count requests (batches); `changed`, `reviewed_items`, `changed_items` count paragraphs; `resume` is the number of paragraphs recovered from an unfinished run; `override`, `memory`, `llm_items` are the paragraph sources (manual edit, translation memory, LLM call). */
export type ProxyStats = Required<result.ProxyStats>;

/** Time (seconds) of the steps the app shows; null when that step did not run (`timing` is a map in the schema). */
export interface RunTiming {
  ocr_s: number | null;
  glossary_s: number | null;
  translate_s: number | null;
  map_s: number | null;
}

/** One part of a book translated in parts (`segments` in result.json). USD is null when the provider reports no price. */
export type Segment = result.Segment;

/** Keys of `result.json` that the app types differently from the schema (see `TranslateResult`). */
type AppResultKeys =
  | "version"
  | "pages"
  | "model"
  | "review_model"
  | "elapsed_s"
  | "outputs"
  | "run_id"
  | "run_ids"
  | "title"
  | "title_vi"
  | "usage"
  | "timing"
  | "first_run"
  | "proxy_stats";

/**
 * `result.json` as the app uses it (through `probe_translation` and the `done` event). The generated type is faithful to every old version; the app keeps
 * the declarations it already relied on: `outputs`, `run_id`, `run_ids`, `title`, `title_vi` required, while `version`, `pages`, `model`,
 * `review_model`, `elapsed_s` are optional (test fake data and unfinished translations lack them). Types only: nothing checks this at runtime.
 */
export type TranslateResult = Omit<result.TranslateResult, AppResultKeys> &
  Partial<Pick<result.TranslateResult, "version" | "pages" | "model" | "review_model" | "elapsed_s">> &
  Required<Pick<result.TranslateResult, "outputs" | "run_id" | "run_ids" | "title" | "title_vi">> & {
    usage?: Partial<Record<PassName, PassUsage>>;
    timing?: Partial<RunTiming>;
    /** Rebuild (`--rebuild`): information about the first translation. */
    first_run?: Partial<Pick<TranslateResult, "model" | "usage" | "cost_usd" | "elapsed_s" | "finished_at">>;
    proxy_stats?: ProxyStats;
  };

export interface Probe {
  result: TranslateResult;
  out_dir: string;
  mono: string;
}

/** new: a PDF opened or dropped into the app but not translated yet; needs_retranslate: result.json is not in the core's current format (Rust `result_state`). */
export type RecentStatus = recents.RecentStatus;

/**
 * One entry of `recents.json`. The schema allows nullable keys to be absent (old files); Rust always sends and writes all of them (null when absent), so
 * here every key is required. `last_page`, `last_read_at`: the page being read (from 1) and the time of the last page change, set only by `setLastPage`; Rust keeps
 * the old values when the entry is rewritten. `title`, `title_vi`: document title taken from result.json (Rust cleans it and cuts it to 300 characters).
 */
export type RecentEntry = Required<Omit<recents.RecentEntry, "added_at">> & Pick<recents.RecentEntry, "added_at">;

export interface RecentView extends RecentEntry {
  pdf_exists: boolean;
  outputs_exist: boolean;
}

export const probeTranslation = (pdfPath: string) => invoke<Probe | null>("probe_translation", { pdfPath });
export const listRecents = () => invoke<RecentView[]>("list_recents");
export const addRecent = (entry: RecentEntry) => invoke<void>("add_recent", { entry });
export const removeRecent = (pdf: string) => invoke<void>("remove_recent", { pdf });
/** Points the `oldPdf` entry at the file the user chose; `no_translation`: nothing changed, ask again with `untranslated`. */
export const relinkRecent = (oldPdf: string, newPdf: string, untranslated: boolean) =>
  invoke<"done" | "no_translation">("relink_recent", { oldPdf, newPdf, untranslated });
/** Remembers the page being read for the `pdf` entry already in the library; true if an entry was updated (Rust does not create new entries). */
export const setLastPage = (pdf: string, page: number) => invoke<boolean>("set_last_page", { pdf, page });

/**
 * One line of the `--progress-json` stream. `cost_usd` of `stage` and `progress`: money the run has spent so far, never decreasing; the last event
 * before `done` equals `result.cost_usd`; null when the provider reports no price (the current core always writes this key). `done.result`
 * carries the app's `TranslateResult` type.
 */
export type TranslateEvent =
  | (Omit<progressEvent.StageEvent, "cost_usd"> & { cost_usd: number | null })
  | (Omit<progressEvent.ProgressEvent, "cost_usd"> & { cost_usd: number | null })
  | (Omit<progressEvent.DoneEvent, "result"> & { result: TranslateResult })
  | progressEvent.ErrorEvent;

/** Payload of the three `translate://` channels (Rust `translate.rs`): every event carries the `job_id` of the job that produced it. */
export interface JobEventPayload {
  job_id: string;
  event: TranslateEvent;
}
export interface JobStderrPayload {
  job_id: string;
  line: string;
}
export interface JobExitPayload {
  job_id: string;
  code: number | null;
  cancelled: boolean;
}

/** How already translated pages are translated again (`--retranslate`): `reuse` lays them out again from the translation memory (near zero cost),
 * `fresh` sends their paragraphs to the LLM again. Hand edits win either way. */
export type RetranslateMode = "reuse" | "fresh";

export interface TranslateOptions {
  /** The managed model file; null makes Rust pass `--env-file /dev/null`. */
  envFile?: string | null;
  /** Model for both translation and review (`--model`). */
  model?: string | null;
  pages?: string | null;
  noReview?: boolean;
  ignoreCache?: boolean;
  /** `--source-lang`; `auto` when missing. Rust does not send this flag for rebuild or append: the core uses the language of the existing translation. */
  sourceLang?: SourceChoice;
  out?: string | null;
  corePath?: string | null;
  /** Rebuild an existing translation (`--rebuild`): Rust drops `pages` and `ignoreCache`, the core reuses the pages of the previous run. */
  rebuild?: boolean;
  /** Append (`--append`): `pages` are the pages to add (required, non-empty), `out` is the folder of the existing translation; Rust drops `ignoreCache`. */
  append?: boolean;
  /** With `append`: the already translated pages of `pages` are translated again in this mode; null or missing skips them. */
  retranslate?: RetranslateMode | null;
}

/** custom: a path set by the user; repo: `uv run` in the source tree; installed: an install on PATH. */
export type CoreSource = "custom" | "repo" | "installed";

export interface CoreInfo {
  command: { source: CoreSource; program: string; prefix: string[]; cwd: string | null; display: string };
  version: string;
  /** Cores earlier in the order that were rejected, with the reason. */
  skipped: string[];
}

export type EnvStatus = "ok" | "no_file" | "not_found" | "unreadable" | "missing_key" | "signed_out" | "invalid_model";

/** Result of Rust's env file check: only whether a key is present, the variable name and the model name; never the key value. */
export interface EnvCheck {
  status: EnvStatus;
  message: string | null;
  /** Model the core will use: the model in Settings, if empty the env file's, then the core's default. */
  model: string;
  fileModel: string | null;
  reviewModel: string | null;
  glossaryModel: string | null;
  customApiBase: boolean;
  /** `keyVar`: what to set, "A" or "A, hoặc B + C". */
  missing: { model: string; keyVar: string }[];
  /** Models whose account is not signed in, or whose sign-in has ended (`expired`). */
  signedOut: { model: string; account: string; label: string; expired: boolean }[];
  /** Names (never values) of the providers' variables in the file that hold a real value. */
  keyVarsPresent: string[];
  /** Models Rust could not check: a provider the catalog does not list, or a core that gives no catalog. */
  unverified: string[];
}

/** `corePath`: the core that is asked for the provider table when none has been loaded yet. */
export const checkEnvFile = (envFile: string | null, model: string | null, corePath: string | null) =>
  invoke<EnvCheck>("check_env_file", { envFile, model, corePath });

/** The env file the app manages itself (`secrets/model.env`, keys only) and whether it exists yet; its content never reaches the web UI. */
export interface ModelConfigPath {
  path: string;
  exists: boolean;
}

/**
 * The whole intended state of the managed file (Rust `SaveRequest`). `apiBase` present: a self-chosen endpoint ("Khác"); absent: no endpoint.
 * `values`: variables of a provider (names from the catalog) and what to store in them; whatever else the file holds is kept.
 */
export interface ModelSaveRequest {
  apiBase?: string;
  values?: Record<string, string>;
}

/** Rust `CatalogRequest`: without `provider` the provider table only; `live` asks the provider itself with the keys of the managed file. */
export interface CatalogRequest {
  provider?: string;
  live?: boolean;
  baseUrl?: string;
  corePath?: string;
}

export const modelConfigPath = () => invoke<ModelConfigPath>("model_config_path");
/** Writes the managed file (Rust validates everything and restarts the reading assistant); returns only the path. */
export const saveModelConfig = (request: ModelSaveRequest) => invoke<{ path: string }>("save_model_config", { request });
export const clearModelKey = (keyVar: string) => invoke<{ path: string }>("clear_model_key", { keyVar });

/** Providers, or one provider's models, from the core's `catalog` command; Rust forwards the JSON unchanged, so it is validated here. */
export async function fetchCatalog(request: CatalogRequest): Promise<ModelCatalog> {
  const raw = await invoke<unknown>("fetch_catalog", { request });
  const parsed = ModelCatalogSchema.safeParse(raw);
  if (!parsed.success) throw new Error("Danh mục model của lõi sai dạng.");
  return parsed.data;
}

/** Result of the core's `twinlex check` (key masked): `price_known` means the model has a price. */
export interface ConnectionCheck {
  ok: boolean;
  model: string | null;
  latency_s: number | null;
  price_known: boolean | null;
  error: string | null;
}

/** Sends the cheapest request to the model through the core to check the key and connection; Rust makes no network calls itself. */
export const checkConnection = (envFile: string | null, model: string | null, corePath: string | null) =>
  invoke<ConnectionCheck>("check_connection", { envFile, model, corePath });

export const coreInfo = (corePath?: string | null) => invoke<CoreInfo>("core_info", { corePath: corePath ?? null });
/** Runs a job; Rust refuses while another job is running (only one translating core at a time). `jobId` is attached to every event of the job. */
export const startTranslate = (jobId: string, input: string, options: TranslateOptions) =>
  invoke<void>("start_translate", { jobId, input, options });
/** Stops exactly job `jobId`; other running jobs are not touched. */
export const cancelTranslate = (jobId: string) => invoke<void>("cancel_translate", { jobId });

export interface TranslateListeners {
  onEvent(jobId: string, event: TranslateEvent): void;
  onStderr(jobId: string, line: string): void;
  onExit(jobId: string, info: { code: number | null; cancelled: boolean }): void;
}

/** Subscribes to Rust's three event channels; returns the unsubscribe function. Payloads without `job_id` (old core or app) are dropped. */
export async function onTranslate(listeners: TranslateListeners): Promise<UnlistenFn> {
  const ok = (p: { job_id?: unknown } | null | undefined): p is { job_id: string } => typeof p?.job_id === "string" && p.job_id !== "";
  const unlisten = await Promise.all([
    listen<JobEventPayload>(
      "translate://event",
      (e) => ok(e.payload) && e.payload.event && listeners.onEvent(e.payload.job_id, e.payload.event),
    ),
    listen<JobStderrPayload>(
      "translate://stderr",
      (e) => ok(e.payload) && listeners.onStderr(e.payload.job_id, String(e.payload.line ?? "")),
    ),
    listen<JobExitPayload>(
      "translate://exit",
      (e) => ok(e.payload) && listeners.onExit(e.payload.job_id, { code: e.payload.code ?? null, cancelled: !!e.payload.cancelled }),
    ),
  ]);
  return () => unlisten.forEach((fn) => fn());
}

export interface ExportReport {
  annotations: number;
  skipped: { id: string; reason: string }[];
  /** The written file. */
  out_path: string;
}

/**
 * Exports highlights and notes as a PDF with annotations (`twinlex annotate`). Rust checks that `outDir` is known, `pdf` is the
 * original (side src) or the mono output in `outDir` (side dst), and `outPath` is a .pdf file; the core writes the file itself.
 */
export const exportNotes = (args: { pdf: string; outDir: string; side: "src" | "dst"; outPath: string; corePath: string | null }) =>
  invoke<ExportReport>("export_notes", args);

export const STAGE_LABELS: Record<Stage, string> = {
  prepare: "Tải phần cần cho lần dịch đầu",
  ocr: "Nhận dạng chữ trong bản scan",
  glossary: "Rút và soát bảng thuật ngữ",
  translate: "Dịch và dựng lại PDF",
};

/**
 * Paths come from the operating system: macOS `/Users/a/b.pdf`, Windows `C:\Users\a\b.pdf` (the file picker returns `\`). The functions below
 * split on both separators and join with the separator of the original path, so the strings match the paths Rust builds (`Path::join`).
 */
const SEPARATORS = /[\\/]/;

function separatorOf(path: string): string {
  return /^[A-Za-z]:\\|^\\\\/.test(path) || (path.includes("\\") && !path.includes("/")) ? "\\" : "/";
}

export function baseName(path: string): string {
  return path.split(SEPARATORS).pop() ?? path;
}

/** Parent folder; the parent of a name at a drive root is `C:\`, at the root or with no folder it is `/` as before. */
export function dirName(path: string): string {
  const i = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  const parent = i <= 0 ? "/" : path.slice(0, i);
  return /^[A-Za-z]:$/.test(parent) ? parent + "\\" : parent;
}

/** Joins a folder with name parts (`joinPath(dir, "a", "b.txt")`) using the separator of `dir`. */
export function joinPath(dir: string, ...parts: string[]): string {
  const sep = separatorOf(dir);
  return [dir.replace(/[\\/]+$/, ""), ...parts].join(sep);
}

export function stem(path: string): string {
  return baseName(path).replace(/\.pdf$/i, "");
}

/** The core's default output folder: `<name>-vi/` next to the original file. */
export function defaultOutDir(pdfPath: string): string {
  return joinPath(dirName(pdfPath), `${stem(pdfPath)}-vi`);
}

/** The translated PDF among a result's `outputs`; null when the run wrote none. */
export function translatedPdfOf(outputs: string[]): string | null {
  return outputs.find((p) => p.endsWith(".vi.mono.pdf")) ?? null;
}

/** Opens in Preview a file `exportNotes` just wrote in this session (Rust rejects other paths). */
export const openExported = (path: string) => invoke<void>("open_exported", { path });

/**
 * The user quits the app (Cmd+Q, closing the last window): Rust holds the app and emits this event so the UI can finish writing notes,
 * chat and edits before quitting. Rust quits by itself after a few seconds even if the UI does not answer.
 */
export const onExitRequested = (fn: () => void): Promise<UnlistenFn> => listen("app://exit-requested", () => fn());
/** An item picked in the macOS app menu (see `app_menu.rs`). */
export const onAppMenu = (fn: (item: "settings" | "check-updates") => void): Promise<UnlistenFn> =>
  listen<"settings" | "check-updates">("app://menu", (e) => fn(e.payload));
/** Tells Rust everything has been written and it can quit. */
export const exitAfterFlush = () => invoke<void>("exit_after_flush");
