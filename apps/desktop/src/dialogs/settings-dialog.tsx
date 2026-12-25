import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { cn } from "cn";
import { type ReactNode, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Field, FieldContent, FieldDescription, FieldLabel } from "@/components/ui/field";
import { Switch } from "@/components/ui/switch";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { ShortcutsDialog } from "../shell/shortcuts-dialog";
import { INSTALL_COMMAND } from "../shell/use-notice-toasts";
import { isAppMode, isLegacyEnvFile } from "../state/settings";
import type { AppState, Settings } from "../state/store";
import { type AccountServices, appAccountServices } from "../translate/accounts";
import { type CoreInfo, type CoreSource, coreInfo, type ModelConfigPath } from "../translate/client";
import { UpdateSettingsRow } from "../update/update-settings-row";
import { AccountList } from "./account-list";
import { AccountSignInDialog } from "./account-sign-in";
import { ModelSettings, type ModelValues, type ModelWrite, useModelForm } from "./model-settings";
import { useAccounts } from "./use-accounts";
import { appModelServices, type ModelServices } from "./use-model-catalog";

/**
 * Editable Settings fields; applied to the app when "Lưu cài đặt" is pressed. The model fields are only there when the model configuration was
 * written by this Save (`envFile` is then the managed file Rust just wrote).
 */
export type SettingsDraft = Pick<Settings, "corePath" | "noReview" | "theme"> &
  Partial<Pick<Settings, "envFile" | "model" | "provider" | "apiBase">>;

/** What the Settings dialog does to the machine besides the model configuration (tests replace it with a fake). */
export interface SettingsServices {
  pickFile(title: string): Promise<string | null>;
  checkCore(corePath: string | null): Promise<CoreInfo>;
  copyText(text: string): Promise<void>;
}

export const appSettingsServices: SettingsServices = {
  pickFile: async (title) => {
    const path = await openFileDialog({ multiple: false, title });
    return typeof path === "string" ? path : null;
  },
  checkCore: (corePath) => coreInfo(corePath),
  copyText: (text) => navigator.clipboard.writeText(text),
};

interface Props {
  open: boolean;
  settings: Settings;
  core: AppState["core"];
  services?: SettingsServices;
  onSave(draft: SettingsDraft): void;
  /** Preview the theme as soon as it is picked (not saved); closing without Save calls this again with the old theme. */
  onPreviewTheme(theme: Settings["theme"]): void;
  /** Reopen the Welcome screen (setup guide). */
  onOnboarding?(): void;
  onClose(): void;
  /** The managed model file (`model_config_path`); null when Rust could not give one (nothing can be saved then). */
  modelConfig?: ModelConfigPath | null;
  modelServices?: ModelServices;
  accountServices?: AccountServices;
  /** A write of the model configuration succeeded (also from "Lưu và kiểm tra" and "Lưu và tải danh sách model", before any Save). */
  onModelSaved?(write: ModelWrite): void;
  /** A key was removed from the managed file. */
  onKeyCleared?(): void;
  /** An account was signed in to or out of. */
  onAccountsChanged?(): void;
  /** Deadline of a catalog call (tests shorten it). */
  catalogTimeoutMs?: number;
}

const SOURCE_LABELS: Record<CoreSource, string> = {
  custom: "đường dẫn bạn đặt",
  repo: "mã nguồn trong repo (uv run)",
  installed: "bản cài trên máy",
};

const THEMES: readonly { value: Settings["theme"]; label: string }[] = [
  { value: "system", label: "Hệ thống" },
  { value: "light", label: "Sáng" },
  { value: "dark", label: "Tối" },
];

const draftOf = (s: Settings): SettingsDraft => ({ corePath: s.corePath, noReview: s.noReview, theme: s.theme });
/** The model form's start: the saved model configuration; an older user's own env file starts empty (its model may be any provider's). */
const modelValuesOf = (s: Settings, managed: ModelConfigPath | null): ModelValues =>
  isAppMode(s.envFile, managed?.path)
    ? { provider: s.provider, model: s.model, apiBase: s.apiBase }
    : { provider: null, model: "", apiBase: null };
const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

type CoreView = AppState["core"];

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="grid gap-2" aria-label={title}>
      <h3 className="text-[13px] font-semibold text-muted-foreground">{title}</h3>
      {children}
    </section>
  );
}

function Row({ title, detail, children, className }: { title: string; detail?: ReactNode; children?: ReactNode; className?: string }) {
  return (
    <div className={cn("flex flex-wrap items-center gap-x-3 gap-y-2 px-3 py-2.5", className)}>
      <div className="grid min-w-0 flex-1 basis-48">
        <b className="font-medium">{title}</b>
        {detail}
      </div>
      {children}
    </div>
  );
}

/**
 * Settings: Connection (provider, model and key entered in the app; translation core), Accounts, Model, Update, Appearance. Changes only apply when "Lưu cài đặt"
 * is pressed; closing without Save discards everything, including the theme (previewed as soon as it is picked), except the two explicit writes of the
 * model configuration ("Lưu và kiểm tra", "Lưu và tải danh sách model") and signing in to or out of an account. The app never reads a key value or a token:
 * Rust only reports which key variables hold one and which accounts are signed in.
 */
export function SettingsDialog({
  open,
  settings,
  core,
  services = appSettingsServices,
  onSave,
  onPreviewTheme,
  onOnboarding,
  onClose,
  modelConfig = null,
  modelServices = appModelServices,
  accountServices = appAccountServices,
  onModelSaved,
  onKeyCleared,
  onAccountsChanged,
  catalogTimeoutMs,
}: Props) {
  // Draft captured when the dialog opens; `base` tells which theme to restore when closing without Save.
  const [base, setBase] = useState<SettingsDraft>(() => draftOf(settings));
  const [draft, setDraft] = useState<SettingsDraft>(base);
  const [wasOpen, setWasOpen] = useState(open);
  const [coreView, setCoreView] = useState<CoreView>(core);
  const [copied, setCopied] = useState(false);
  const [shortcuts, setShortcuts] = useState(false);
  const accounts = useAccounts(accountServices, open, onAccountsChanged);
  const form = useModelForm(modelValuesOf(settings, modelConfig), {
    active: open,
    services: modelServices,
    accounts,
    managed: modelConfig,
    corePath: draft.corePath,
    timeoutMs: catalogTimeoutMs,
    onWritten: onModelSaved,
    onKeyCleared,
  });
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      const fresh = draftOf(settings);
      setBase(fresh);
      setDraft(fresh);
      form.reset(modelValuesOf(settings, modelConfig));
      setCoreView(core);
      setCopied(false);
    }
  }
  const patch = (p: Partial<SettingsDraft>) => setDraft((d) => ({ ...d, ...p }));

  const recheckCore = (corePath: string | null) => {
    setCoreView({ status: "checking" });
    services.checkCore(corePath).then(
      (info) => setCoreView({ status: "ok", info }),
      (error: unknown) => setCoreView({ status: "missing", error: message(error) }),
    );
  };
  const pickCore = async () => {
    const path = await services.pickFile("Chọn chương trình twinlex").catch(() => null);
    if (!path) return;
    patch({ corePath: path });
    recheckCore(path);
  };
  const copyInstall = () => {
    services.copyText(INSTALL_COMMAND).then(
      () => setCopied(true),
      () => setCopied(false),
    );
  };

  const close = () => {
    if (draft.theme !== base.theme) onPreviewTheme(base.theme);
    onClose();
  };
  // Nothing of the model configuration changed since it was saved: Save keeps it without a write (a missing core must not block saving the theme).
  const modelUnchanged =
    isAppMode(settings.envFile, modelConfig?.path) &&
    form.values.provider === settings.provider &&
    form.values.model.trim() === settings.model &&
    (form.values.apiBase.trim() || null) === settings.apiBase &&
    !form.dirty;
  const save = async () => {
    if (!modelUnchanged) {
      const written = await form.save();
      if (!written) return;
      onSave({ ...draft, ...written.patch });
    } else onSave(draft);
    onClose();
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && close()}>
      <DialogContent className="flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-xl">
        <DialogHeader className="border-b p-4 pr-12">
          <DialogTitle>Cài đặt</DialogTitle>
          <DialogDescription>
            Key và tài khoản được lưu trong file riêng của ứng dụng trên máy này; model và nhà cung cấp nằm trong cài đặt.
          </DialogDescription>
        </DialogHeader>
        <div className="grid min-h-0 flex-1 gap-6 overflow-y-auto p-4" data-testid="settings-body">
          <Section title="Kết nối">
            <div className="divide-y rounded-lg border">
              <div className="px-3 py-3" aria-label="Cấu hình model" role="group">
                <ModelSettings form={form} accounts={accounts} legacyEnvFile={isLegacyEnvFile(settings.envFile, modelConfig?.path)} />
              </div>
              <Row
                title="Lõi dịch"
                detail={
                  coreView.info ? (
                    <>
                      <span className="truncate font-mono text-xs text-muted-foreground" title={coreView.info.command.display}>
                        {coreView.info.command.display}
                      </span>
                      <span className="text-xs text-muted-foreground">
                        {SOURCE_LABELS[coreView.info.command.source]} · {coreView.info.version}
                      </span>
                      {coreView.info.skipped.length > 0 && (
                        <span className="text-xs text-muted-foreground">Đã bỏ qua: {coreView.info.skipped.join("; ")}</span>
                      )}
                    </>
                  ) : (
                    <span className="truncate text-xs text-muted-foreground">{draft.corePath ?? "Tự tìm"}</span>
                  )
                }
              >
                <Badge variant={coreView.status === "ok" ? "secondary" : coreView.status === "missing" ? "destructive" : "outline"}>
                  {coreView.status === "ok" ? "Sẵn sàng" : coreView.status === "missing" ? "Chưa tìm thấy" : "Đang tìm…"}
                </Badge>
              </Row>
              <div className="flex flex-wrap gap-2 px-3 py-2.5">
                <Button type="button" variant="outline" size="sm" onClick={() => void pickCore()}>
                  Chọn…
                </Button>
                {draft.corePath && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => {
                      patch({ corePath: null });
                      recheckCore(null);
                    }}
                  >
                    Về tự tìm
                  </Button>
                )}
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={coreView.status === "checking"}
                  onClick={() => recheckCore(draft.corePath ?? null)}
                >
                  Kiểm tra lại
                </Button>
              </div>
              {coreView.status === "missing" && (
                <div className="grid gap-2 px-3 py-2.5" role="alert">
                  <span className="text-sm">
                    Bạn vẫn đọc được PDF, nhưng chưa dịch được. Cài lõi bằng lệnh sau rồi bấm Kiểm tra lại, hoặc chọn đường dẫn tới lõi:
                  </span>
                  <code className="rounded-md bg-muted px-2 py-1 font-mono text-xs break-all">{INSTALL_COMMAND}</code>
                  <div className="flex items-center gap-2">
                    <Button type="button" variant="outline" size="sm" onClick={copyInstall}>
                      Sao chép lệnh
                    </Button>
                    {copied && <span className="text-xs text-muted-foreground">Đã sao chép.</span>}
                  </div>
                  {coreView.error && <span className="text-xs break-all text-muted-foreground">Chi tiết: {coreView.error}</span>}
                </div>
              )}
            </div>
          </Section>

          <Section title="Tài khoản">
            <AccountList accounts={accounts} />
          </Section>

          <Section title="Model">
            <Field orientation="horizontal">
              <FieldContent>
                <FieldLabel htmlFor="settings-review">Soát lại bản dịch</FieldLabel>
                <FieldDescription>
                  Mặc định của hộp thoại Dịch: gọi model thêm một lượt để đọc lại từng đoạn. Chậm và tốn gần gấp đôi, thường chỉ sửa vài
                  chỗ.
                </FieldDescription>
              </FieldContent>
              <Switch id="settings-review" checked={!draft.noReview} onCheckedChange={(on) => patch({ noReview: !on })} />
            </Field>
          </Section>

          <Section title="Cập nhật">
            <div className="rounded-lg border">
              <UpdateSettingsRow />
            </div>
          </Section>

          <Section title="Giao diện">
            <div className="rounded-lg border">
              <Row title="Chủ đề" detail={<span className="text-xs text-muted-foreground">Theo hệ thống, sáng hoặc tối.</span>}>
                <ToggleGroup
                  aria-label="Chủ đề"
                  value={[draft.theme]}
                  onValueChange={(value: unknown[]) => {
                    const next = THEMES.find((t) => t.value === value[0]);
                    if (!next) return;
                    patch({ theme: next.value });
                    onPreviewTheme(next.value);
                  }}
                  variant="outline"
                  size="sm"
                  spacing={0}
                >
                  {THEMES.map((t) => (
                    <ToggleGroupItem key={t.value} value={t.value}>
                      {t.label}
                    </ToggleGroupItem>
                  ))}
                </ToggleGroup>
              </Row>
            </div>
          </Section>
        </div>
        <DialogFooter className="m-0 rounded-b-xl">
          <Button type="button" variant="ghost" className="sm:mr-auto" onClick={() => setShortcuts(true)}>
            Phím tắt
          </Button>
          {onOnboarding && (
            <Button
              type="button"
              variant="ghost"
              onClick={() => {
                close();
                onOnboarding();
              }}
            >
              Hướng dẫn cài đặt
            </Button>
          )}
          <Button type="button" disabled={form.busy !== null || (!modelUnchanged && !!form.problem)} onClick={() => void save()}>
            Lưu cài đặt
          </Button>
        </DialogFooter>
        <AccountSignInDialog signIn={accounts.signIn} />
        <ShortcutsDialog open={shortcuts} onClose={() => setShortcuts(false)} />
      </DialogContent>
    </Dialog>
  );
}
