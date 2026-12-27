import { useEffect, useRef } from "react";

/** Esc coming from inside these elements belongs to them (closing a dialog, leaving a field): it does not clear the page selection. */
export const ESC_OWNERS = "input, textarea, select, dialog, [role='dialog'], [contenteditable='true']";

export interface ShortcutHandlers {
  open(): void;
  settings(): void;
  find(): void;
  findNext(): void;
  findPrev(): void;
  zoomIn(): void;
  zoomOut(): void;
  zoomFit(): void;
  sidebar(): void;
  help(): void;
  /** ⌘S: save a copy of the translation. */
  save(): void;
  /** ⌘K: works from a text field too. */
  palette(): void;
  nextPage(): void;
  prevPage(): void;
  focus(): void;
  /** ⇧⌘1, ⇧⌘2: original only, translation only (press again to return to two panes); ⇧⌘0: back to two panes. */
  soloSource(): void;
  soloTranslation(): void;
  bothPanes(): void;
  /** Esc not belonging to any field or dialog; the caller decides what to do (exit Focus mode when no floating toolbar is open). */
  escape(): void;
}

type ModifierKey = Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "shiftKey" | "altKey">;
type SoloAction = "soloSource" | "soloTranslation" | "bothPanes";
type ModAction =
  "open" | "settings" | "find" | "findNext" | "findPrev" | "zoomIn" | "zoomOut" | "zoomFit" | "sidebar" | "help" | "palette" | "save";
type PlainAction = "nextPage" | "prevPage" | "focus" | "help";

/** Action name for a ⌘ (or Ctrl) combination, or null if it is not an app shortcut. */
export function shortcutFor(e: ModifierKey): ModAction | null {
  if (!(e.metaKey || e.ctrlKey) || e.altKey) return null;
  const key = e.key.toLowerCase();
  if (key === "o" && !e.shiftKey) return "open";
  if (key === "k" && !e.shiftKey) return "palette";
  if (key === "s" && !e.shiftKey) return "save";
  if (key === "," && !e.shiftKey) return "settings";
  if (key === "f" && !e.shiftKey) return "find";
  if (key === "g") return e.shiftKey ? "findPrev" : "findNext";
  if (key === "=" || key === "+") return "zoomIn";
  if (key === "-" || key === "_") return "zoomOut";
  if (key === "0") return "zoomFit";
  if (key === "\\" && !e.shiftKey) return "sidebar";
  if (key === "/" && !e.shiftKey) return "help";
  return null;
}

/**
 * ⇧⌘1, ⇧⌘2, ⇧⌘0 (or Ctrl): checks `code` (the physical key) because with Shift `key` is "!", "@", ")" depending on the keyboard.
 * Checked before `shortcutFor` so that ⇧⌘0 does not become ⌘0 (fit to pane) on keyboards that type digits with Shift.
 */
export function soloKeyFor(e: ModifierKey & Pick<KeyboardEvent, "code">): SoloAction | null {
  if (!(e.metaKey || e.ctrlKey) || !e.shiftKey || e.altKey) return null;
  if (e.code === "Digit1") return "soloSource";
  if (e.code === "Digit2") return "soloTranslation";
  if (e.code === "Digit0") return "bothPanes";
  return null;
}

/** Action for keys without ⌘: page turning, F (Focus), ? (cheat sheet). Does not check focus (see `plainKeyBlocked`). */
export function plainKeyFor(e: ModifierKey & Pick<KeyboardEvent, "isComposing">): PlainAction | null {
  // composing with an input method (Telex, VNI): the key belongs to the IME; WebKit reports "Process" while composing
  if (e.isComposing || e.key === "Process" || e.metaKey || e.ctrlKey || e.altKey) return null;
  if (e.key === "?") return "help";
  if ((e.key === "f" || e.key === "F") && !e.shiftKey) return "focus";
  if (e.key === "ArrowRight" || e.key === "PageDown") return "nextPage";
  if (e.key === "ArrowLeft" || e.key === "PageUp") return "prevPage";
  if (e.key === " ") return e.shiftKey ? "prevPage" : "nextPage";
  return null;
}

/** Places where arrow and letter keys belong to the component: tab lists, splitters, toggle groups, menus. */
const KEY_OWNERS = "[role='tablist'], [role='separator'], [role='radiogroup'], [role='menu'], [role='listbox'], [data-slot='toggle-group']";
/** A dialog is open (blocks even when focus is not yet inside it). */
const OPEN_DIALOG =
  "[data-slot='dialog-content'], [data-slot='sheet-content'], [data-slot='drawer-content'], [role='alertdialog'], dialog[open]";

/** A dialog is open. */
export const dialogOpen = (doc: Document = document): boolean => doc.querySelector(OPEN_DIALOG) !== null;

/** Focus is in an input, textarea, contenteditable (CodeMirror), or a dialog is open (blocks even when focus is not yet inside it). */
export function typingOrDialog(target: EventTarget | null, doc: Document = document): boolean {
  const el = target instanceof Element ? target : null;
  return !!el?.closest(ESC_OWNERS) || doc.querySelector(OPEN_DIALOG) !== null;
}

/** Keys without ⌘ are ignored while typing or with a dialog open (`typingOrDialog`), or with focus in a component handling its own keys. */
export function plainKeyBlocked(target: EventTarget | null, key: string, doc: Document = document): boolean {
  const el = target instanceof Element ? target : null;
  if (el?.closest(KEY_OWNERS)) return true;
  // Space on a button or link activates it
  if (key === " " && el?.closest("button, a[href], [role='button'], [role='checkbox'], [role='switch']")) return true;
  return typingOrDialog(target, doc);
}

/**
 * What an Esc reaching the global listener (not belonging to a field or dialog) does: if a floating toolbar or card is open, let it
 * close; then exit Focus (see reader/focus-exit.tsx); then return to two panes when viewing one side only.
 */
export function escapeStep({
  floatingOpen,
  focus,
  solo,
}: {
  floatingOpen: boolean;
  focus: boolean;
  solo: boolean;
}): "focus" | "solo" | null {
  if (floatingOpen) return null;
  if (focus) return "focus";
  return solo ? "solo" : null;
}

/**
 * App shortcuts: ⌘O open, ⌘, Settings, ⌘F find, ⌘G / ⇧⌘G next/previous result, ⌘= / ⌘- zoom, ⌘0 fit to pane, ⌘\ sidebar,
 * ⌘/ or ? cheat sheet; ⇧⌘1 original only, ⇧⌘2 translation only, ⇧⌘0 back to two panes (not while typing, composing in an IME, or with
 * a dialog open); ← → Space ⇧Space PageUp PageDown turn pages, F Focus mode, Esc.
 */
export function useShortcuts(handlers: ShortcutHandlers): void {
  const ref = useRef(handlers);
  ref.current = handlers;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        // floating components let Esc pass through to here (no preventDefault); fields and dialogs handle their own Esc
        if (e.defaultPrevented || e.isComposing) return;
        if (e.target instanceof Element && e.target.closest(ESC_OWNERS)) return;
        ref.current.escape();
        return;
      }
      const solo = soloKeyFor(e);
      if (solo) {
        if (e.defaultPrevented || e.isComposing || typingOrDialog(e.target)) return;
        e.preventDefault();
        ref.current[solo]();
        return;
      }
      const mod = shortcutFor(e);
      if (mod) {
        e.preventDefault();
        ref.current[mod]();
        return;
      }
      const plain = plainKeyFor(e);
      if (!plain || e.defaultPrevented || plainKeyBlocked(e.target, e.key)) return;
      e.preventDefault();
      ref.current[plain]();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
