import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { ModelSettings, type ModelWrite, useModelForm } from "../dialogs/model-settings";
import type { ModelServices } from "../dialogs/use-model-catalog";
import { INSTALL_COMMAND } from "../shell/use-notice-toasts";
import { isAppMode, isLegacyEnvFile } from "../state/settings";
import type { AppState } from "../state/store";
import type { ConnectionCheck } from "../translate/client";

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
  onWritten(write: ModelWrite): void;
  onKeyCleared(): void;
  onChecked(result: ConnectionCheck): void;
  /** The user picks the core's path (offered when the core is missing). */
  onPickCore(): void;
  catalogTimeoutMs?: number;
}

/**
 * Step 1 (and the only setup step): provider, model and key typed in the app, saved and tested by "Lưu và kiểm tra" or "Lưu và lấy danh sách". The catalog comes from the core (the
 * chosen core path, if any); when the core is missing the step says so with the core check's wording.
 */
export function StepModel({ state, services, onWritten, onKeyCleared, onChecked, onPickCore, catalogTimeoutMs }: Props) {
  const { settings, modelConfig, core } = state;
  // only a model saved in the app's own configuration is carried over, never the model of an older user's env file
  const saved = isAppMode(settings.envFile, modelConfig?.path);
  const form = useModelForm(
    { provider: saved ? settings.provider : null, model: saved ? settings.model : "", apiBase: saved ? settings.apiBase : null },
    {
      active: true,
      services,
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
        Chọn nhà cung cấp model, chọn hoặc gõ model dịch rồi dán key. Key được lưu trong file riêng của ứng dụng trên máy này (chỉ tài khoản
        của bạn đọc được) và chỉ được gửi tới nhà cung cấp.
      </p>
      <div className="rounded-lg bg-background px-4 py-3 shadow-sm">
        <ModelSettings
          form={form}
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
    </>
  );
}
