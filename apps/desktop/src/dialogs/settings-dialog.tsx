import { open as openFileDialog } from "@tauri-apps/plugin-dialog";
import { cn } from "cn";
import { type ReactNode, useState } from "react";
import { DialogBody, DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Segmented } from "@/components/shared/segmented";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/dialog";
import { Field, FieldContent, FieldDescription, FieldLabel } from "@/components/ui/field";
import { Switch } from "@/components/ui/switch";
import { ShortcutsDialog } from "../shell/shortcuts-dialog";
import { INSTALL_COMMAND } from "../shell/use-notice-toasts";
import { isAppMode, isLegacyEnvFile } from "../state/settings";
import type { AppState, Settings } from "../state/store";
import { notificationsDenied } from "../state/system-notice";
import { type AccountServices, appAccountServices } from "../translate/accounts";
import { type CoreInfo, type CoreSource, coreInfo, type ModelConfigPath } from "../translate/client";
import { UpdateSettingsRow } from "../update/update-settings-row";
import { AccountNote } from "./account-list";
import { AccountSignInDialog } from "./account-sign-in";
import { ModelSettings, type ModelValues, type ModelWrite, useModelForm } from "./model-settings";
import { useAccounts } from "./use-accounts";
import { appModelServices, type ModelServices } from "./use-model-catalog";

/**
 * Fields of the "AI dịch" section, applied when "Lưu cài đặt" is pressed. The model fields are only there when the model configuration was
 * written by this Save (`envFile` is then the managed file Rust just wrote).
 */
export type SettingsDraft = Pick<Settings, "noReview"> & Partial<Pick<Settings, "envFile" | "model" | "provider" | "apiBase">>;

/** Fields of the "Ứng dụng" section: applied and saved as soon as they are changed. */
export type AppPatch = Partial<Pick<Settings, "corePath" | "theme" | "notify">>;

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
  /** Section to open on; without it, the one that needs attention. */
  initialTab?: Tab;
  settings: Settings;
  core: AppState["core"];
  services?: SettingsServices;
  onSave(draft: SettingsDraft): void;
  /** A change of the "Ứng dụng" section: apply and save it now. */
  onAppChange(patch: AppPatch): void;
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

const draftOf = (s: Settings): SettingsDraft => ({ noReview: s.noReview });

type Tab = "ai" | "app";
const TABS: readonly { value: Tab; label: string }[] = [
  { value: "ai", label: "AI dịch" },
  { value: "app", label: "Ứng dụng" },
];
/** Without the translation core nothing works, so Settings opens where it can be found. */
const firstTab = (core: CoreView): Tab => (core.status === "missing" ? "app" : "ai");
/** The model form's start: the saved model configuration; an older user's own env file starts empty (its model may be any provider's). */
const modelValuesOf = (s: Settings, managed: ModelConfigPath | null): ModelValues =>
  isAppMode(s.envFile, managed?.path)
    ? { provider: s.provider, model: s.model, apiBase: s.apiBase }
    : { provider: null, model: "", apiBase: null };
const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

type CoreView = AppState["core"];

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
 * Settings, two sections. "AI dịch" (provider, sign-in or key, model, review pass) only applies when "Lưu cài đặt" is pressed: closing without
 * Save discards it, except the two explicit writes of the model configuration ("Lưu và kiểm tra", "Lưu và tải danh sách model") and signing in
 * to or out of an account. "Ứng dụng" (theme, update, shortcuts, guide, translation core) applies as soon as it is changed. The app never
 * reads a key value or a token: Rust only reports which key variables hold one and which accounts are signed in.
 */
export function SettingsDialog({
  open,
  settings,
  core,
  services = appSettingsServices,
  onSave,
  onAppChange,
  onOnboarding,
  onClose,
  modelConfig = null,
  modelServices = appModelServices,
  accountServices = appAccountServices,
  onModelSaved,
  onKeyCleared,
  onAccountsChanged,
  catalogTimeoutMs,
  initialTab,
}: Props) {
  // Draft of the "AI dịch" section, captured when the dialog opens.
  const [draft, setDraft] = useState<SettingsDraft>(() => draftOf(settings));
  const [tab, setTab] = useState<Tab>(() => initialTab ?? firstTab(core));
  const [corePath, setCorePath] = useState(settings.corePath);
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
    corePath,
    timeoutMs: catalogTimeoutMs,
    onWritten: onModelSaved,
    onKeyCleared,
  });
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) {
      setDraft(draftOf(settings));
      setTab(initialTab ?? firstTab(core));
      setCorePath(settings.corePath);
      form.reset(modelValuesOf(settings, modelConfig));
      setCoreView(core);
      setCopied(false);
    }
  }
  const changeCorePath = (path: string | null) => {
    setCorePath(path);
    onAppChange({ corePath: path });
    recheckCore(path);
  };

  const recheckCore = (path: string | null) => {
    setCoreView({ status: "checking" });
    services.checkCore(path).then(
      (info) => setCoreView({ status: "ok", info }),
      (error: unknown) => setCoreView({ status: "missing", error: message(error) }),
    );
  };
  const pickCore = async () => {
    const path = await services.pickFile("Chọn chương trình twinlex").catch(() => null);
    if (path) changeCorePath(path);
  };
  const copyInstall = () => {
    services.copyText(INSTALL_COMMAND).then(
      () => setCopied(true),
      () => setCopied(false),
    );
  };

  // Nothing of the model configuration changed since it was saved: Save keeps it without a write (a missing core must not block saving the theme).
  const modelUnchanged =
    isAppMode(settings.envFile, modelConfig?.path) &&
    form.values.provider === settings.provider &&
    form.values.model.trim() === settings.model &&
    (form.values.apiBase.trim() || null) === settings.apiBase &&
    !form.dirty;
  // edited and not saved: the "Ứng dụng" section keeps Save in reach, so leaving from there does not drop the edits unnoticed
  const stored = modelValuesOf(settings, modelConfig);
  const unsaved =
    draft.noReview !== settings.noReview ||
    form.dirty ||
    form.values.provider !== stored.provider ||
    form.values.model !== stored.model ||
    (form.values.apiBase ?? "") !== (stored.apiBase ?? "");
  const save = async () => {
    if (!modelUnchanged) {
      const written = await form.save();
      if (!written) return;
      onSave({ ...draft, ...written.patch });
    } else onSave(draft);
    onClose();
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogFrame>
        <DialogTop title="Cài đặt" />
        <div className="flex-none px-6 pb-3">
          <Segmented label="Mục cài đặt" stretch value={tab} onChange={(next: Tab) => setTab(next)} items={TABS} />
        </div>
        <DialogBody data-testid="settings-body">
          {tab === "ai" ? (
            <div className="grid gap-4" aria-label="Cấu hình model" role="group">
              <ModelSettings form={form} accounts={accounts} legacyEnvFile={isLegacyEnvFile(settings.envFile, modelConfig?.path)} />
              <AccountNote note={accounts.note} />
              <Field orientation="horizontal" className="border-t pt-4">
                <FieldContent>
                  <FieldLabel htmlFor="settings-review">Soát lại bản dịch</FieldLabel>
                  <FieldDescription>Đọc lại để sửa lỗi. Chậm và tốn gần gấp đôi.</FieldDescription>
                </FieldContent>
                <Switch id="settings-review" checked={!draft.noReview} onCheckedChange={(on) => setDraft({ noReview: !on })} />
              </Field>
            </div>
          ) : (
            <div className="divide-y rounded-lg border">
              <Row title="Giao diện">
                <Segmented label="Giao diện" value={settings.theme} onChange={(theme) => onAppChange({ theme })} items={THEMES} />
              </Row>
              <Row title="Báo khi dịch xong">
                <Switch aria-label="Báo khi dịch xong" checked={settings.notify} onCheckedChange={(notify) => onAppChange({ notify })} />
              </Row>
              <p className="px-4 py-2 text-xs text-muted-foreground">
                {notificationsDenied()
                  ? "Hệ điều hành đang chặn thông báo của Twinlex. Bật lại trong cài đặt thông báo của máy."
                  : "Hiện thông báo của máy khi bạn đang ở app khác, cả khi bài bị dừng giữa chừng."}
              </p>
              <UpdateSettingsRow />
              <Row title="Phím tắt">
                <Button type="button" variant="outline" size="sm" onClick={() => setShortcuts(true)}>
                  Xem phím tắt
                </Button>
              </Row>
              {onOnboarding && (
                <Row title="Hướng dẫn cài đặt">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={unsaved}
                    title={unsaved ? "Lưu hoặc hủy thay đổi ở mục AI dịch trước" : undefined}
                    onClick={() => {
                      onClose();
                      onOnboarding();
                    }}
                  >
                    Mở hướng dẫn
                  </Button>
                </Row>
              )}
              {/* The path of the core is for troubleshooting: folded away unless the core is missing. */}
              <details key={coreView.status === "missing" ? "missing" : "found"} open={coreView.status === "missing" || undefined}>
                <summary className="flex cursor-pointer items-center gap-3 px-3 py-2.5">
                  <b className="flex-1 font-medium">Lõi dịch</b>
                  <Badge variant={coreView.status === "ok" ? "secondary" : coreView.status === "missing" ? "destructive" : "outline"}>
                    {coreView.status === "ok" ? "Sẵn sàng" : coreView.status === "missing" ? "Chưa tìm thấy" : "Đang tìm…"}
                  </Badge>
                </summary>
                <div className="grid gap-2 px-3 pb-3">
                  {coreView.info ? (
                    <div className="grid min-w-0 text-xs text-muted-foreground">
                      <span className="truncate font-mono" title={coreView.info.command.display}>
                        {coreView.info.command.display}
                      </span>
                      <span>
                        {SOURCE_LABELS[coreView.info.command.source]} · {coreView.info.version}
                      </span>
                      {coreView.info.skipped.length > 0 && <span>Đã bỏ qua: {coreView.info.skipped.join("; ")}</span>}
                    </div>
                  ) : (
                    <span className="truncate text-xs text-muted-foreground">{corePath ?? "Tự tìm"}</span>
                  )}
                  {coreView.status === "missing" && (
                    <div className="grid gap-2" role="alert">
                      <span className="text-sm">Chưa dịch được. Cài lõi bằng lệnh sau rồi bấm Kiểm tra lại:</span>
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
                  <div className="flex flex-wrap gap-2">
                    <Button type="button" variant="outline" size="sm" onClick={() => void pickCore()}>
                      Chọn…
                    </Button>
                    {corePath && (
                      <Button type="button" variant="outline" size="sm" onClick={() => changeCorePath(null)}>
                        Về tự tìm
                      </Button>
                    )}
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={coreView.status === "checking"}
                      onClick={() => recheckCore(corePath)}
                    >
                      Kiểm tra lại
                    </Button>
                  </div>
                </div>
              </details>
            </div>
          )}
        </DialogBody>
        <DialogBottom>
          {tab === "ai" || unsaved ? (
            <>
              {tab === "app" && <p className="mr-auto self-center text-xs text-muted-foreground">Thay đổi ở mục AI dịch chưa lưu.</p>}
              <Button type="button" variant="outline" onClick={onClose}>
                Hủy
              </Button>
              <Button type="button" disabled={form.busy !== null || (!modelUnchanged && !!form.problem)} onClick={() => void save()}>
                Lưu cài đặt
              </Button>
            </>
          ) : (
            <Button type="button" onClick={onClose}>
              Đóng
            </Button>
          )}
        </DialogBottom>
        <AccountSignInDialog signIn={accounts.signIn} />
        <ShortcutsDialog open={shortcuts} onClose={() => setShortcuts(false)} />
      </DialogFrame>
    </Dialog>
  );
}
