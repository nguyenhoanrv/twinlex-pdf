// Keeps keys and tokens out of every message the gateway sends or prints.

const MIN_SECRET_LENGTH = 6;
const KEY_LIKE = [
  /\bsk-[A-Za-z0-9_\-*]{8,}/g,
  /\bBearer\s+[A-Za-z0-9._~+/=\-*]{8,}/gi,
  /\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]*)?/g, // JWT
  /\bAIza[A-Za-z0-9_-]{20,}/g,
  /[^\s"']*\*{3,}[^\s"']*/g, // a key the provider already masked in part
];

/** `text` without the given secrets (also in their JSON-escaped form) and without anything that looks like a key. */
export function redact(text: string, secrets: Iterable<string> = []): string {
  const known = [...new Set(secrets)].filter((s) => s.length >= MIN_SECRET_LENGTH).sort((a, b) => b.length - a.length);
  let clean = text;
  for (const value of known) {
    clean = clean.replaceAll(value, "***");
    const escaped = JSON.stringify(value).slice(1, -1);
    if (escaped !== value) clean = clean.replaceAll(escaped, "***");
  }
  for (const pattern of KEY_LIKE) clean = clean.replace(pattern, "***");
  return clean;
}

/**
 * For sign-in errors: pi-ai puts whole token responses into some of them, and those tokens are not known to the gateway, so JSON and long
 * opaque words are dropped.
 */
export function redactSignIn(text: string): string {
  return redact(text.replace(/[{[][\s\S]*[}\]]/g, "…")).replace(/[A-Za-z0-9_\-.~+/=]{32,}/g, "***");
}
