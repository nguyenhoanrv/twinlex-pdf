import { getCurrentWindow } from "@tauri-apps/api/window";
import { createContext, type ReactNode, useContext, useEffect, useLayoutEffect, useState } from "react";
import type { Settings } from "@/state/store";

export type ThemeSetting = Settings["theme"];
export type ResolvedTheme = "light" | "dark";

/** Copy of settings.json's `theme` in localStorage: readable synchronously before the first paint, while the Tauri store has not loaded yet. */
const STORAGE_KEY = "twinlex.theme";
const DARK_QUERY = "(prefers-color-scheme: dark)";

function isThemeSetting(value: unknown): value is ThemeSetting {
  return value === "system" || value === "light" || value === "dark";
}

/** Theme saved by the previous run; `system` when there is none, the value is unknown, or localStorage is unusable. */
export function readStoredTheme(): ThemeSetting {
  try {
    const value = window.localStorage.getItem(STORAGE_KEY);
    return isThemeSetting(value) ? value : "system";
  } catch {
    return "system";
  }
}

function storeTheme(theme: ThemeSetting): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, theme);
  } catch {
    // Could not write (storage full, blocked): the next launch only flashes the theme; settings.json stays the source of truth.
  }
}

function systemPrefersDark(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia(DARK_QUERY).matches;
}

export function resolveTheme(theme: ThemeSetting, systemDark: boolean): ResolvedTheme {
  return theme === "system" ? (systemDark ? "dark" : "light") : theme;
}

function applyTheme(resolved: ResolvedTheme): void {
  document.documentElement.classList.toggle("dark", resolved === "dark");
}

/** Call before the first `render`: sets the `dark` class from the saved copy so the app does not flash light when it opens in the dark theme. */
export function applyStoredTheme(): void {
  applyTheme(resolveTheme(readStoredTheme(), systemPrefersDark()));
}

const ResolvedThemeContext = createContext<ResolvedTheme | null>(null);

/** Theme currently shown (`light`/`dark`); outside `ThemeProvider` it follows the system. */
export function useResolvedTheme(): ResolvedTheme {
  return useContext(ResolvedThemeContext) ?? (systemPrefersDark() ? "dark" : "light");
}

/**
 * Sets the `dark` class on <html> from `theme` (taken from settings), listens to `prefers-color-scheme` only when it is `system`,
 * and writes a copy to localStorage for the next launch.
 */
export function ThemeProvider({ theme, children }: { theme: ThemeSetting; children: ReactNode }) {
  const [systemDark, setSystemDark] = useState(systemPrefersDark);

  useEffect(() => {
    if (theme !== "system" || typeof window.matchMedia !== "function") return;
    const query = window.matchMedia(DARK_QUERY);
    const sync = () => setSystemDark(query.matches);
    sync();
    query.addEventListener("change", sync);
    return () => query.removeEventListener("change", sync);
  }, [theme]);

  const resolved = resolveTheme(theme, systemDark);
  useLayoutEffect(() => applyTheme(resolved), [resolved]);
  useEffect(() => storeTheme(theme), [theme]);
  // The system title bar (Windows, Linux) follows the chosen theme too; `null` gives it back to the system
  useEffect(() => {
    try {
      void getCurrentWindow()
        .setTheme(theme === "system" ? null : theme)
        .catch(() => {});
    } catch {
      // no Tauri window (tests, a plain browser)
    }
  }, [theme]);

  return <ResolvedThemeContext.Provider value={resolved}>{children}</ResolvedThemeContext.Provider>;
}
