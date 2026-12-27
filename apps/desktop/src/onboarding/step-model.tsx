import type { ProviderInfo } from "@twinlex/contracts/model-catalog";
import { ChevronRight } from "lucide-react";
import { useEffect, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import chatgptLight from "../assets/welcome/chatgpt-logo-black.svg";
import chatgptDark from "../assets/welcome/chatgpt-logo-white.svg";
import claudeLogo from "../assets/welcome/claude-logo.svg";
import { AccountNote } from "../dialogs/account-list";
import { AccountSignInDialog } from "../dialogs/account-sign-in";
import { ModelSettings, type ModelWrite, useModelForm } from "../dialogs/model-settings";
import { useAccounts } from "../dialogs/use-accounts";
import type { ModelServices } from "../dialogs/use-model-catalog";
import { INSTALL_COMMAND } from "../shell/use-notice-toasts";
import { isAppMode, isLegacyEnvFile, LEGACY_ENV_NOTICE } from "../state/settings";
import type { AppState } from "../state/store";
import type { AccountServices } from "../translate/accounts";
import type { ConnectionCheck } from "../translate/client";
import { Heading, Lead } from "./welcome-text";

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
  /** The way of paying whose form is open; null is the first view. */
  way: Way | null;
  onWay(way: Way | null): void;
  /** The setup is complete and can be kept or continued with. */
  ready: boolean;
  onWritten(write: ModelWrite): void;
  onKeyCleared(): void;
  onAccountsChanged(): void;
  onChecked(result: ConnectionCheck): void;
  /** The user picks the core's path (offered when the core is missing). */
  onPickCore(): void;
  /** Go on to the trial. */
  onNext(): void;
  catalogTimeoutMs?: number;
}

export type Way = "plan" | "key";
const OFFERED: Record<Way, (p: ProviderInfo) => boolean> = {
  plan: (p) => p.billing === "plan",
  key: (p) => p.billing !== "plan",
};
/** The subscriptions offered up front: one press signs in and goes on. */
const BRANDS = [
  { id: "claude", label: "Claude" },
  { id: "chatgpt", label: "ChatGPT" },
] as const;

function BrandLogo({ id }: { id: string }) {
  if (id === "claude") return <img src={claudeLogo} alt="" className="size-6" />;
  return (
    <>
      <img src={chatgptLight} alt="" className="size-6 dark:hidden" />
      <img src={chatgptDark} alt="" className="hidden size-6 dark:block" />
    </>
  );
}

function Row({
  logo,
  title,
  text,
  onClick,
  disabled,
  className,
}: {
  logo?: React.ReactNode;
  title: string;
  text: string;
  onClick(): void;
  disabled?: boolean;
  className: string;
}) {
  return (
    <Button
      type="button"
      variant="ghost"
      disabled={disabled}
      onClick={onClick}
      className={`h-auto w-full justify-start gap-3.5 px-4 text-left whitespace-normal ${className}`}
    >
      {logo}
      <span className="min-w-0 flex-1">
        <b className="block font-semibold">{title}</b>
        <span className="block text-[13px] font-normal text-muted-foreground">{text}</span>
      </span>
      <ChevronRight className="text-muted-foreground" aria-hidden />
    </Button>
  );
}

/**
 * Step 1: Claude or ChatGPT in one press (sign in, keep the suggested model), or the form of the other plans and of API keys. The catalog
 * comes from the core (the chosen core path, if any); when the core is missing the step says so with the core check's wording.
 */
export function StepModel({
  state,
  services,
  accountServices,
  way,
  onWay,
  ready,
  onWritten,
  onKeyCleared,
  onAccountsChanged,
  onChecked,
  onPickCore,
  onNext,
  catalogTimeoutMs,
}: Props) {
  const { settings, modelConfig, core } = state;
  // only a model saved in the app's own configuration is carried over, never the model of an older user's env file
  const saved = isAppMode(settings.envFile, modelConfig?.path);
  const accounts = useAccounts(accountServices, true, onAccountsChanged);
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
  const signedIn = (id: string) => accounts.list.status === "ready" && accounts.list.value.some((a) => a.id === id && a.signed_in);
  const { catalog } = form;
  const loaded = catalog.providers.status === "ready";

  // the subscription just pressed: once it is signed in and has a model, save it and go on
  const [using, setUsing] = useState<string | null>(null);
  const usingSignedIn = using !== null && signedIn(using);
  const noModel = catalog.models.status === "failed";
  useEffect(() => {
    if (!using || !usingSignedIn || !loaded || form.busy) return;
    if (form.values.provider !== using) return form.setProvider(using);
    if (!form.model && !noModel) return;
    setUsing(null);
    // no model to suggest, or the check still finds something wrong: the form says what
    void (form.model ? form.save() : Promise.resolve(null)).then((written) => {
      if (written?.check?.status === "ok") onNext();
      else onWay("plan");
    });
  });

  const openWay = (next: Way) => {
    setUsing(null);
    // what was chosen for the other way does not belong here
    if (form.provider && !OFFERED[next](form.provider)) form.reset({ provider: null, model: "", apiBase: null });
    onWay(next);
  };

  const catalogError = (error: string, retry: () => void) => {
    const text =
      core.status === "missing"
        ? coreMissingText(error)
        : { detail: `Không tải được danh sách nhà cung cấp AI: ${error}`, fix: "Kiểm tra lõi dịch và mạng rồi bấm Thử lại." };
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
  };

  const legacy = isLegacyEnvFile(settings.envFile, modelConfig?.path);
  const dialogs = (
    <>
      <AccountNote note={accounts.note} />
      <AccountSignInDialog signIn={accounts.signIn} />
    </>
  );

  if (way)
    return (
      <>
        <Heading>{way === "plan" ? "Dùng gói khác" : "Dùng API key"}</Heading>
        <Lead>
          {way === "plan"
            ? "Chọn dịch vụ bạn đang trả tiền hằng tháng."
            : "API key là mã bí mật để ứng dụng gọi AI bằng tài khoản của bạn. Dịch bao nhiêu trả bấy nhiêu. AI chạy trên máy của bạn cũng chọn ở đây."}{" "}
          Thông tin đăng nhập nằm trên máy này và chỉ được gửi tới dịch vụ bạn chọn.
        </Lead>
        <ModelSettings form={form} accounts={accounts} offer={OFFERED[way]} legacyEnvFile={legacy} catalogError={catalogError} />
        <div className="flex flex-wrap gap-2">
          <Button type="button" size="lg" disabled={!ready} onClick={onNext}>
            Tiếp tục
          </Button>
          <Button type="button" size="lg" variant="outline" onClick={() => onWay(null)}>
            Quay lại
          </Button>
        </div>
        {dialogs}
      </>
    );

  return (
    <>
      <Heading>Đọc PDF nước ngoài bằng tiếng Việt</Heading>
      <Lead>Hình, công thức và cách trình bày vẫn ở chỗ cũ. Để bắt đầu, chọn AI sẽ dịch cho bạn.</Lead>
      {legacy && (
        <Alert>
          <AlertDescription>{LEGACY_ENV_NOTICE}</AlertDescription>
        </Alert>
      )}
      {catalog.providers.status === "failed" && catalogError(catalog.providers.error, catalog.retry)}
      <div className="grid gap-3">
        {BRANDS.map((brand) => (
          <Row
            key={brand.id}
            logo={<BrandLogo id={brand.id} />}
            title={brand.label}
            text={
              using === brand.id && signedIn(brand.id)
                ? "Đang chuẩn bị…"
                : signedIn(brand.id)
                  ? "Đã đăng nhập"
                  : "Đăng nhập, dùng gói đang trả hằng tháng"
            }
            disabled={!loaded}
            className="min-h-[68px] rounded-lg border border-input hover:border-primary hover:bg-accent"
            onClick={() => {
              setUsing(brand.id);
              if (!signedIn(brand.id)) accounts.startSignIn(brand);
            }}
          />
        ))}
      </div>
      <div className="grid divide-y">
        <Row title="Gói khác" text="Kimi, GLM, Qwen, SuperGrok…" className="min-h-[54px] rounded-none" onClick={() => openWay("plan")} />
        <Row
          title="API key hoặc AI trên máy"
          text="OpenRouter, Gemini, Ollama…"
          className="min-h-[54px] rounded-none"
          onClick={() => openWay("key")}
        />
      </div>
      {ready && (
        <p className="text-muted-foreground">
          Đang dùng <b className="font-semibold text-foreground">{settings.model}</b>.{" "}
          <Button type="button" variant="link" className="h-auto p-0" onClick={onNext}>
            Giữ nguyên
          </Button>
        </p>
      )}
      {dialogs}
    </>
  );
}
