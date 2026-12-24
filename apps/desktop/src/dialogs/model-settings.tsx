// The app's own model configuration, shared by Settings and the Welcome screen: provider (from the core's catalog), model (a suggestion
// or any LiteLLM name), key, and a base URL for a self-chosen OpenAI-compatible endpoint. Model, provider and base URL go to settings.json
// through the caller; the key goes only to Rust (`save_model_config`), lives in React state until then and is cleared right after.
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
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Spinner } from "@/components/ui/spinner";
import { LEGACY_ENV_NOTICE, modelArg, modelError, type SettingsNotice, settingsNotices } from "../state/settings";
import type { Settings } from "../state/store";
import type { ConnectionCheck, EnvCheck, ModelConfigPath, ModelSaveRequest } from "../translate/client";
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
  if (!value) return "Nhập base URL của máy chủ, ví dụ http://localhost:11434/v1.";
  if (value.length > MAX_API_BASE_LEN) return "Base URL không được quá 2048 ký tự.";
  // biome-ignore lint/suspicious/noControlCharactersInRegex: rejecting control characters is the point
  if (/[\s\u0000-\u001f\u007f]/.test(value)) return "Base URL có khoảng trắng hoặc ký tự điều khiển.";
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return "Base URL không hợp lệ. Ví dụ: http://localhost:11434/v1";
  }
  if ((url.protocol !== "http:" && url.protocol !== "https:") || !url.hostname)
    return "Base URL phải bắt đầu bằng http:// hoặc https:// và có tên máy chủ.";
  if (url.username || url.password) return "Base URL không được chứa tên người dùng hay mật khẩu (user:pass@): hãy nhập key ở ô key.";
  if (url.search || url.hash || value.includes("?") || value.includes("#")) return "Base URL không được có phần ?query hay #fragment.";
  return null;
}

/** `name` as `<prefix>/<name>` unless it already is (the core's `_qualified`). */
export function qualifyModel(prefix: string, model: string): string {
  const m = model.trim();
  return !m || m.startsWith(`${prefix}/`) ? m : `${prefix}/${m}`;
}

const usd = (n: number) => n.toLocaleString("vi-VN", { maximumFractionDigits: 4 });

/** Price line of a suggestion: USD per million tokens in and out, or why it is unknown. */
export function priceText(m: ModelInfo): string {
  const price =
    m.price_in === null && m.price_out === null
      ? "chưa biết giá"
      : `${m.price_in === null ? "?" : usd(m.price_in)} / ${m.price_out === null ? "?" : usd(m.price_out)} USD mỗi triệu token`;
  return m.chat === false ? `${price} · không phải model trò chuyện` : price;
}

type Busy = "save" | "check" | "list" | "clear" | null;

interface FormOptions {
  /** The form is shown (the app's own configuration is chosen): only then does it load the catalog and check the managed file. */
  active: boolean;
  services: ModelServices;
  managed: ModelConfigPath | null;
  corePath: string | null;
  timeoutMs?: number;
  /** After every successful write (Save, "Lưu và kiểm tra", "Lưu và lấy danh sách"): the caller applies `patch` to the settings. */
  onWritten?(write: ModelWrite): void;
  /** After a key was removed from the managed file. */
  onKeyCleared?(): void;
  /** After "Lưu và kiểm tra" got an answer from the model through the core. */
  onChecked?(result: ConnectionCheck): void;
}

export interface ModelForm {
  values: { provider: string | null; model: string; apiBase: string };
  key: string;
  catalog: ModelCatalogView;
  /** The chosen provider's catalog entry, once the catalog is loaded. */
  provider: ProviderInfo | null;
  /** The model as it will be saved (`openai/` added for a self-chosen endpoint). */
  model: string;
  keySaved: boolean;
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
  setKey(key: string): void;
  /** Back to `initial` (the dialog opens again): the typed key is dropped. */
  reset(initial: ModelValues): void;
  save(): Promise<ModelWrite | null>;
  saveAndCheck(): Promise<void>;
  saveAndList(): Promise<void>;
  clearKey(): Promise<void>;
}

const valuesOf = (v: ModelValues) => ({ provider: v.provider, model: v.model, apiBase: v.apiBase ?? "" });

export function useModelForm(initial: ModelValues, options: FormOptions): ModelForm {
  const { active, services, managed, corePath, timeoutMs = CATALOG_TIMEOUT_MS } = options;
  const [values, setValues] = useState(() => valuesOf(initial));
  const [key, setKey] = useState("");
  const [check, setCheck] = useState<Load<EnvCheck>>({ status: "idle" });
  const [busy, setBusy] = useState<Busy>(null);
  const [writeError, setWriteError] = useState<string | null>(null);
  const [connection, setConnection] = useState<Load<ConnectionCheck>>({ status: "idle" });
  const callbacks = useRef(options);
  callbacks.current = options;

  const catalog = useModelCatalog(services, { active, provider: values.provider, corePath, timeoutMs });
  const providers = catalog.providers.status === "ready" ? catalog.providers.value : null;
  const provider = providers?.find((p) => p.id === values.provider) ?? null;
  const model = provider?.needs_base_url ? qualifyModel(provider.prefix, values.model) : values.model.trim();

  // Which keys the managed file holds (names only), checked again when the form opens, the model changes or the form is reset.
  const managedPath = managed?.path ?? null;
  const checkModel = modelError(model) ? null : modelArg(model);
  const [checkRun, setCheckRun] = useState(0);
  useEffect(() => {
    if (!active || !managedPath) return;
    let stale = false;
    const timer = setTimeout(() => {
      services.checkEnv(managedPath, checkModel).then(
        (fresh) => stale || setCheck({ status: "ready", value: fresh }),
        (error: unknown) => stale || setCheck({ status: "failed", error: errorMessage(error) }),
      );
    }, 250);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [active, managedPath, checkModel, services, checkRun]);
  /** The check right after a write or a key removal, with the committed model. */
  const runCheck = async (path: string, forModel: string): Promise<EnvCheck | null> => {
    try {
      const fresh = await services.checkEnv(path, modelError(forModel) ? null : modelArg(forModel));
      setCheck({ status: "ready", value: fresh });
      return fresh;
    } catch (error) {
      setCheck({ status: "failed", error: errorMessage(error) });
      return null;
    }
  };

  const current = check.status === "ready" ? check.value : null;
  const present = current?.keyVarsPresent ?? [];
  const keySaved = !!provider && present.includes(provider.key_var);
  const typedKey = key.trim() !== "";
  // A key typed but not saved yet counts as present: the notices describe what the file will hold once saved.
  const effective: EnvCheck | null =
    current && typedKey && provider
      ? {
          ...current,
          keyVarsPresent: [...present, provider.key_var],
          ...(current.status === "missing_key" ? { status: "ok" as const, message: null, missing: [] } : {}),
        }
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
    const typed = key.trim();
    if (typed) {
      request.keyVar = provider.key_var;
      request.key = typed;
    }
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
    setKey("");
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
    key,
    catalog,
    provider,
    model,
    keySaved,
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
      // a new provider starts from its suggested model; a key typed for the previous one is dropped
      const next = providers?.find((p) => p.id === id);
      setValues((v) => ({ ...v, provider: id, model: next?.default_model ?? "" }));
      setKey("");
      setWriteError(null);
      setConnection({ status: "idle" });
    },
    setModel: (m) => setValues((v) => ({ ...v, model: m })),
    setApiBase: (apiBase) => setValues((v) => ({ ...v, apiBase })),
    setKey,
    reset: (next) => {
      setValues(valuesOf(next));
      setKey("");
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
    clearKey: async () => {
      if (!provider || !managed) return;
      setBusy("clear");
      setWriteError(null);
      try {
        await services.clearKey(provider.key_var);
        await runCheck(managed.path, model);
        callbacks.current.onKeyCleared?.();
      } catch (error) {
        setWriteError(`Không xóa được key: ${errorMessage(error)}`);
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
  /** The settings still name a user's own env file from an older version: say once that the key must be entered here. */
  legacyEnvFile?: boolean;
  /** How a catalog failure is shown (the Welcome screen uses the wording of its core check); defaults to a short alert with "Thử lại". */
  catalogError?(error: string, retry: () => void): ReactNode;
}

/** Provider, model, base URL, key and the two write-first buttons. The caller owns the plain Save (or the Welcome screen's next step). */
export function ModelSettings({ form, legacyEnvFile = false, catalogError }: Props) {
  const { catalog, provider, values } = form;
  const busy = form.busy !== null;

  if (catalog.providers.status === "loading" || catalog.providers.status === "idle") {
    return (
      <div className="grid gap-2" role="status" aria-label="Đang tải danh sách nhà cung cấp">
        <span className="text-xs text-muted-foreground">Đang tải danh sách nhà cung cấp từ lõi dịch (lần đầu có thể mất một lúc)…</span>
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
          <span>{`Không tải được danh sách nhà cung cấp từ lõi dịch: ${catalog.providers.error}`}</span>
          <Button type="button" variant="outline" size="sm" onClick={catalog.retry}>
            Thử lại
          </Button>
        </AlertDescription>
      </Alert>
    );
  }

  const providers = catalog.providers.value;
  const items = providers.map((p) => ({ value: p.id, label: p.label }));
  const models = catalog.models;
  const suggestions = models.status === "ready" ? models.value.models : [];
  // Shown inside the opened list when nothing can be listed, so the popup always says why it is empty.
  const emptyText = suggestions.length
    ? "Không có gợi ý khớp: vẫn dùng được đúng tên bạn gõ."
    : models.status === "loading"
      ? "Đang tải gợi ý model…"
      : models.status === "failed"
        ? `Không tải được gợi ý model (${models.error}). Bạn vẫn gõ được tên model.`
        : "Chưa có gợi ý cho nhà cung cấp này: gõ tên model, hoặc bấm Lưu và lấy danh sách.";

  return (
    <div className="grid gap-4">
      {legacyEnvFile && (
        <Alert>
          <AlertDescription>{LEGACY_ENV_NOTICE}</AlertDescription>
        </Alert>
      )}
      <Field>
        <FieldLabel htmlFor="model-provider">Nhà cung cấp</FieldLabel>
        <Select items={items} value={values.provider} onValueChange={(v) => typeof v === "string" && form.setProvider(v)}>
          <SelectTrigger id="model-provider" className="w-full" disabled={busy}>
            <SelectValue placeholder="Chọn nhà cung cấp" />
          </SelectTrigger>
          <SelectContent>
            {items.map((item) => (
              <SelectItem key={item.value} value={item.value}>
                {item.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </Field>

      {provider?.needs_base_url && (
        <Field data-invalid={!!form.apiBaseError || undefined}>
          <FieldLabel htmlFor="model-api-base">Base URL</FieldLabel>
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
              Địa chỉ của máy chủ tương thích OpenAI (Ollama, LM Studio, vLLM…); thường kết thúc bằng /v1.
            </FieldDescription>
          )}
        </Field>
      )}

      {provider && (
        <Field data-invalid={!!form.modelError || undefined}>
          <FieldLabel htmlFor="model-name">Model dịch</FieldLabel>
          <ModelPicker form={form} provider={provider} suggestions={suggestions} emptyText={emptyText} disabled={busy} />
          {form.modelError ? (
            <FieldError>{form.modelError}</FieldError>
          ) : (
            <FieldDescription>
              {models.status === "loading"
                ? "Đang tải gợi ý model…"
                : models.status === "failed"
                  ? `Không tải được gợi ý model (${models.error}). Bạn vẫn gõ được tên model.`
                  : models.status === "ready" && models.value.source === "live"
                    ? `Danh sách lấy trực tiếp từ nhà cung cấp (${suggestions.length} model).`
                    : suggestions.length === 0
                      ? "Chưa có gợi ý cho nhà cung cấp này: gõ tên model, hoặc bấm Lưu và lấy danh sách."
                      : provider.live_only
                        ? "Bảng giá của LiteLLM thiếu nhiều model của nhà cung cấp này: bấm Lưu và lấy danh sách để xem đủ."
                        : "Gợi ý từ bảng giá của LiteLLM; gõ được cả model không có trong danh sách."}
              {provider.needs_base_url && " Ghi tên model trên máy chủ; ứng dụng tự thêm openai/ phía trước."}
            </FieldDescription>
          )}
          {catalog.liveError && (
            <span className="text-sm text-destructive" role="alert">{`Không lấy được danh sách model: ${catalog.liveError}`}</span>
          )}
        </Field>
      )}

      {provider && (
        <Field>
          <div className="flex flex-wrap items-center gap-2">
            <FieldLabel htmlFor="model-key">{provider.requires_key ? "Key" : "Key (không bắt buộc)"}</FieldLabel>
            {form.keySaved && <Badge variant="secondary">Đã lưu key</Badge>}
            <span className="flex-1" />
            {form.keySaved && (
              <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={() => void form.clearKey()}>
                Xóa key
              </Button>
            )}
          </div>
          <Input
            id="model-key"
            type="password"
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
            autoComplete="new-password"
            placeholder={
              form.keySaved
                ? "Để trống để giữ key đã lưu"
                : provider.requires_key
                  ? "Dán key của nhà cung cấp"
                  : "Để trống nếu máy chủ không cần key"
            }
            value={form.key}
            disabled={busy}
            onChange={(e) => form.setKey(e.target.value)}
          />
          <FieldDescription>
            {provider.requires_key ? "" : "Ollama, LM Studio thường không cần key. "}
            Key được lưu vào file riêng của ứng dụng trên máy này (chỉ tài khoản của bạn đọc được) và không bao giờ hiện lại ở đây.
          </FieldDescription>
        </Field>
      )}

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
            <Button type="button" variant="outline" size="sm" disabled={busy || !!form.problem} onClick={() => void form.saveAndCheck()}>
              {form.busy === "check" && <Spinner />}
              Lưu và kiểm tra
            </Button>
            <Button type="button" variant="outline" size="sm" disabled={busy || !!form.problem} onClick={() => void form.saveAndList()}>
              {form.busy === "list" && <Spinner />}
              Lưu và lấy danh sách
            </Button>
          </div>
          <span className="text-xs text-muted-foreground">
            Hai nút này ghi ngay key, model và base URL vào cấu hình của ứng dụng, kể cả khi sau đó bạn đóng mà không bấm Lưu.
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
 * name is kept as the value (OpenRouter and "Khác" have no list until "Lưu và lấy danh sách").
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
                <span className="text-xs text-muted-foreground">{priceText(m)}</span>
              </span>
            </AutocompleteItem>
          )}
        </AutocompleteList>
      </AutocompleteContent>
    </Autocomplete>
  );
}
