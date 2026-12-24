// Which environment variables the gateway keeps. startup.ts applies it before pi-ai loads.
//
// pi-ai and the SDKs under it read many variables on their own (AWS_*, GOOGLE_*, HF_TOKEN, CLOUDFLARE_*, ...). A machine that happens to have
// them must not get calls billed to its cloud account, so only the provider variables the caller names in TWINLEX_GATEWAY_ENV stay.
import { CUSTOM_KEY_VAR, PROVIDERS } from "./providers.ts";

export const NAMED_VARS = "TWINLEX_GATEWAY_ENV";
export const SORT_VAR = "TWINLEX_PROVIDER_SORT";
export const ACCOUNTS_VAR = "TWINLEX_ACCOUNTS_FILE";
export const TIMEOUT_VAR = "TWINLEX_GATEWAY_TIMEOUT_S";

const KEPT = new Set([
  ...["PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "LC_ALL", "TMPDIR", "TEMP", "TMP", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"],
  ...["USERPROFILE", "USERNAME", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA", "PROGRAMDATA", "PROGRAMFILES"],
  ...["SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "PATHEXT"],
  ...["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "NODE_EXTRA_CA_CERTS", "SSL_CERT_FILE", "SSL_CERT_DIR"],
  ...[NAMED_VARS, CUSTOM_KEY_VAR, SORT_VAR, ACCOUNTS_VAR, TIMEOUT_VAR],
]);
const PROVIDER_VARS = new Set(PROVIDERS.flatMap((p) => p.fields.map((f) => f.name)));

export type Environment = Record<string, string | undefined>;

/** Removes every variable of `env` that is neither kept above nor a known provider variable named in TWINLEX_GATEWAY_ENV. */
export function cleanEnvironment(env: Environment): void {
  const named = new Set((env[NAMED_VARS] ?? "").split(",").map((name) => name.trim()));
  for (const name of Object.keys(env)) {
    // Upper case: Windows keeps names such as `Path`, and proxy variables are often lower case.
    if (!KEPT.has(name.toUpperCase()) && !(named.has(name) && PROVIDER_VARS.has(name))) delete env[name];
  }
  // The AWS SDK retries by itself and asks the EC2 metadata address for credentials; the caller retries, and a laptop has no such address.
  env.AWS_MAX_ATTEMPTS = "1";
  env.AWS_EC2_METADATA_DISABLED = "true";
}

/** The values of `env` that must never appear in a message. */
export function secretsOf(env: Environment): string[] {
  const names = [CUSTOM_KEY_VAR, ...PROVIDERS.flatMap((p) => p.fields.filter((f) => f.secret).map((f) => f.name))];
  return names.flatMap((name) => env[name]?.trim() || []);
}
