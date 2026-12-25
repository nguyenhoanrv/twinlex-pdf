// Connects the reader (highlight layer, selection, paragraph clicks) to app state: the paragraph map, 4-colour highlights, the
// floating bar on a selection (a click on a paragraph selects the whole paragraph), the Note and Explain cards, the H/N/E keys after a selection, re-anchoring
// highlights after a re-translation or rebuild, the "Sửa bản dịch" (edit translation) button and the marks on edited paragraphs.
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { keyHint } from "@/lib/platform";
import type { OverlayMode, PaneSelection, ParagraphMark } from "../pdf/overlay";
import type { ParagraphMap } from "../pdf/parmap";
import type { Reader } from "../pdf/reader";
import { ESC_OWNERS, plainKeyBlocked } from "../shell/shortcuts";
import type { Controller } from "../state/controller";
import { type OverrideEntry, pendingChanges, refused, rejectedOverrides } from "../state/edits";
import { highlightsFromSelection, rebindHighlights } from "../state/notes";
import type { ListSnapshot } from "../state/sidecar-list";
import { toasts } from "../state/toasts";
import { newRequestId } from "../translate/assist";
import type { Highlight, HighlightColor } from "../translate/sidecar";
import { type AnchorRect, centerAnchor, highlightRect, pointAnchor } from "./floating/anchor";
import type { ExplainTarget } from "./floating/explain-card";
import { meaningOf } from "./floating/highlight-colors";
import type { ChatThread } from "./sidebar/chat-runtime";
import { useReaderSnapshot } from "./use-reader";

export { ESC_OWNERS };

export interface ExplainOpen {
  /** Card key: a new card gets a new key, React unmounts the old card, so the old request is cancelled. */
  key: string;
  target: ExplainTarget;
  /** Where to save as a note: create a highlight for the selection, or attach to an existing highlight. */
  saveTo: { kind: "selection"; selection: PaneSelection } | { kind: "highlight"; id: string };
}

/** The open Note card: for a selection (creates a highlight with a note) or for an existing highlight. */
export type NoteOpen = { anchor: AnchorRect } & (
  | { kind: "selection"; selection: PaneSelection; color: HighlightColor }
  | { kind: "highlight"; id: string }
);

/** Tag of the document open in the right pane (path and translation date), to know whether the right pane already shows the new translation. */
export const translationTag = (mono: string | null | undefined, date: string | undefined): string | null =>
  mono ? `${mono}#${date ?? ""}` : null;

/** Reason "Sửa bản dịch" (edit translation) is disabled when the selection touches several paragraphs. */
export const MULTI_PARAGRAPH = "Vùng chọn vắt qua nhiều đoạn; chọn trong một đoạn để sửa bản dịch.";

const none = () => () => undefined;
const NO_OVERRIDES: ListSnapshot<OverrideEntry> = { status: "loading", items: [], error: null };
const NO_TERMS = { status: "loading" as const, items: [], error: null };

/** The selection touches more than one paragraph: each selected line (one rectangle) belongs to the paragraph overlapping it most. */
export function spansParagraphs(map: ParagraphMap, sel: PaneSelection): boolean {
  if (!sel.side) return false;
  const ids = new Set<string>();
  for (const part of sel.parts) {
    for (const rect of part.rects) {
      const p = map.fromSelection(sel.side, [{ page: part.page, rects: [rect], rotation: part.rotation }]);
      if (p) ids.add(p.id);
      if (ids.size > 1) return true;
    }
  }
  return false;
}

/** Single-letter keys after a selection: H highlights with the most recent colour, N adds a note, E explains. */
export function selectionKeyFor(
  e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "isComposing">,
): "highlight" | "note" | "explain" | null {
  if (e.isComposing || e.key === "Process" || e.metaKey || e.ctrlKey || e.altKey) return null;
  const k = e.key.toLowerCase();
  return k === "h" ? "highlight" : k === "n" ? "note" : k === "e" ? "explain" : null;
}

/** `chat` is the chat thread of the open document (null while none is mounted): "Hỏi tiếp" on the Explain card seeds it. */
export function useReading(reader: Reader | null, controller: Controller, chat: ChatThread | null = null) {
  const { state, notes, dispatch, overrides, userGlossary, baseline } = controller;
  const { translation, parmap } = state;
  const [selection, setSelection] = useState<PaneSelection | null>(null);
  const [explain, setExplain] = useState<ExplainOpen | null>(null);
  /** Id of the paragraph open in the edit dialog. */
  const [editing, setEditing] = useState<string | null>(null);
  const [composing, setComposing] = useState<NoteOpen | null>(null);
  /** Most recently used highlight colour (H key). */
  const [lastColor, setLastColor] = useState<HighlightColor>("yellow");
  const snap = useReaderSnapshot(reader);
  const outDir = translation?.result.out_dir ?? null;

  const mode: OverlayMode = translation ? "split" : "off";

  useEffect(() => reader?.overlay.setMode(mode), [reader, mode]);

  const map = parmap.outDir === outDir ? parmap.map : null;
  useEffect(() => reader?.overlay.setMap(map), [reader, map]);

  // Highlights of the open document → highlight layer (a colour change is a new list, redrawn immediately).
  const notesSnap = useSyncExternalStore(notes?.subscribe ?? none, notes?.getSnapshot ?? (() => null));
  const highlights = notesSnap?.items;
  useEffect(() => reader?.overlay.setHighlights(highlights ?? []), [reader, highlights]);

  // Selection → floating bar (a click on a paragraph arrives as a selection of the whole paragraph); click a highlight → Note card;
  // scroll → hide the bar.
  useEffect(() => {
    if (!reader) return;
    const offSelect = reader.overlay.onSelect(setSelection);
    const offClick = reader.overlay.onParagraphClick((c) => {
      if (c?.highlightId) setComposing({ kind: "highlight", id: c.highlightId, anchor: pointAnchor(c.x, c.y) });
    });
    const offDismiss = reader.overlay.onDismiss(() => setSelection(null));
    return () => {
      offSelect();
      offClick();
      offDismiss();
    };
  }, [reader]);

  // Edits of the open translation: marks on paragraphs, number of changes not yet rebuilt, rejection reasons.
  const overridesSnap = useSyncExternalStore(overrides?.subscribe ?? none, overrides?.getSnapshot ?? (() => NO_OVERRIDES));
  const termsSnap = useSyncExternalStore(userGlossary?.subscribe ?? none, userGlossary?.getSnapshot ?? (() => NO_TERMS));
  const rejected = useMemo(
    () => rejectedOverrides(translation?.result.override_rejected, overridesSnap.items),
    [translation, overridesSnap.items],
  );
  const pending = useMemo(
    () => pendingChanges(map, overridesSnap.items, termsSnap.items, baseline),
    [map, overridesSnap.items, termsSnap.items, baseline],
  );
  const marks = useMemo(() => {
    const out = new Map<string, ParagraphMark>();
    if (!map) return out;
    const waiting = new Set(pending.edited);
    for (const o of overridesSnap.items) {
      const p = map.byId(o.id) ?? map.bySourceKey.get(o.source_key)?.[0];
      if (!p) continue;
      // an edit already in the PDF (rebuilt) has no mark; only edits not yet rebuilt get the dashed underline
      if (rejected.has(o.id) || refused(p, o)) out.set(p.id, "rejected");
      else if (waiting.has(o.id)) out.set(p.id, "edited");
    }
    // a paragraph whose edit was just dropped while the PDF still has the edited text: also waiting for a rebuild
    for (const id of pending.restored) if (!out.has(id) && map.byId(id)) out.set(id, "edited");
    return out;
  }, [map, overridesSnap.items, rejected, pending]);
  useEffect(() => reader?.overlay.setMarks(marks), [reader, marks]);

  // New text of paragraphs not rebuilt yet, over the old text on the page. Edits are keyed by source text, so repeated paragraphs change together.
  const previews = useMemo(() => {
    const out = new Map<string, string>();
    if (!map) return out;
    const texts = new Map<string, string>();
    const edited = new Set(pending.edited);
    for (const o of overridesSnap.items) if (edited.has(o.id) && !rejected.has(o.id)) texts.set(o.source_key, o.translation);
    for (const id of pending.restored) {
      const key = map.byId(id)?.source_key;
      const machine = key ? baseline?.memory?.[key] : undefined;
      if (key && machine) texts.set(key, machine);
    }
    if (!texts.size) return out;
    for (const [key, text] of texts)
      for (const p of map.bySourceKey.get(key) ?? []) if (text.trim() !== p.dst_raw.trim()) out.set(p.id, text);
    return out;
  }, [map, overridesSnap.items, rejected, pending, baseline]);
  useEffect(() => reader?.overlay.setPreviews(previews), [reader, previews]);

  // Esc: hide the floating bar and turn off cross-highlighting. The Explain and Note cards close themselves on Esc (see floating.tsx).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const t = e.target as HTMLElement | null;
      if (t?.closest(ESC_OWNERS)) return;
      setSelection(null);
      reader?.overlay.clearActive();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [reader]);

  // Document changed (or translation closed): close the card (cancels the request) and hide the floating bar.
  useEffect(() => {
    setExplain(null);
    setSelection(null);
    setEditing(null);
    setComposing(null);
  }, [outDir]);

  // Re-anchor highlights after a re-translation: once a new map replaces the old one for the same folder, notes are loaded, and
  // the right pane has opened the new translation (page text is read from the new PDF).
  const rebound = useRef<object | null>(null);
  const tag = translationTag(translation?.mono, translation?.date);
  useEffect(() => {
    const { previous } = parmap;
    if (!reader || !notes || !map || !previous || notesSnap?.status !== "ready" || rebound.current === map) return;
    if (mode === "split" && reader.rightTag !== tag) return; // the right pane has not finished loading the new translation
    rebound.current = map;
    const before = notes.items;
    void rebindHighlights(before, map, (side, page) => reader.overlay.pageText(side, page), previous).then((r) => {
      // the user may have added/removed highlights while re-anchoring: replace only if the list is unchanged
      if (r.changed && notes.items === before) notes.replaceAll(r.highlights);
    });
  }, [reader, notes, map, parmap, notesSnap?.status, mode, tag, snap.docs]);

  const dismissSelection = useCallback(() => {
    window.getSelection()?.removeAllRanges();
    setSelection(null);
  }, []);

  /** Creates highlights for the selection (one per page, same colour); `note` goes on the main part. Returns the saved highlights. */
  const createHighlights = useCallback(
    async (sel: PaneSelection, color: HighlightColor, note?: string): Promise<Highlight[]> => {
      if (!reader || !notes || !sel.side) return [];
      const side = sel.side;
      const list = await highlightsFromSelection(
        side,
        sel.parts,
        reader.overlay.getMap(),
        (s, p) => reader.overlay.pageText(s, p),
        color,
        note,
      );
      const out: Highlight[] = [];
      for (const draft of list) {
        const h = notes.add(draft);
        if (!h) return [];
        // the same spot already has a highlight of another colour: highlighting again with the new colour changes its colour
        if (h.color !== color) notes.setColor(h.id, color);
        out.push({ ...h, color });
      }
      return out;
    },
    [reader, notes],
  );

  /** Opens the paragraph editor (from "Sửa bản dịch" on the page or from the rejected-paragraph card). */
  const openEditor = useCallback(
    (id: string) => {
      setSelection(null);
      if (map?.byId(id)) setEditing(id);
    },
    [map],
  );

  /** Opens the Note card of a highlight (from the page, a toast, or the Notes tab); anchors to the highlight if it is shown on the page. */
  const openHighlight = useCallback((id: string, anchor?: AnchorRect) => {
    setSelection(null);
    setComposing({ kind: "highlight", id, anchor: highlightRect(id) ?? anchor ?? centerAnchor() });
  }, []);

  const highlightBlocked = !selection?.side
    ? "Highlight dùng ở chế độ hai khung (bản gốc và bản dịch)."
    : !notes
      ? "Chưa có bản dịch."
      : notesSnap?.status === "broken"
        ? (notesSnap.error ?? "Không đọc được notes.json.")
        : null;

  const openChatWith = (context: { quote: string; paragraphId?: string; side?: "src" | "dst" }) => dispatch({ type: "open_chat", context });

  const toolbar = {
    highlight: (color: HighlightColor = lastColor) => {
      if (!selection || highlightBlocked) return;
      const sel = selection;
      dismissSelection();
      setLastColor(color);
      void createHighlights(sel, color).then((list) => {
        const main = list[0];
        if (!main) return;
        toasts.show("Đã highlight", {
          scope: outDir,
          description: meaningOf(color),
          action: { label: "Thêm ghi chú", onClick: () => openHighlight(main.id, sel.anchor) },
        });
      });
    },
    note: () => {
      if (!selection || highlightBlocked) return;
      const sel = selection;
      dismissSelection();
      setComposing({ kind: "selection", selection: sel, color: lastColor, anchor: sel.anchor });
    },
    ask: () => {
      if (!selection) return;
      openChatWith({ quote: selection.text, paragraphId: selection.paragraph?.id, side: selection.side ?? undefined });
      dismissSelection();
    },
    explain: () => {
      if (!selection) return;
      const { text, side, paragraph, anchor } = selection;
      setExplain({ key: newRequestId(), target: { text, side, paragraph, anchor }, saveTo: { kind: "selection", selection } });
      setSelection(null);
    },
    edit: () => {
      const id = selection?.paragraph?.id;
      if (!id) return;
      dismissSelection();
      openEditor(id);
    },
  };

  // H, N, E keys while the selection bar is shown; same blocking rules as the app's single-letter shortcuts (input fields, open dialogs…).
  const keyActions = useRef(toolbar);
  keyActions.current = toolbar;
  const selectionOpen = !!(selection && outDir);
  useEffect(() => {
    if (!selectionOpen) return;
    const onKey = (e: KeyboardEvent) => {
      const action = selectionKeyFor(e);
      if (!action || e.defaultPrevented || plainKeyBlocked(e.target, e.key)) return;
      e.preventDefault();
      keyActions.current[action]();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [selectionOpen]);

  // Highlight of the open Note card; if it is deleted elsewhere (Notes tab) the card closes.
  const composingHighlight = composing?.kind === "highlight" ? (notesSnap?.items.find((h) => h.id === composing.id) ?? null) : null;
  useEffect(() => {
    if (composing?.kind === "highlight" && notesSnap?.status === "ready" && !composingHighlight) setComposing(null);
  }, [composing, composingHighlight, notesSnap?.status]);

  /** Saves the Note card; returns the reason if it could not be saved. */
  const saveComposed = async (note: string, color: HighlightColor): Promise<string | null> => {
    if (!composing || !notes) return "Chưa có bản dịch.";
    if (composing.kind === "selection") {
      setLastColor(color);
      return (await createHighlights(composing.selection, color, note.trim() || undefined)).length
        ? null
        : "Không lưu được highlight cho phần đã chọn.";
    }
    if (!notes.items.some((h) => h.id === composing.id)) return "Highlight này đã bị xóa.";
    notes.setNote(composing.id, note);
    return null;
  };

  /** Note card actions on the open highlight. */
  const highlightActions = (h: Highlight) => ({
    color: (color: HighlightColor) => {
      if (notes?.setColor(h.id, color)) setLastColor(color);
    },
    copy: () =>
      void navigator.clipboard.writeText(h.text).then(
        () => toasts.show("Đã sao chép đoạn highlight"),
        () => toasts.error(`Không sao chép được. Hãy bôi chọn rồi bấm ${keyHint(["⌘", "C"])}.`),
      ),
    explain: () => {
      const anchor = highlightRect(h.id) ?? composing?.anchor ?? centerAnchor();
      setComposing(null);
      setExplain({
        key: newRequestId(),
        target: { text: h.text, side: h.side, paragraph: map?.byId(h.paragraph_id) ?? null, anchor },
        saveTo: { kind: "highlight", id: h.id },
      });
    },
    ask: () => {
      setComposing(null);
      openChatWith({ quote: h.text, paragraphId: h.paragraph_id || undefined, side: h.side });
    },
    edit:
      h.side === "dst" && mode === "split" && map?.byId(h.paragraph_id) && overrides
        ? () => {
            setComposing(null);
            openEditor(h.paragraph_id);
          }
        : null,
    openNotes: () => {
      setComposing(null);
      dispatch({ type: "set_sidebar", open: true, tab: "notes" });
    },
    remove: () => {
      if (!notes) return;
      const store = notes;
      const index = store.items.findIndex((x) => x.id === h.id);
      store.remove(h.id);
      setComposing(null);
      toasts.show("Đã bỏ highlight", { scope: outDir, undo: () => store.reinstate(h, index) });
    },
  });

  /**
   * Saves the explanation as a note: highlights the selection (most recent colour) or attaches to an existing highlight; then a
   * toast with "Xem" (view).
   */
  const saveExplain = async (open: ExplainOpen, explanation: string): Promise<boolean> => {
    if (!notes) return false;
    let ok: boolean;
    if (open.saveTo.kind === "selection") ok = (await createHighlights(open.saveTo.selection, lastColor, explanation)).length > 0;
    else {
      const id = open.saveTo.id;
      const h = notes.items.find((x) => x.id === id);
      ok = !!h;
      if (h) notes.setNote(id, h.note ? `${h.note}\n\n${explanation}` : explanation);
    }
    if (ok)
      toasts.show("Đã lưu giải thích thành ghi chú", {
        scope: outDir,
        action: { label: "Xem", onClick: () => dispatch({ type: "set_sidebar", open: true, tab: "notes" }) },
      });
    return ok;
  };

  const followUp = (open: ExplainOpen, explanation: string) => {
    const { target } = open;
    const context = { quote: target.text, paragraphId: target.paragraph?.id, side: target.side ?? undefined };
    chat?.seedFromExplain(context, explanation);
    openChatWith(context);
    setExplain(null);
  };

  // The assistant process died for good: a streaming chat answer (`ChatRuntimeHost`) and the Explain card report an error instead of waiting forever.
  const assistDown = state.assist?.status === "failed" ? `Trợ lý đã dừng${state.assist.message ? `: ${state.assist.message}` : "."}` : null;

  const editParagraph = editing ? (map?.byId(editing) ?? null) : null;
  /** "Sửa bản dịch" on the selection bar: only on the translated side in two-pane mode, when there is a map and a place to store edits. */
  const selectionEditable = !!(selection && selection.side === "dst" && mode === "split" && map && overrides);
  const selectionEditBlocked = !selectionEditable
    ? null
    : !selection!.paragraph || !map!.byId(selection!.paragraph.id)
      ? "Vùng chọn không nằm trong đoạn nào của bản dịch."
      : spansParagraphs(map!, selection!)
        ? MULTI_PARAGRAPH
        : null;

  return {
    selection,
    highlightBlocked,
    lastColor,
    toolbar,
    explain,
    closeExplain: () => setExplain(null),
    saveExplain,
    followUp,
    assistDown,
    outDir,
    map,
    selectionEditable,
    selectionEditBlocked,
    composing,
    composingHighlight,
    highlightActions,
    openHighlight,
    saveComposed,
    closeComposer: () => setComposing(null),
    openEditor,
    editParagraph,
    closeEditor: () => setEditing(null),
    pending,
    rejected,
    overrides: overridesSnap,
  };
}
