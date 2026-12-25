// The app's own model configuration, shared by Settings and the Welcome screen: provider or account (from the core's catalog), model (a suggestion
// or any name the provider knows), its key or sign-in, and a base URL for a self-chosen OpenAI-compatible endpoint. Model, provider and base URL go to
// settings.json through the caller; keys go only to Rust (`save_model_config`), live in React state until then and are cleared right after.
// The web UI never gets a key back: `keyVarsPresent` of the managed file's check only names the variables that hold one.
import type { ModelInfo, ProviderInfo } from "@twinlex/contracts/model-catalog";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import {
  Autocomplete,
  AutocompleteContent,
  AutocompleteEmpty,
  AutocompleteInput,
  AutocompleteItem,
  AutocompleteList,
} from "@/components/ui/autocomplete";
import { Button } from "@/components/ui/button";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import { LEGACY_ENV_NOTICE, missingVars, modelArg, modelError, type SettingsNotice, settingsNotices } from "../state/settings";
import type { Settings } from "../state/store";
import type { ConnectionCheck, EnvCheck, ModelConfigPath, ModelSaveRequest } from "../translate/client";
import { planOf } from "../translate/plans";
import { AccountList } from "./account-list";
import { ExternalLink } from "./external-link";
import { ProviderFields } from "./provider-fields";
import { ProviderPicker } from "./provider-picker";
import type { Accounts } from "./use-accounts";
import {
  CATALOG_TIMEOUT_MS,
  errorMessage,
  type Load,
  type ModelCatalogView,
  type ModelServices,
  useModelCatalog,
  withTimeout,
} from "./use-model-catalog";

/** The non-secret part of the configuration, as kept in settings.json. */
export type ModelValues = Pick<Settings, "provider" | "model" | "apiBase">;

/** Settings to apply after a successful write: `envFile` is always the path Rust just wrote. */
export interface ModelCommit {
  envFile: string;
  provider: string;
  model: string;
  apiBase: string | null;
}

export interface ModelWrite {
  patch: ModelCommit;
  /** The managed file checked right after the write with the committed model; null if that check failed. */
  check: EnvCheck | null;
}

const MAX_API_BASE_LEN = 2048;

/** Same rules as Rust's `validate_api_base`: http or https with a host, no whitespace, no user and password, no query or fragment. */
export function apiBaseError(raw: string): string | null {
  const value = raw.trim();
  if (!value) return "Nhập địa chỉ máy chủ, ví dụ http://localhost:11434/v1.";
  if (value.length > MAX_API_BASE_LEN) return "Địa chỉ máy chủ không được quá 2048 ký tự.";
  // biome-ignore lint/suspicious/noControlCharactersInRegex: rejecting control characters is the point
  if (/[\s\u0000-\u001f\u007f]/.test(value)) return "Địa chỉ máy chủ có khoảng trắng hoặc ký tự điều khiển.";
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return "Địa chỉ máy chủ không hợp lệ. Ví dụ: http://localhost:11434/v1";
  }
  if ((url.protocol !== "http:" && url.protocol !== "https:") || !url.hostname)
    return "Địa chỉ máy chủ phải bắt đầu bằng http:// hoặc https:// và có tên máy chủ.";
  if (url.username || url.password)
    return "Địa chỉ máy chủ không được chứa tên người dùng hay mật khẩu (user:pass@): hãy nhập key ở ô key.";
  if (url.search || url.hash || value.includes("?") || value.includes("#"))
    return "Địa chỉ máy chủ không được có phần ?query hay #fragment.";
  return null;
}

/** `name` as `<prefix>/<name>` unless it already is (the core's `_qualified`). */
export function qualifyModel(prefix: string, model: string): string {
  const m = model.trim();
  return !m || m.startsWith(`${prefix}/`) ? m : `${prefix}/${m}`;
}

const usd = (n: number) => n.toLocaleString("vi-VN", { maximumFractionDigits: 4 });

/** Price line of a suggestion: USD per million tokens in and out, or why there is none. Empty for a plan's model, which has no price. */
export function priceText(m: ModelInfo, billing: ProviderInfo["billing"] = "api"): string {
  const price =
    m.price_in === null && m.price_out === null
      ? billing === "plan"
        ? ""
        : "chưa biết giá"
      : `${m.price_in === null ? "?" : usd(m.price_in)} / ${m.price_out === null ? "?" : usd(m.price_out)} USD mỗi triệu token`;
  return [price, m.chat === false ? "không phải model trò chuyện" : ""].filter(Boolean).join(" · ");
}

type Busy = "save" | "check" | "list" | "clear" | null;

interface FormOptions {
  /** The form is shown (the app's own configuration is chosen): only then does it load the catalog and check the managed file. */
  active: boolean;
  services: ModelServices;
  accounts: Accounts;
  managed: ModelConfigPath | null;
  corePath: string | null;
  timeoutMs?: number;
  /** After every successful write (Save, "Lưu và kiểm tra", "Lưu và tải danh sách model"): the caller applies `patch` to the settings. */
  onWritten?(write: ModelWrite): void;
  /** After a key was removed from the managed file. */
  onKeyCleared?(): void;
  /** After "Lưu và kiểm tra" got an answer from the model through the core. */
  onChecked?(result: ConnectionCheck): void;
}

export interface ModelForm {
  values: { provider: string | null; model: string; apiBase: string };
  /** What is typed in the provider's boxes and not saved yet, by variable. */
  typed: Readonly<Record<string, string>>;
  /** Something is typed and not saved yet. */
  dirty: boolean;
  catalog: ModelCatalogView;
  /** The chosen provider's catalog entry, once the catalog is loaded. */
  provider: ProviderInfo | null;
  /** The chosen provider is an account that is signed in. */
  signedIn: boolean;
  /** The model as it will be saved (`other/` added for a self-chosen endpoint). */
  model: string;
  /** Variables of the provider that the managed file has a value for. */
  saved: readonly string[];
  modelError: string | null;
  apiBaseError: string | null;
  notices: SettingsNotice[];
  /** Why the form cannot be saved yet, or null. */
  problem: string | null;
  busy: Busy;
  writeError: string | null;
  connection: Load<ConnectionCheck>;
  managed: ModelConfigPath | null;
  setProvider(id: string): void;
  setModel(model: string): void;
  setApiBase(apiBase: string): void;
  setField(name: string, value: string): void;
  /** Back to `initial` (the dialog opens again): what was typed is dropped. */
  reset(initial: ModelValues): void;
  save(): Promise<ModelWrite | null>;
  saveAndCheck(): Promise<void>;
  saveAndList(): Promise<void>;
  /** Asks the account for its models again (nothing to save first). */
  relist(): Promise<void>;
  clearField(name: string): Promise<void>;
}

const valuesOf = (v: ModelValues) => ({ provider: v.provider, model: v.model, apiBase: v.apiBase ?? "" });

export function useModelForm(initial: ModelValues, options: FormOptions): ModelForm {
  const { active, services, accounts, managed, corePath, timeoutMs = CATALOG_TIMEOUT_MS } = options;
  const [values, setValues] = useState(() => valuesOf(initial));
  const [typed, setTyped] = useState<Record<string, string>>({});
  const [check, setCheck] = useState<Load<EnvCheck>>({ status: "idle" });
  const [busy, setBusy] = useState<Busy>(null);
  const [writeError, setWriteError] = useState<string | null>(null);
  const [connection, setConnection] = useState<Load<ConnectionCheck>>({ status: "idle" });
  const callbacks = useRef(options);
  callbacks.current = options;

  // an account is a provider of the same id
  const signedIn = accounts.list.status === "ready" && accounts.list.value.some((a) => a.id === values.provider && a.signed_in);
  const catalog = useModelCatalog(services, { active, provider: values.provider, signedIn, corePath, timeoutMs });
  const providers = catalog.providers.status === "ready" ? catalog.providers.value : null;
  const provider = providers?.find((p) => p.id === values.provider) ?? null;
  const model = provider?.needs_base_url ? qualifyModel(provider.prefix, values.model) : values.model.trim();

  // OpenAI names no default, but lists the account's models in the order it wants them shown: the first one that can chat is the suggestion. It only
  // fills an empty field, once per list, so clearing the field afterwards works.
  const listedModels = catalog.models.status === "ready" ? catalog.models.value.models : null;
  useEffect(() => {
    // `listedModels` may still be the previous provider's for one render: only ChatGPT's own ids count
    const first = listedModels?.find((m) => m.id.startsWith("chatgpt/") && m.chat !== false);
    if (first) setValues((v) => (v.provider === "chatgpt" && !v.model.trim() ? { ...v, model: first.id } : v));
  }, [listedModels]);

  // Which keys the managed file holds (names only), checked again when the form opens, the model changes, the account signs in or out, or the form is
  // reset.
  const managedPath = managed?.path ?? null;
  const checkModel = modelError(model) ? null : modelArg(model);
  const [checkRun, setCheckRun] = useState(0);
  useEffect(() => {
    if (!active || !managedPath) return;
    let stale = false;
    const timer = setTimeout(() => {
      services.checkEnv(managedPath, checkModel, corePath).then(
        (fresh) => stale || setCheck({ status: "ready", value: fresh }),
        (error: unknown) => stale || setCheck({ status: "failed", error: errorMessage(error) }),
      );
    }, 250);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [active, managedPath, checkModel, services, corePath, signedIn, checkRun]);
  /** The check right after a write or a removal, with the committed model. */
  const runCheck = async (path: string, forModel: string): Promise<EnvCheck | null> => {
    try {
      const fresh = await services.checkEnv(path, modelError(forModel) ? null : modelArg(forModel), corePath);
      setCheck({ status: "ready", value: fresh });
      return fresh;
    } catch (error) {
      setCheck({ status: "failed", error: errorMessage(error) });
      return null;
    }
  };

  const current = check.status === "ready" ? check.value : null;
  const present = current?.keyVarsPresent ?? [];
  const fields = provider?.fields ?? [];
  const filled = Object.fromEntries(fields.flatMap((f) => (typed[f.name]?.trim() ? [[f.name, typed[f.name].trim()]] : [])));
  const dirty = Object.keys(filled).length > 0;
  // What is typed but not saved yet counts as present: the notices describe what the file will hold once saved.
  const withTyped = [...present, ...Object.keys(filled)];
  const complete = current?.status === "missing_key" && provider && !missingVars(provider, withTyped);
  const effective: EnvCheck | null =
    current && dirty
      ? { ...current, keyVarsPresent: withTyped, ...(complete ? { status: "ok" as const, message: null, missing: [] } : {}) }
      : current;
  const syntax = values.model.trim() ? modelError(model) : null;
  const baseError = provider?.needs_base_url && values.apiBase.trim() ? apiBaseError(values.apiBase) : null;
  const notices: SettingsNotice[] = !managed
    ? [
        {
          level: "error",
          text: "Ứng dụng không tìm được chỗ lưu cấu hình model trên máy này. Hãy mở lại ứng dụng; nếu vẫn lỗi, kiểm tra quyền của thư mục cấu hình.",
        },
      ]
    : syntax || baseError
      ? []
      : check.status === "failed"
        ? [{ level: "error", text: `Không kiểm được cấu hình model: ${check.error}` }]
        : settingsNotices({ envFile: managed.path, model, provider: values.provider, apiBase: values.apiBase.trim() || null }, effective, {
            managedPath: managed.path,
            providers,
          });

  const problem = !managed
    ? notices[0].text
    : !provider
      ? "Chọn nhà cung cấp model."
      : !model
        ? "Chọn hoặc gõ model dịch."
        : (syntax ?? (provider.needs_base_url ? apiBaseError(values.apiBase) : null));

  const write = async (kind: Exclude<Busy, null>): Promise<ModelWrite | null> => {
    if (problem || !provider || !managed) {
      setWriteError(problem ?? "Chọn nhà cung cấp model.");
      return null;
    }
    const request: ModelSaveRequest = {};
    if (provider.needs_base_url) request.apiBase = values.apiBase.trim();
    if (dirty) request.values = filled;
    setBusy(kind);
    setWriteError(null);
    setConnection({ status: "idle" });
    let path: string;
    try {
      path = (await services.save(request)).path;
    } catch (error) {
      setWriteError(`Không lưu được cấu hình model: ${errorMessage(error)}`);
      setBusy(null);
      return null;
    }
    setTyped({});
    setValues((v) => ({ ...v, model }));
    const patch: ModelCommit = {
      envFile: path,
      provider: provider.id,
      model,
      apiBase: provider.needs_base_url ? values.apiBase.trim() : null,
    };
    const fresh = await runCheck(path, model);
    const written = { patch, check: fresh };
    callbacks.current.onWritten?.(written);
    return written;
  };

  return {
    values,
    typed,
    dirty,
    catalog,
    provider,
    signedIn,
    model,
    saved: fields.map((f) => f.name).filter((name) => present.includes(name)),
    modelError: syntax,
    apiBaseError: baseError,
    notices,
    problem,
    busy,
    writeError,
    connection,
    managed,
    setProvider: (id) => {
      if (id === values.provider) return;
      // a new provider starts from its suggested model; what was typed for the previous one is dropped
      const next = providers?.find((p) => p.id === id);
      setValues((v) => ({ ...v, provider: id, model: next?.default_model ?? "" }));
      setTyped({});
      setWriteError(null);
      setConnection({ status: "idle" });
    },
    setModel: (m) => setValues((v) => ({ ...v, model: m })),
    setApiBase: (apiBase) => setValues((v) => ({ ...v, apiBase })),
    setField: (name, value) => setTyped((t) => ({ ...t, [name]: value })),
    reset: (next) => {
      setValues(valuesOf(next));
      setTyped({});
      setWriteError(null);
      setConnection({ status: "idle" });
      setCheckRun((n) => n + 1);
    },
    save: async () => {
      const written = await write("save");
      setBusy(null);
      return written;
    },
    saveAndCheck: async () => {
      const written = await write("check");
      if (!written) return;
      setConnection({ status: "loading" });
      try {
        const result = await withTimeout(
          services.checkConnection(written.patch.envFile, written.patch.model, corePath),
          timeoutMs,
          "Lõi dịch không trả lời sau thời gian chờ.",
        );
        setConnection({ status: "ready", value: result });
        callbacks.current.onChecked?.(result);
      } catch (error) {
        setConnection({ status: "failed", error: errorMessage(error) });
      } finally {
        setBusy(null);
      }
    },
    saveAndList: async () => {
      const written = await write("list");
      if (!written) return;
      await catalog.loadLive(provider?.needs_base_url ? values.apiBase.trim() : undefined);
      setBusy(null);
    },
    relist: async () => {
      setBusy("list");
      await catalog.loadLive();
      setBusy(null);
    },
    clearField: async (name) => {
      if (!managed) return;
      setBusy("clear");
      setWriteError(null);
      try {
        await services.clearKey(name);
        await runCheck(managed.path, model);
        callbacks.current.onKeyCleared?.();
      } catch (error) {
        setWriteError(`Không xóa được giá trị đã lưu: ${errorMessage(error)}`);
      } finally {
        setBusy(null);
      }
    },
  };
}

const seconds = (s: number) => s.toLocaleString("vi-VN", { maximumFractionDigits: 1 });

function ConnectionLine({ connection }: { connection: Load<ConnectionCheck> }) {
  if (connection.status === "idle") return null;
  if (connection.status === "loading")
    return (
      <span className="flex items-center gap-2 text-xs text-muted-foreground" role="status">
        <Spinner className="size-3.5" />
        Đang gửi một yêu cầu rất ngắn tới model…
      </span>
    );
  if (connection.status === "failed")
    return <span className="text-sm text-destructive" role="alert">{`Không kiểm được kết nối: ${connection.error}`}</span>;
  const c = connection.value;
  return c.ok ? (
    <span className="text-sm text-emerald-700 dark:text-emerald-400" role="status">
      {`${c.model ?? "Model"} phản hồi sau ${c.latency_s === null ? "?" : seconds(c.latency_s)} giây.`}
    </span>
  ) : (
    <span className="text-sm text-destructive" role="alert">{`Model không phản hồi: ${c.error ?? "không rõ lỗi"}`}</span>
  );
}

interface Props {
  form: ModelForm;
  /** For the sign-in of an account; the caller shows `AccountSignInDialog`. */
  accounts: Accounts;
  /** Offers only some of the providers (the Welcome screen's two ways in); the chosen one always stays in the list. */
  offer?(provider: ProviderInfo): boolean;
  /** The settings still name a user's own env file from an older version: say once that the key must be entered here. */
  legacyEnvFile?: boolean;
  /** How a catalog failure is shown (the Welcome screen uses the wording of its core check); defaults to a short alert with "Thử lại". */
  catalogError?(error: string, retry: () => void): ReactNode;
}

/** Provider, model, base URL, key and the two write-first buttons. The caller owns the plain Save (or the Welcome screen's next step). */
export function ModelSettings({ form, accounts, offer, legacyEnvFile = false, catalogError }: Props) {
  const { catalog, provider, values } = form;
  const busy = form.busy !== null;

  if (catalog.providers.status === "loading" || catalog.providers.status === "idle") {
    return (
      <div className="grid gap-2" role="status" aria-label="Đang tải danh sách nhà cung cấp">
        <span className="text-xs text-muted-foreground">Đang tải danh sách nhà cung cấp, lần đầu có thể mất một lúc…</span>
        <Skeleton className="h-8 w-full" />
        <Skeleton className="h-8 w-full" />
      </div>
    );
  }
  if (catalog.providers.status === "failed") {
    return catalogError ? (
      catalogError(catalog.providers.error, catalog.retry)
    ) : (
      <Alert variant="destructive">
        <AlertDescription className="flex flex-col items-start gap-2">
          <span>{`Không tải được danh sách nhà cung cấp: ${catalog.providers.error}`}</span>
          <Button type="button" variant="outline" size="sm" onClick={catalog.retry}>
            Thử lại
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  const providers = catalog.providers.value;
  const account = provider?.auth === "account";
  const plan = account && form.signedIn && provider ? planOf(`${provider.prefix}/x`) : null;
  const models = catalog.models;
  const suggestions = models.status === "ready" ? models.value.models : [];
  // Shown inside the opened list when nothing can be listed, so the popup always says why it is empty.
  const why =
    account && !form.signedIn
      ? `Đăng nhập ${provider.label} để xem các model dùng được.`
      : models.status === "loading"
        ? "Đang tải gợi ý model…"
        : models.status === "failed"
          ? `Không tải được gợi ý model (${models.error}). Bạn vẫn gõ được tên model.`
          : !suggestions.length
            ? provider?.live && !account
              ? "Chưa có gợi ý cho nhà cung cấp này: gõ tên model, hoặc bấm Lưu và tải danh sách model."
              : "Chưa có gợi ý cho nhà cung cấp này: gõ tên model."
            : null;
  const listed =
    models.status !== "ready"
      ? null
      : account
        ? `Model là phiên bản AI sẽ dịch bài. Tài khoản này dùng được ${suggestions.length} model.`
        : models.value.source === "live"
          ? `Model là phiên bản AI sẽ dịch bài. Danh sách vừa lấy từ nhà cung cấp (${suggestions.length} model).`
          : `Model là phiên bản AI sẽ dịch bài. Chọn trong danh sách, hoặc gõ tên nếu không thấy.${provider?.live ? " Bấm Lưu và tải danh sách model để xem các model mới nhất." : ""}`;

  return (
    <div className="grid gap-4">
      {legacyEnvFile && (
        <Alert>
          <AlertDescription>{LEGACY_ENV_NOTICE}</AlertDescription>
        </Alert>
      )}
      <Field>
        <FieldLabel htmlFor="model-provider">Nhà cung cấp</FieldLabel>
        <ProviderPicker
          id="model-provider"
          providers={offer ? providers.filter((p) => p.id === values.provider || offer(p)) : providers}
          value={values.provider}
          disabled={busy}
          onChange={form.setProvider}
        />
      </Field>

      {provider?.needs_base_url && (
        <Field data-invalid={!!form.apiBaseError || undefined}>
          <FieldLabel htmlFor="model-api-base">Địa chỉ máy chủ</FieldLabel>
          <Input
            id="model-api-base"
            placeholder="http://localhost:11434/v1"
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
            autoComplete="off"
            value={values.apiBase}
            aria-invalid={!!form.apiBaseError || undefined}
            onChange={(e) => form.setApiBase(e.target.value)}
          />
          {form.apiBaseError ? (
            <FieldError>{form.apiBaseError}</FieldError>
          ) : (
            <FieldDescription>
              Địa chỉ của phần mềm chạy AI, như Ollama, LM Studio hay vLLM (còn gọi là base URL). Thường kết thúc bằng /v1.
            </FieldDescription>
          )}
        </Field>
      )}

      {account && (
        <div className="grid gap-2" role="group" aria-label={`Tài khoản ${provider.label}`}>
          <AccountList accounts={accounts} only={provider.id} />
        </div>
      )}

      {provider && (
        <Field data-invalid={!!form.modelError || undefined}>
          <FieldLabel htmlFor="model-name">Model dịch</FieldLabel>
          <ModelPicker
            form={form}
            provider={provider}
            suggestions={suggestions}
            emptyText={why ?? "Không có gợi ý khớp: vẫn dùng được đúng tên bạn gõ."}
            disabled={busy}
          />
          {form.modelError ? (
            <FieldError>{form.modelError}</FieldError>
          ) : (
            <FieldDescription>
              {why ?? listed}
              {provider.needs_base_url && " Ghi đúng tên model trên máy chủ."}
            </FieldDescription>
          )}
          {plan && (
            <FieldDescription>
              {`Đang dùng gói ${plan.name}. `}
              {plan.usageUrl && <ExternalLink url={plan.usageUrl}>Quản lý mức dùng</ExternalLink>}
            </FieldDescription>
          )}
          {catalog.liveError && (
            <span className="text-sm text-destructive" role="alert">{`Không lấy được danh sách model: ${catalog.liveError}`}</span>
          )}
        </Field>
      )}

      {provider && provider.fields.length > 0 && <ProviderFields form={form} provider={provider} />}

      {form.notices.length > 0 && (
        <div className="grid gap-1" role="status">
          {form.notices.map((n) => (
            <span key={n.text} className={n.level === "error" ? "text-sm text-destructive" : "text-xs text-muted-foreground"}>
              {n.text}
            </span>
          ))}
        </div>
      )}
      {form.writeError && (
        <span className="text-sm text-destructive" role="alert">
          {form.writeError}
        </span>
      )}

      {provider && (
        <div className="grid gap-2">
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy || !!form.problem || (account && !form.signedIn)}
              onClick={() => void form.saveAndCheck()}
            >
              {form.busy === "check" && <Spinner />}
              Lưu và kiểm tra
            </Button>
            {account ? (
              <Button type="button" variant="outline" size="sm" disabled={busy || !form.signedIn} onClick={() => void form.relist()}>
                {form.busy === "list" && <Spinner />}
                Lấy lại danh sách
              </Button>
            ) : (
              provider.live && (
                <Button type="button" variant="outline" size="sm" disabled={busy || !!form.problem} onClick={() => void form.saveAndList()}>
                  {form.busy === "list" && <Spinner />}
                  Lưu và tải danh sách model
                </Button>
              )
            )}
          </div>
          <span className="text-xs text-muted-foreground">
            {account
              ? "Lưu và kiểm tra sẽ lưu model ngay, rồi gửi một câu rất ngắn để xem AI có trả lời không."
              : `${provider.live ? "Cả hai nút đều" : "Nút này"} lưu ngay những gì bạn vừa nhập. Lưu và kiểm tra còn gửi một câu rất ngắn để xem AI có trả lời không.`}
          </span>
          <ConnectionLine connection={form.connection} />
        </div>
      )}
    </div>
  );
}

interface PickerProps {
  form: ModelForm;
  provider: ProviderInfo;
  suggestions: ModelInfo[];
  emptyText: string;
  disabled: boolean;
}

/**
 * The model field, used like a select: the chevron opens the whole list (id and price), picking fills the field, typing filters it, and any typed
 * name is kept as the value ("Khác" has no list until "Lưu và tải danh sách model").
 */
function ModelPicker({ form, provider, suggestions, emptyText, disabled }: PickerProps) {
  // The text typed since the list was opened filters it; opening from the chevron or picking an item shows everything again.
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const shown = q ? suggestions.filter((m) => m.id.toLowerCase().includes(q)) : suggestions;
  return (
    <Autocomplete
      items={shown}
      filter={null}
      value={form.values.model}
      onValueChange={(value, details) => {
        form.setModel(String(value));
        setQuery(details.reason === "input-change" ? String(value) : "");
      }}
      onOpenChange={(open, details) => {
        if (open && details.reason === "trigger-press") setQuery("");
      }}
      itemToStringValue={(m: ModelInfo) => m.id}
      limit={200}
    >
      <AutocompleteInput
        id="model-name"
        placeholder={provider.default_model ?? (provider.needs_base_url ? "llama3.2" : `${provider.prefix}/…`)}
        spellCheck={false}
        autoCorrect="off"
        autoCapitalize="off"
        autoComplete="off"
        aria-invalid={!!form.modelError || undefined}
        disabled={disabled}
        triggerLabel="Mở danh sách model"
      />
      <AutocompleteContent>
        <AutocompleteEmpty>{emptyText}</AutocompleteEmpty>
        <AutocompleteList>
          {(m: ModelInfo) => (
            <AutocompleteItem key={m.id} value={m}>
              <span className="grid min-w-0">
                <span className="truncate font-mono text-xs">{m.id}</span>
                <span className="text-xs text-muted-foreground empty:hidden">{priceText(m, provider.billing)}</span>
              </span>
            </AutocompleteItem>
          )}
        </AutocompleteList>
      </AutocompleteContent>
    </Autocomplete>
  );
}
