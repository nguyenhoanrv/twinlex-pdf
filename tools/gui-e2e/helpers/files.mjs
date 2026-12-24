import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

/** Every file named `name` under `dir` (recursive, without following links). */
export function findFiles(dir, name) {
  const found = [];
  const walk = (d) => {
    let entries;
    try {
      entries = readdirSync(d, { withFileTypes: true });
    } catch {
      return;
    }
    for (const e of entries) {
      const full = join(d, e.name);
      if (e.isDirectory()) walk(full);
      else if (e.name === name) found.push(full);
    }
  };
  walk(dir);
  return found;
}

export const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));
export const size = (file) => statSync(file).size;

/** Poll `fn` until it returns something truthy; fails with `message` after `timeout` ms (a condition, never a fixed sleep). */
export function until(fn, message, timeout = 300_000) {
  return browser.waitUntil(async () => !!(await fn()), { timeout, interval: 1000, timeoutMsg: message });
}
