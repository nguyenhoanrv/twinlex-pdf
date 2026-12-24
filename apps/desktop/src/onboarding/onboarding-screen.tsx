// Welcome screen: two steps (configure and test the model in the app, optionally trial-translate one page). Shown
// automatically at startup when the model configuration, key or core is missing (`useOnboarding`); can be reopened from Settings
// ("Hướng dẫn cài đặt").

import { cn } from "cn";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Progress, ProgressLabel } from "@/components/ui/progress";
import type { ModelWrite } from "../dialogs/model-settings";
import { appModelServices, type ModelServices } from "../dialogs/use-model-catalog";
import type { Controller } from "../state/controller";
import { isAppMode, managedEnvFile, modelArg, settingsNotices } from "../state/settings";
import type { AppState } from "../state/store";
import { toasts } from "../state/toasts";
import { type AccountServices, appAccountServices } from "../translate/accounts";
import type { ConnectionCheck } from "../translate/client";
import { appOnboardingServices, errorText, type OnboardingServices } from "./onboarding-services";
import { StepModel } from "./step-model";
import { StepTrial } from "./step-trial";

export const STEPS = ["Cấu hình model", "Dịch thử một trang (tùy chọn)"] as const;
/** Continue button label for each step. */
export const NEXT_LABELS = ["Sang bước dịch thử", "Vào Thư viện"] as const;

type OnboardingController = Pick<Controller, "state" | "dispatch" | "changeSettings" | "openPdf" | "cancelJob">;

interface Props {
  controller: OnboardingController;
  services?: OnboardingServices;
  modelServices?: ModelServices;
  accountServices?: AccountServices;
  /** Deadline of a catalog call (tests shorten it). */
  catalogTimeoutMs?: number;
  /** Leave the Welcome screen (Skip, done, or open the trial-translated document). */
  onClose(): void;
}

/** Step 1 is done: the managed file is saved and its check gives no error (model, key or base URL missing), the same rules as `settingsNotices`. */
export function setupDone(state: Pick<AppState, "settings" | "envCheck" | "modelConfig">): boolean {
  const { settings, envCheck, modelConfig } = state;
  const managedPath = modelConfig?.path ?? null;
  if (!isAppMode(settings.envFile, managedPath) || !modelConfig?.exists || !envCheck) return false;
  return !settingsNotices(settings, envCheck, { managedPath }).some((n) => n.level === "error");
}

function StepBar({ step }: { step: number }) {
  return (
    <ol className="grid grid-cols-2 gap-2" aria-label="Các bước cài đặt">
      {STEPS.map((title, i) => (
        <li key={title} aria-current={i === step ? "step" : undefined}>
          <Progress
            value={i <= step ? 100 : 0}
            className={cn("flex-col-reverse gap-1.5", i < step && "[&_[data-slot=progress-indicator]]:bg-emerald-600")}
          >
            <ProgressLabel
              className={
                i === step
                  ? "text-[13px] font-semibold text-foreground"
                  : i < step
                    ? "text-[13px] font-semibold text-emerald-700 dark:text-emerald-400"
                    : "text-[13px] font-semibold text-muted-foreground"
              }
            >
              {i + 1}. {title}
            </ProgressLabel>
          </Progress>
        </li>
      ))}
    </ol>
  );
}

export function OnboardingScreen({
  controller,
  services = appOnboardingServices,
  modelServices = appModelServices,
  accountServices = appAccountServices,
  catalogTimeoutMs,
  onClose,
}: Props) {
  const { state, dispatch, changeSettings } = controller;
  const [step, setStep] = useState(0);
  const [connection, setConnection] = useState<ConnectionCheck | null>(null);
  const [trialBusy, setTrialBusy] = useState(false);
  // only the managed file is checked and handed to the core; an older user's own env file counts as none
  const envFile = managedEnvFile(state.settings.envFile, state.modelConfig?.path);

  const blocked = step === 0 ? !setupDone(state) : trialBusy;
  const next = () => {
    if (step < STEPS.length - 1) return setStep(step + 1);
    onClose();
    toasts.show("Đã sẵn sàng. Kéo thả PDF vào cửa sổ hoặc bấm Mở PDF để bắt đầu dịch.");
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
    <main className="h-screen overflow-y-auto bg-background" aria-label="Cài đặt lần đầu">
      <div className="mx-auto grid max-w-[640px] gap-5 px-5 py-10">
        <div className="grid justify-items-start gap-2">
          <span
            className="mb-2 grid size-10 place-items-center rounded-[11px] bg-primary text-sm font-bold text-primary-foreground"
            aria-hidden
          >
            VI
          </span>
          <h1 className="text-2xl leading-tight font-bold tracking-tight">Chào mừng tới Twinlex PDF</h1>
          <p className="max-w-[60ch] text-base leading-relaxed text-muted-foreground">
            Hai bước ngắn để dịch bài báo đầu tiên. Key và tài khoản của bạn chỉ nằm trên máy này, trong file riêng của ứng dụng, và không
            được gửi đi đâu khác ngoài nhà cung cấp model.
          </p>
        </div>
        <StepBar step={step} />
        <Card className="gap-4 rounded-[14px] bg-muted p-5 ring-0" aria-live="polite">
          {step === 0 && (
            <StepModel
              state={state}
              services={modelServices}
              onWritten={onWritten}
              onKeyCleared={recheck}
              onAccountsChanged={recheck}
              accountServices={accountServices}
              onChecked={setConnection}
              onPickCore={() => void pickCore()}
              catalogTimeoutMs={catalogTimeoutMs}
            />
          )}
          {step === 1 && (
            <StepTrial
              controller={controller}
              services={services}
              priceKnown={connection?.price_known ?? null}
              onBusy={setTrialBusy}
              onOpened={onClose}
            />
          )}
        </Card>
        <div className="flex flex-wrap items-center gap-2">
          <Button type="button" variant="ghost" onClick={onClose}>
            Bỏ qua, cấu hình sau
          </Button>
          <span className="flex-1" />
          {step > 0 && (
            <Button type="button" variant="outline" onClick={() => setStep(step - 1)}>
              Quay lại
            </Button>
          )}
          <Button type="button" disabled={blocked} onClick={next}>
            {NEXT_LABELS[step]}
          </Button>
        </div>
      </div>
    </main>
  );
}
