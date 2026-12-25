// Runs the real UI in a plain browser: Tauri's own mock answers the calls that Rust answers in the app, from the files of make-book.py.
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";

const HOME = "/perf";
const OUT = `${HOME}/book-vi`;
const MONO = `${OUT}/book.vi.mono.pdf`;
const ENV = `${HOME}/model.env`;

const json = async (name: string) => (await fetch(`/book/${name}.json`)).json();
const bytes = async (path: string) => (await fetch(`/book/${path.split("/").pop()}`)).arrayBuffer();

let run = 1;
const result = () => ({
  status: "ok",
  input: `${HOME}/book.pdf`,
  out_dir: OUT,
  outputs: [MONO],
  run_id: `r${run}`,
  run_ids: ["r1"],
  title: "Speed test",
  title_vi: "Sách đo tốc độ",
  model: "openai/stub",
  finished_at: `2026-01-0${run}T10:00:00+07:00`,
});

const settings: Record<string, unknown> = { envFile: ENV, model: "openai/stub", provider: "openai" };

const answers: Record<string, (args: Record<string, unknown>) => unknown> = {
  "plugin:store|load": () => 1,
  "plugin:store|get": ({ key }) => [settings[key as string] ?? null, (key as string) in settings],
  "plugin:app|version": () => "0.0.0",
  "plugin:fs|exists": () => true,
  "plugin:fs|stat": () => ({ isFile: true, isDirectory: false, isSymlink: false, size: 6_000_000, mtime: 0, atime: 0, birthtime: 0 }),
  model_config_path: () => ({ path: ENV, exists: true }),
  core_info: () => ({
    command: { source: "bundled", program: "twinlex", prefix: [], cwd: null, display: "twinlex" },
    version: "0.0.0",
    skipped: [],
  }),
  check_env_file: () => ({
    status: "ok",
    message: null,
    model: "openai/stub",
    missing: [],
    signedOut: [],
    keyVarsPresent: [],
    unverified: [],
  }),
  update_support: () => "notSelfUpdating",
  list_accounts: () => [],
  list_run_stats: () => [],
  list_recents: () => [
    {
      pdf: `${HOME}/book.pdf`,
      out_dir: OUT,
      date: result().finished_at,
      total_pages: 500,
      model: "openai/stub",
      pages: null,
      status: "ok",
      opened_at: result().finished_at,
      last_page: null,
      last_read_at: null,
      title: "Speed test",
      title_vi: "Sách đo tốc độ",
      pdf_exists: true,
      outputs_exist: true,
    },
  ],
  probe_translation: () => ({ result: result(), out_dir: OUT, mono: MONO }),
  load_paragraph_map: () => json("paragraphs"),
  load_rebuild_baseline: () => json("baseline"),
  load_notes: () => json("notes"),
  load_overrides: () => json("overrides"),
  load_chat: () => ({ version: 2, messages: [] }),
  load_user_glossary: () => [],
  load_review: () => [],
  // a rebuild that is over at once: what is measured is the app taking over the new PDF
  start_translate: ({ jobId }) => {
    run += 1;
    const send = async () => {
      await emit("translate://event", { job_id: jobId, event: { type: "stage", stage: "translate", message: "" } });
      await emit("translate://event", { job_id: jobId, event: { type: "done", result: result() } });
      await emit("translate://exit", { job_id: jobId, code: 0, cancelled: false });
    };
    setTimeout(() => void send(), 100);
  },
};

mockWindows("main");
mockIPC(
  (command, args) => {
    // the file plugin sends the path in a header, which the mock does not pass on: see `readFile` below
    if (answers[command]) return answers[command]((args ?? {}) as Record<string, unknown>);
    return null;
  },
  { shouldMockEvents: true },
);
const internals = (window as unknown as { __TAURI_INTERNALS__: { invoke: (...a: unknown[]) => Promise<unknown> } }).__TAURI_INTERNALS__;
const invoke = internals.invoke;
internals.invoke = async (command, args, options) => {
  if (command !== "plugin:fs|read_file") return invoke(command, args, options);
  const path = (args as { path?: string } | undefined)?.path ?? (options as { headers?: { path?: string } })?.headers?.path;
  return bytes(decodeURIComponent(path ?? ""));
};

void import("../src/main");
