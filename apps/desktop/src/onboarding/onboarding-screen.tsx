// Welcome screen: a real page on the left, what to do on the right, in two steps (choose the AI, then optionally trial-translate page 1 of
// the sample paper). Shown
// automatically at startup when no model was ever set up (`useOnboarding`); can be reopened from Settings
// ("Hướng dẫn cài đặt").

import { useState } from "react";
import { Button } from "@/components/ui/button";
import type { ModelWrite } from "../dialogs/model-settings";
import { appModelServices, type ModelServices } from "../dialogs/use-model-catalog";
import { type CoverLoader, covers } from "../library/doc-cover";
import { Logo } from "../shell/app-sidebar";
import { useWindowButtons } from "../shell/window-chrome";
import type { Controller } from "../state/controller";
import { isAppMode, managedEnvFile, modelArg, settingsNotices } from "../state/settings";
import type { AppState } from "../state/store";
import { toasts } from "../state/toasts";
import { type AccountServices, appAccountServices } from "../translate/accounts";
import type { ConnectionCheck } from "../translate/client";
import { appOnboardingServices, errorText, type OnboardingServices } from "./onboarding-services";
import { StepModel, type Way } from "./step-model";
import { StepTrial } from "./step-trial";
import { useTrial } from "./use-trial";
import { WelcomePage } from "./welcome-page";

type OnboardingController = Pick<Controller, "state" | "dispatch" | "changeSettings" | "openPdf" | "cancelJob">;

interface Props {
  controller: OnboardingController;
  services?: OnboardingServices;
  modelServices?: ModelServices;
  accountServices?: AccountServices;
  /** Deadline of a catalog call (tests shorten it). */
  catalogTimeoutMs?: number;
  /** Renders the trial page (tests replace it). */
  loader?: CoverLoader;
  /** Leave the Welcome screen (skip, done, or open a document). */
  onClose(): void;
}

/** Step 1 is done: the managed file is saved and its check gives no error (model, key or base URL missing), the same rules as `settingsNotices`. */
export function setupDone(state: Pick<AppState, "settings" | "envCheck" | "modelConfig">): boolean {
  const { settings, envCheck, modelConfig } = state;
  const managedPath = modelConfig?.path ?? null;
  if (!isAppMode(settings.envFile, managedPath) || !modelConfig?.exists || !envCheck) return false;
  return !settingsNotices(settings, envCheck, { managedPath }).some((n) => n.level === "error");
}

export function OnboardingScreen({
  controller,
  services = appOnboardingServices,
  modelServices = appModelServices,
  accountServices = appAccountServices,
  catalogTimeoutMs,
  loader = covers,
  onClose,
}: Props) {
  const { state, dispatch, changeSettings, openPdf, cancelJob } = controller;
  const windowButtons = useWindowButtons();
  const [step, setStep] = useState(0);
  const [way, setWay] = useState<Way | null>(null);
  const [connection, setConnection] = useState<ConnectionCheck | null>(null);
  const trial = useTrial(controller, services, step === 1);
  const ready = setupDone(state);
  // only the managed file is checked and handed to the core; an older user's own env file counts as none
  const envFile = managedEnvFile(state.settings.envFile, state.modelConfig?.path);
  const tried = step === 1 && trial.mono !== null;

  const leave = () => {
    onClose();
    if (ready) toasts.show("Đã sẵn sàng. Kéo thả PDF vào cửa sổ hoặc bấm Mở PDF để bắt đầu dịch.");
  };
  const open = (pdf: string) => {
    openPdf(pdf);
    onClose();
  };
  const openOwn = async () => {
    const pdf = await services.pickPdf().catch(() => null);
    if (pdf) open(pdf);
  };
  const pickCore = async () => {
    const path = await services.pickFile("Chọn chương trình twinlex").catch(() => null);
    if (!path) return;
    changeSettings({ corePath: path });
    dispatch({ type: "core_checked" });
    services.checkCore(path).then(
      (info) => dispatch({ type: "core_checked", info }),
      (error: unknown) => dispatch({ type: "core_checked", error: errorText(error) }),
    );
  };

  const onWritten = ({ patch, check }: ModelWrite) => {
    changeSettings(patch);
    dispatch({ type: "model_config_loaded", config: { path: patch.envFile, exists: true } });
    if (check) dispatch({ type: "env_checked", check });
  };
  // A key was removed, or an account signed in or out: the app's check must see it.
  const recheck = () => {
    if (!envFile) return;
    services.checkEnv(envFile, modelArg(state.settings.model), state.settings.corePath).then(
      (check) => dispatch({ type: "env_checked", check }),
      (error: unknown) => console.warn("Không kiểm được cấu hình model:", errorText(error)),
    );
  };

  return (
    <main
      className="grid h-screen grid-cols-[minmax(0,1.12fr)_minmax(400px,1fr)] grid-rows-[minmax(0,1fr)] bg-background max-[760px]:grid-cols-1 max-[760px]:grid-rows-[250px_minmax(0,1fr)]"
      aria-label="Cài đặt lần đầu"
    >
      {step === 1 && trial.pdf ? (
        <WelcomePage
          key={trial.mono ? "done" : "try"}
          page={{
            kind: "trial",
            pdf: trial.pdf,
            mono: trial.mono,
            progress: trial.job && trial.busy && trial.job.stage !== "prepare" ? Math.min(100, Math.max(0, trial.job.percent)) : null,
          }}
          loader={loader}
          windowButtons={windowButtons}
        />
      ) : (
        <WelcomePage key="sample" page={{ kind: "sample" }} loader={loader} windowButtons={windowButtons} />
      )}
      <div className="grid min-h-0 min-w-0 grid-rows-[60px_minmax(min-content,1fr)_auto] overflow-y-auto bg-card px-[clamp(24px,4vw,56px)]">
        <header className="flex items-center gap-2">
          <Logo className="size-[26px]" />
          <b className="font-serif font-semibold">Twinlex PDF</b>
          <span className="flex-1" />
          <span className="text-muted-foreground">Bước {step + 1}/2</span>
        </header>
        <div className="mx-auto grid w-full max-w-[460px] content-center gap-5 py-6" aria-live="polite">
          {step === 0 ? (
            <StepModel
              key={way ?? "pick"}
              state={state}
              services={modelServices}
              accountServices={accountServices}
              way={way}
              onWay={setWay}
              ready={ready}
              onWritten={onWritten}
              onKeyCleared={recheck}
              onAccountsChanged={recheck}
              onChecked={setConnection}
              onPickCore={() => void pickCore()}
              onNext={() => {
                setWay(null);
                setStep(1);
              }}
              catalogTimeoutMs={catalogTimeoutMs}
            />
          ) : (
            <StepTrial
              key={trial.mono ? "done" : "try"}
              state={state}
              trial={trial}
              priceKnown={connection?.price_known ?? null}
              ready={ready}
              onStop={(id) => void cancelJob(id)}
              onChangeAi={() => setStep(0)}
              onOpenOwn={() => void openOwn()}
              onReadSample={() => trial.pdf && open(trial.pdf)}
            />
          )}
        </div>
        <footer className="mx-auto w-full max-w-[460px] pb-5">
          <Button type="button" variant="ghost" className="-ml-2" onClick={leave}>
            {tried ? "Vào Thư viện" : step === 1 ? "Bỏ qua, vào Thư viện" : "Để sau, vào Thư viện"}
          </Button>
        </footer>
      </div>
    </main>
  );
}
