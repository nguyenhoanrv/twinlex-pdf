// The app's Translate dialogs (single document and batch) and Settings, plus the path between them: "Đổi model…" opens Settings and then returns to
// the Translate dialog with exactly the in-progress choices. This is the only place (besides the queue's "Thử lại") that calls the controller's translate-enqueue commands.
import { type ReactNode, useCallback, useMemo, useState } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import { covers } from "../library/doc-cover";
import { docView } from "../library/library-model";
import type { Controller } from "../state/controller";
import { activeJob } from "../state/queue";
import { docJob } from "../state/store";
import { type AccountServices, appAccountServices } from "../translate/accounts";
import { baseName } from "../translate/client";
import { BatchTranslateDialog } from "./batch-translate-dialog";
import type { ModelWrite } from "./model-settings";
import { type CountPdf, countPdfChars } from "./pdf-chars";
import { SettingsDialog, type SettingsServices } from "./settings-dialog";
import { type PreselectScope, TranslateDialog, type TranslateRequest } from "./translate-dialog";
import { useTranslateModel } from "./translate-model";
import type { BookView } from "./use-book-plan";
import { appModelServices, type ModelServices } from "./use-model-catalog";

/** Enqueue the translation the user just chose in the Translate dialog. */
export function startTranslation(controller: Pick<Controller, "translate" | "appendPages">, request: TranslateRequest): Promise<boolean> {
  const { pages, append, numPages, estimate, choice, retranslate = null } = request;
  return append && pages
    ? controller.appendPages(pages, numPages, estimate, choice, retranslate)
    : controller.translate(estimate, { ...choice, pages });
}

type Target = { key: number; kind: "doc"; page: number | null; scope: PreselectScope } | { key: number; kind: "batch"; pdfs: string[] };

export interface AppDialogs {
  /** Translate dialog of the open document; `page` is preselected: its chapter (the "chưa dịch" banner, a citation), or the page alone (`scope` "page"). */
  openTranslate(page?: number | null, scope?: PreselectScope): void;
  /** Batch Translate dialog for the documents selected in the Library. */
  openBatch(pdfs: string[]): void;
  /** `tab` picks the section to open on. */
  openSettings(tab?: unknown): void;
  element: ReactNode;
}

interface Options {
  onOnboarding?(): void;
  /** A translation chosen in one of the dialogs went into the queue. */
  onStarted?(): void;
  countPdf?: CountPdf;
  settingsServices?: SettingsServices;
  modelServices?: ModelServices;
  accountServices?: AccountServices;
}

export function useAppDialogs(
  controller: Controller,
  book: BookView,
  { onOnboarding, onStarted, countPdf = countPdfChars, settingsServices, modelServices, accountServices }: Options = {},
): AppDialogs {
  const { state, dispatch } = controller;
  const [target, setTarget] = useState<Target | null>(null);
  const [translateOpen, setTranslateOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** Settings opened from "Đổi model…": closing Settings reopens the Translate dialog. */
  const [backToTranslate, setBackToTranslate] = useState(false);

  const openTranslate = useCallback((page: number | null = null, scope: PreselectScope = "chapter") => {
    setTarget({ key: Date.now(), kind: "doc", page, scope });
    setTranslateOpen(true);
  }, []);
  const openBatch = useCallback((pdfs: string[]) => {
    if (!pdfs.length) return;
    setTarget({ key: Date.now(), kind: "batch", pdfs });
    setTranslateOpen(true);
  }, []);
  const [settingsTab, setSettingsTab] = useState<"ai" | "app">();
  const openSettings = useCallback(
    (tab?: unknown) => {
      // also used as a click handler, so anything else means the usual section
      setSettingsTab(tab === "ai" || tab === "app" ? tab : undefined);
      setBackToTranslate(translateOpen);
      setTranslateOpen(false);
      setSettingsOpen(true);
    },
    [translateOpen],
  );
  const closeSettings = () => {
    setSettingsOpen(false);
    if (backToTranslate) setTranslateOpen(true);
    setBackToTranslate(false);
  };
  const closeTranslate = () => setTranslateOpen(false);

  const applyWrite = ({ patch, check }: ModelWrite) => {
    // an explicit write of the app's model configuration applies right away, even if Settings is then closed without Save
    controller.changeSettings(patch);
    dispatch({ type: "model_config_loaded", config: { path: patch.envFile, exists: true } });
    if (check) dispatch({ type: "env_checked", check });
  };
  const modelChoice = useTranslateModel({
    active: translateOpen && !!target,
    settings: state.settings,
    managed: state.modelConfig,
    keyVars: state.envCheck?.keyVarsPresent ?? [],
    modelServices: modelServices ?? appModelServices,
    accountServices: accountServices ?? appAccountServices,
    onPick: (values) => controller.changeSettings(values),
    onWritten: applyWrite,
    onAccountsChanged: () => void controller.recheckEnv(),
    onKeyCleared: () => void controller.recheckEnv(),
  });

  const history = state.runStats?.runs ?? [];
  const managedPath = state.modelConfig?.path ?? null;
  const modelContext = useMemo(() => ({ managedPath }), [managedPath]);
  const batchDocs = useMemo(
    () =>
      target?.kind === "batch"
        ? target.pdfs.flatMap((pdf) => state.recents.filter((r) => r.pdf === pdf).map((r) => docView(r, state.queue)))
        : [],
    [target, state.recents, state.queue],
  );

  const element = (
    <>
      {target?.kind === "doc" && state.doc && (
        <TranslateDialog
          key={target.key}
          open={translateOpen}
          fileName={baseName(state.doc.path)}
          settings={state.settings}
          envCheck={state.envCheck}
          core={state.core}
          modelContext={modelContext}
          history={history}
          translation={state.translation}
          book={book}
          media={<CoverImage pdf={state.doc.path} title={baseName(state.doc.path)} loader={covers} small />}
          modelChoice={modelChoice}
          preselectPage={target.page}
          preselectScope={target.scope}
          queueBusy={!!activeJob(state.queue) && !docJob(state)}
          onOpenSettings={openSettings}
          onStart={(request) => {
            closeTranslate();
            void startTranslation(controller, request).then((queued) => queued && onStarted?.());
          }}
          onClose={closeTranslate}
        />
      )}
      {target?.kind === "batch" && (
        <BatchTranslateDialog
          key={target.key}
          open={translateOpen}
          docs={batchDocs}
          settings={state.settings}
          envCheck={state.envCheck}
          core={state.core}
          modelContext={modelContext}
          history={history}
          queueBusy={!!activeJob(state.queue)}
          countPdf={countPdf}
          modelChoice={modelChoice}
          onOpenSettings={openSettings}
          onStart={(items, choice) => {
            closeTranslate();
            void controller.translateFiles(items, choice).then((added) => added > 0 && onStarted?.());
          }}
          onClose={closeTranslate}
        />
      )}
      <SettingsDialog
        open={settingsOpen}
        initialTab={settingsTab}
        settings={state.settings}
        core={state.core}
        services={settingsServices}
        modelConfig={state.modelConfig}
        modelServices={modelServices}
        accountServices={accountServices}
        onAccountsChanged={() => void controller.recheckEnv()}
        onModelSaved={applyWrite}
        onKeyCleared={() => void controller.recheckEnv()}
        onSave={(draft) => {
          controller.changeSettings(draft);
          // the controller does not re-check by itself when the value is unchanged: re-check so Settings and the app both see the new state
          void controller.recheckCore();
          if (draft.model === undefined) void controller.recheckEnv();
        }}
        onAppChange={(patch) => controller.changeSettings(patch)}
        onOnboarding={onOnboarding}
        onClose={closeSettings}
      />
    </>
  );

  return { openTranslate, openBatch, openSettings, element };
}
