import type { ProviderInfo } from "@twinlex/contracts/model-catalog";
import { useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { AccountNote } from "../dialogs/account-list";
import { AccountSignInDialog } from "../dialogs/account-sign-in";
import { ModelSettings, type ModelWrite, useModelForm } from "../dialogs/model-settings";
import { useAccounts } from "../dialogs/use-accounts";
import type { ModelServices } from "../dialogs/use-model-catalog";
import { INSTALL_COMMAND } from "../shell/use-notice-toasts";
import { isAppMode, isLegacyEnvFile } from "../state/settings";
import type { AppState } from "../state/store";
import type { AccountServices } from "../translate/accounts";
import type { ConnectionCheck } from "../translate/client";
import { planOf } from "../translate/plans";

/** Wording of a core that cannot be found or run. */
export function coreMissingText(error: string): { detail: string; fix: string } {
  return {
    detail: `Không tìm thấy lõi dịch twinlex. ${error}`,
    fix: `Cài lõi bằng lệnh ${INSTALL_COMMAND} rồi bấm Thử lại, hoặc chọn đường dẫn tới lõi.`,
  };
}

interface Props {
  state: Pick<AppState, "settings" | "modelConfig" | "core">;
  services: ModelServices;
  accountServices: AccountServices;
  onWritten(write: ModelWrite): void;
  onKeyCleared(): void;
  onAccountsChanged(): void;
  onChecked(result: ConnectionCheck): void;
  /** The user picks the core's path (offered when the core is missing). */
  onPickCore(): void;
  catalogTimeoutMs?: number;
}

type Way = "plan" | "key";
const WAYS: readonly { value: Way; title: string; text: string }[] = [
  { value: "plan", title: "Dùng gói đang có", text: "Claude, ChatGPT và các gói trả theo tháng khác" },
  { value: "key", title: "Dùng API key", text: "Trả tiền theo mức dùng, hoặc máy chủ của riêng bạn" },
];
const OFFERED: Record<Way, (p: ProviderInfo) => boolean> = {
  plan: (p) => p.billing === "plan",
  key: (p) => p.billing !== "plan",
};

/**
 * Step 1 (and the only setup step): first the way to pay, a plan the user already has or an API key, then provider, model and key or sign-in, saved and tested by "Lưu và kiểm tra" or "Lưu và lấy danh sách". The catalog comes from the core (the
 * chosen core path, if any); when the core is missing the step says so with the core check's wording.
 */
export function StepModel({
  state,
  services,
  accountServices,
  onWritten,
  onKeyCleared,
  onAccountsChanged,
  onChecked,
  onPickCore,
  catalogTimeoutMs,
}: Props) {
  const { settings, modelConfig, core } = state;
  // only a model saved in the app's own configuration is carried over, never the model of an older user's env file
  const saved = isAppMode(settings.envFile, modelConfig?.path);
  const accounts = useAccounts(accountServices, true, onAccountsChanged);
  const [way, setWay] = useState<Way | null>(saved && settings.provider ? (planOf(settings.model) ? "plan" : "key") : null);
  const form = useModelForm(
    { provider: saved ? settings.provider : null, model: saved ? settings.model : "", apiBase: saved ? settings.apiBase : null },
    {
      active: true,
      services,
      accounts,
      managed: modelConfig,
      corePath: settings.corePath,
      timeoutMs: catalogTimeoutMs,
      onWritten,
      onKeyCleared,
      onChecked,
    },
  );
  return (
    <>
      <h2 className="text-lg font-semibold">Cấu hình model</h2>
      <p className="text-base leading-relaxed text-muted-foreground">
        Chọn cách trả tiền cho model, rồi chọn model dịch. Key và phiên đăng nhập được lưu trong file riêng của ứng dụng trên máy này (chỉ
        tài khoản của bạn đọc được) và chỉ được gửi tới nhà cung cấp.
      </p>
      <div className="grid grid-cols-2 gap-3 max-[560px]:grid-cols-1" role="group" aria-label="Cách trả tiền cho model">
        {WAYS.map((w) => (
          <Button
            key={w.value}
            type="button"
            variant="outline"
            aria-pressed={way === w.value}
            className="h-auto flex-col items-start gap-0.5 px-4 py-3 text-left whitespace-normal aria-pressed:border-primary aria-pressed:ring-1 aria-pressed:ring-primary"
            onClick={() => {
              setWay(w.value);
              // what was chosen for the other way does not belong here
              if (form.provider && !OFFERED[w.value](form.provider)) form.reset({ provider: null, model: "", apiBase: null });
            }}
          >
            <b className="font-semibold">{w.title}</b>
            <span className="text-xs font-normal text-muted-foreground">{w.text}</span>
          </Button>
        ))}
      </div>
      <div className="rounded-lg bg-background px-4 py-3 shadow-sm" hidden={!way && form.catalog.providers.status === "ready"}>
        <ModelSettings
          form={form}
          accounts={accounts}
          offer={way ? OFFERED[way] : undefined}
          legacyEnvFile={isLegacyEnvFile(settings.envFile, modelConfig?.path)}
          catalogError={(error, retry) => {
            const text =
              core.status === "missing"
                ? coreMissingText(error)
                : { detail: `Không tải được danh mục model từ lõi dịch: ${error}`, fix: "Kiểm tra lõi dịch và mạng rồi bấm Thử lại." };
            return (
              <Alert variant="destructive">
                <AlertDescription className="flex flex-col items-start gap-2">
                  <span>{text.detail}</span>
                  <span className="text-foreground">{text.fix}</span>
                  <span className="flex gap-2">
                    <Button type="button" variant="outline" size="sm" onClick={retry}>
                      Thử lại
                    </Button>
                    {core.status === "missing" && (
                      <Button type="button" variant="outline" size="sm" onClick={onPickCore}>
                        Chọn đường dẫn lõi…
                      </Button>
                    )}
                  </span>
                </AlertDescription>
              </Alert>
            );
          }}
        />
      </div>
      <AccountNote note={accounts.note} />
      <AccountSignInDialog signIn={accounts.signIn} />
    </>
  );
}
