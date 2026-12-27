// Providers and models offered by the app's own model configuration, from the core's `catalog` command (through Rust `fetch_catalog`).
// The first call may have to start the Python core (`uv run` can take a while), so results are kept for the app session and every call
// has a deadline. Nothing here knows a provider by name: the table is the core's.
import type { ModelCatalog, ModelInfo, ProviderInfo } from "@twinlex/contracts/model-catalog";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  type CatalogRequest,
  type ConnectionCheck,
  checkConnection,
  checkEnvFile,
  clearModelKey,
  type EnvCheck,
  fetchCatalog,
  type ModelSaveRequest,
  saveModelConfig,
} from "../translate/client";

/** What the model configuration does with the machine (tests replace it with a fake). No call returns a key value. */
export interface ModelServices {
  fetchCatalog(request: CatalogRequest): Promise<ModelCatalog>;
  save(request: ModelSaveRequest): Promise<{ path: string }>;
  clearKey(keyVar: string): Promise<{ path: string }>;
  checkEnv(envFile: string | null, model: string | null, corePath: string | null): Promise<EnvCheck>;
  checkConnection(envFile: string | null, model: string | null, corePath: string | null): Promise<ConnectionCheck>;
}

export const appModelServices: ModelServices = {
  fetchCatalog,
  save: saveModelConfig,
  clearKey: clearModelKey,
  checkEnv: checkEnvFile,
  checkConnection,
};

/** Above Rust's own 120 s limit for the catalog, so Rust's message usually wins; this one only guards against an answer that never comes. */
export const CATALOG_TIMEOUT_MS = 130_000;

export type Load<T> = { status: "idle" } | { status: "loading" } | { status: "ready"; value: T } | { status: "failed"; error: string };

export interface ModelList {
  models: ModelInfo[];
  source: "registry" | "live";
}

export const errorMessage = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/** Rejects with `message` when `promise` has not settled after `ms`. */
export function withTimeout<T>(promise: Promise<T>, ms: number, message: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), ms);
    promise.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (error: unknown) => {
        clearTimeout(timer);
        reject(error);
      },
    );
  });
}

const TIMEOUT_TEXT = "Lõi dịch không trả danh mục model sau thời gian chờ. Kiểm tra lõi và mạng rồi thử lại.";

/** Session cache per services object (a test's fake services start empty). Keys: `providers|<core>` and `models|<core>|<provider>`. */
const caches = new WeakMap<ModelServices, Map<string, ProviderInfo[] | ModelList>>();
function cacheOf(services: ModelServices): Map<string, ProviderInfo[] | ModelList> {
  let cache = caches.get(services);
  if (!cache) caches.set(services, (cache = new Map()));
  return cache;
}

/** The models of one provider (from the session cache when there; an account is always asked again: another one may be signed in). */
export async function loadModels(
  services: ModelServices,
  provider: ProviderInfo,
  corePath: string | null,
  timeoutMs = CATALOG_TIMEOUT_MS,
): Promise<ModelInfo[]> {
  const account = provider.auth === "account";
  const cache = cacheOf(services);
  const key = `models|${corePath ?? ""}|${provider.id}`;
  const hit = account ? undefined : (cache.get(key) as ModelList | undefined);
  if (hit) return hit.models;
  const catalog = await withTimeout(
    services.fetchCatalog({ provider: provider.id, corePath: corePath ?? undefined, ...(account ? { live: true } : {}) }),
    timeoutMs,
    TIMEOUT_TEXT,
  );
  const list: ModelList = { models: catalog.models ?? [], source: catalog.source === "live" ? "live" : "registry" };
  cache.set(key, list);
  return list.models;
}

interface Options {
  /** Load only while the app's own configuration is shown. */
  active: boolean;
  provider: string | null;
  /** `provider` is an account that is signed in. */
  signedIn: boolean;
  corePath: string | null;
  timeoutMs?: number;
}

export interface ModelCatalogView {
  providers: Load<ProviderInfo[]>;
  /** Suggestions for `provider`: the gateway's bundled list, or the live list once fetched. An account has only the live list: what it may use. */
  models: Load<ModelList>;
  /** Why the last live list failed (the previous suggestions stay). */
  liveError: string | null;
  /** Loads the providers (and the models of the chosen provider) again, skipping the cache. */
  retry(): void;
  /** Asks the provider itself for its models (the keys must already be in the managed file); true on success. */
  loadLive(baseUrl?: string): Promise<boolean>;
}

export function useModelCatalog(
  services: ModelServices,
  { active, provider, signedIn, corePath, timeoutMs = CATALOG_TIMEOUT_MS }: Options,
): ModelCatalogView {
  const [providers, setProviders] = useState<Load<ProviderInfo[]>>({ status: "idle" });
  const [models, setModels] = useState<Load<ModelList>>({ status: "idle" });
  const [liveError, setLiveError] = useState<string | null>(null);
  const [nonce, setNonce] = useState(0);
  const forced = useRef(false);
  const core = corePath ?? undefined;
  const coreKey = corePath ?? "";

  useEffect(() => {
    if (!active) return;
    const cache = cacheOf(services);
    const key = `providers|${coreKey}`;
    const hit = forced.current ? undefined : cache.get(key);
    if (hit) {
      setProviders({ status: "ready", value: hit as ProviderInfo[] });
      return;
    }
    let stale = false;
    setProviders({ status: "loading" });
    withTimeout(services.fetchCatalog({ corePath: core }), timeoutMs, TIMEOUT_TEXT).then(
      (catalog) => {
        cache.set(key, catalog.providers);
        if (!stale) setProviders({ status: "ready", value: catalog.providers });
      },
      (error: unknown) => stale || setProviders({ status: "failed", error: errorMessage(error) }),
    );
    return () => {
      stale = true;
    };
  }, [active, services, core, coreKey, timeoutMs, nonce]);

  const auth = (providers.status === "ready" && providers.value.find((p) => p.id === provider)?.auth) || null;

  // Runs after the providers effect of the same render, so a retry skips both caches before the flag is reset here.
  useEffect(() => {
    const force = forced.current;
    forced.current = false;
    setLiveError(null);
    const account = auth === "account";
    if (!active || !provider || !auth || (account && !signedIn)) {
      setModels({ status: "idle" });
      return;
    }
    const cache = cacheOf(services);
    const key = `models|${coreKey}|${provider}`;
    const hit = force || account ? undefined : cache.get(key); // another account may have signed in since: always ask
    if (hit) {
      setModels({ status: "ready", value: hit as ModelList });
      return;
    }
    let stale = false;
    setModels({ status: "loading" });
    withTimeout(services.fetchCatalog({ provider, corePath: core, ...(account ? { live: true } : {}) }), timeoutMs, TIMEOUT_TEXT).then(
      (catalog) => {
        const list: ModelList = { models: catalog.models ?? [], source: catalog.source === "live" ? "live" : "registry" };
        cache.set(key, list);
        if (!stale) setModels({ status: "ready", value: list });
      },
      (error: unknown) => stale || setModels({ status: "failed", error: errorMessage(error) }),
    );
    return () => {
      stale = true;
    };
  }, [active, services, provider, auth, signedIn, core, coreKey, timeoutMs, nonce]);

  const retry = useCallback(() => {
    forced.current = true;
    setNonce((n) => n + 1);
  }, []);

  const loadLive = useCallback(
    async (baseUrl?: string): Promise<boolean> => {
      if (!provider) return false;
      setLiveError(null);
      try {
        const catalog = await withTimeout(
          services.fetchCatalog({ provider, live: true, corePath: core, ...(baseUrl ? { baseUrl } : {}) }),
          timeoutMs,
          TIMEOUT_TEXT,
        );
        const list: ModelList = { models: catalog.models ?? [], source: "live" };
        cacheOf(services).set(`models|${coreKey}|${provider}`, list);
        setModels({ status: "ready", value: list });
        return true;
      } catch (error) {
        setLiveError(errorMessage(error));
        return false;
      }
    },
    [services, provider, core, coreKey, timeoutMs],
  );

  return { providers, models, liveError, retry, loadLive };
}
