// Choosing the model inside the Translate dialog: a list of the providers that are ready (signed in, or with a saved key), and "Thêm AI khác…",
// which shows the model form of Settings in the same dialog. Picking a model here is the same as picking it in Settings.
import type { ModelInfo, ProviderInfo } from "@twinlex/contracts/model-catalog";
import { type ReactNode, useEffect, useState } from "react";
import { DialogBody, DialogBottom, DialogTop } from "@/components/shared/dialog-parts";
import { Button } from "@/components/ui/button";
import { Field, FieldLabel } from "@/components/ui/field";
import { Select, SelectContent, SelectGroup, SelectItem, SelectLabel, SelectTrigger, SelectValue } from "@/components/ui/select";
import { isAppMode, missingVars, modelArg } from "../state/settings";
import type { Settings } from "../state/store";
import { toasts } from "../state/toasts";
import type { AccountServices } from "../translate/accounts";
import type { ModelConfigPath } from "../translate/client";
import { planOf } from "../translate/plans";
import { AccountNote } from "./account-list";
import { AccountSignInDialog } from "./account-sign-in";
import { ModelSettings, type ModelValues, type ModelWrite, useModelForm } from "./model-settings";
import { useAccounts } from "./use-accounts";
import { loadModels, type ModelServices, useModelCatalog } from "./use-model-catalog";

const ADD = "+";
const SEP = "::";

/** The last part of a model name, which is what people recognize. */
export const shortModel = (model: string): string => model.split("/").filter(Boolean).pop() ?? model;

interface Options {
  /** The Translate dialog is shown. */
  active: boolean;
  settings: Settings;
  managed: ModelConfigPath | null;
  /** Variables of the managed file that hold a value. */
  keyVars: readonly string[];
  modelServices: ModelServices;
  accountServices: AccountServices;
  onPick(values: { provider: string; model: string; apiBase: string | null }): void;
  onWritten(write: ModelWrite): void;
  onAccountsChanged(): void;
  onKeyCleared(): void;
}

export interface ModelChoice {
  row: ReactNode;
  setup: ReactNode | null;
}

export function useTranslateModel({
  active,
  settings,
  managed,
  keyVars,
  modelServices,
  accountServices,
  onPick,
  onWritten,
  onAccountsChanged,
  onKeyCleared,
}: Options): ModelChoice {
  const [adding, setAdding] = useState(false);
  // a form left open when the dialog closed must not greet the next document
  useEffect(() => {
    if (!active) setAdding(false);
  }, [active]);
  const accounts = useAccounts(accountServices, active, onAccountsChanged);
  const values: ModelValues = isAppMode(settings.envFile, managed?.path)
    ? { provider: settings.provider, model: settings.model, apiBase: settings.apiBase }
    : { provider: null, model: "", apiBase: null };
  const form = useModelForm(values, {
    active: active && adding,
    services: modelServices,
    accounts,
    managed,
    corePath: settings.corePath,
    onWritten,
    onKeyCleared,
  });
  const catalog = useModelCatalog(modelServices, {
    active,
    provider: null,
    signedIn: false,
    corePath: settings.corePath,
  });
  const providers = catalog.providers.status === "ready" ? catalog.providers.value : null;
  const signedIn = accounts.list.status === "ready" ? accounts.list.value.filter((a) => a.signed_in).map((a) => a.id) : [];

  // Ready to translate with: the chosen one, signed-in accounts, and providers whose key is saved. A self-chosen server also needs its
  // address, which only the chosen one has.
  const ready = (providers ?? []).filter(
    (p) =>
      p.id === values.provider ||
      (p.auth === "account"
        ? signedIn.includes(p.id)
        : !p.needs_base_url && p.required_sets.length > 0 && missingVars(p, keyVars) === null),
  );
  const readyKey = ready.map((p) => p.id).join();
  const [models, setModels] = useState<ReadonlyMap<string, ModelInfo[]>>(new Map());
  // biome-ignore lint/correctness/useExhaustiveDependencies: `ready` is rebuilt on every render; its ids say when it changed
  useEffect(() => {
    if (!active) return;
    let stale = false;
    for (const provider of ready)
      void loadModels(modelServices, provider, settings.corePath)
        .then((list) => !stale && setModels((m) => new Map(m).set(provider.id, list)))
        .catch((error) => console.warn(`Không tải được model của ${provider.label}:`, error));
    return () => {
      stale = true;
    };
  }, [active, readyKey, modelServices, settings.corePath]);

  /** The chosen model is always listed, also when the provider's list does not have it. */
  const namesOf = (p: ProviderInfo): string[] => {
    const own = (models.get(p.id) ?? []).filter((m) => m.chat !== false).map((m) => m.id);
    return p.id === values.provider && values.model && !own.includes(values.model) ? [values.model, ...own] : own;
  };
  const current = values.provider && values.model ? `${values.provider}${SEP}${values.model}` : null;
  const provider = providers?.find((p) => p.id === values.provider) ?? null;

  const pick = (value: string) => {
    if (value === ADD) {
      form.reset(values);
      return setAdding(true);
    }
    const [id, model] = value.split(SEP);
    const next = providers?.find((p) => p.id === id);
    if (!next) return;
    const chosen = { provider: id, model, apiBase: next.needs_base_url ? values.apiBase : null };
    if (isAppMode(settings.envFile, managed?.path)) onPick(chosen);
    else void adopt(chosen);
  };

  // Nothing is set up in the app's own file yet (an account signed in but never saved, or an older app's env file): picking a model
  // writes that file and switches to it, as saving in Settings does.
  const adopt = async (chosen: { provider: string; model: string; apiBase: string | null }) => {
    try {
      const { path } = await modelServices.save({});
      const check = await modelServices.checkEnv(path, modelArg(chosen.model), settings.corePath).catch(() => null);
      onWritten({ patch: { envFile: path, ...chosen }, check });
    } catch (error) {
      toasts.error("Không lưu được cấu hình model", { description: String(error) });
    }
  };

  const row = (
    <Field>
      <div className="flex items-center justify-between gap-2">
        <FieldLabel htmlFor="translate-model">Model dịch</FieldLabel>
        <span className="text-xs text-muted-foreground">
          {provider?.label}
          {planOf(values.model) ? " (dùng gói)" : ""}
        </span>
      </div>
      <Select value={current} onValueChange={(value) => value && pick(String(value))}>
        <SelectTrigger id="translate-model" className="w-full">
          <SelectValue placeholder="Chọn model">{values.model ? shortModel(values.model) : "Chọn model"}</SelectValue>
        </SelectTrigger>
        <SelectContent alignItemWithTrigger={false}>
          {ready.map((p) => (
            <SelectGroup key={p.id}>
              <SelectLabel>
                {p.label}
                {p.billing === "plan" ? " (dùng gói)" : ""}
              </SelectLabel>
              {namesOf(p).map((model) => (
                <SelectItem key={model} value={`${p.id}${SEP}${model}`}>
                  <span className="truncate" title={model}>
                    {shortModel(model)}
                  </span>
                </SelectItem>
              ))}
            </SelectGroup>
          ))}
          <SelectItem value={ADD}>Thêm AI khác…</SelectItem>
        </SelectContent>
      </Select>
    </Field>
  );

  const setup = adding ? (
    <>
      <DialogTop title="Chọn AI để dịch" description="Đổi ở đây cũng là đổi trong Cài đặt." />
      <DialogBody>
        <ModelSettings form={form} accounts={accounts} />
        <AccountNote note={accounts.note} />
      </DialogBody>
      <DialogBottom>
        <Button type="button" variant="outline" onClick={() => setAdding(false)}>
          Quay lại
        </Button>
        <Button
          type="button"
          disabled={form.busy !== null || !!form.problem}
          onClick={() => void form.save().then((written) => written && setAdding(false))}
        >
          Dùng model này
        </Button>
      </DialogBottom>
      <AccountSignInDialog signIn={accounts.signIn} />
    </>
  ) : null;

  return { row, setup };
}
