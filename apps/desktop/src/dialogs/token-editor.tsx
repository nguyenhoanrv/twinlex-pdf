import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { Annotation, Compartment, EditorState, StateField, Transaction } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, keymap, WidgetType } from "@codemirror/view";
import { cn } from "cn";
import { type Ref, useEffect, useImperativeHandle, useRef } from "react";
import { tokenRanges } from "../state/edits";

/** Short chip label for a placeholder/tag; the raw text is always in `title`. */
export function tokenLabel(token: string): string {
  const formula = /^\{v?(\p{Nd}+)\}$/u.exec(token);
  if (formula) return `ƒ${formula[1]}`;
  if (token === "<b>") return "B";
  if (token === "</b>") return "/B";
  const style = /^<style\b[^>]*?(\p{Nd}+)[^>]*>$/u.exec(token);
  if (style) return `kiểu ${style[1]}`;
  if (/^<\/style\s*>$/.test(token)) return "/kiểu";
  const flat = token.replace(/\s+/g, " ");
  return flat.length > 18 ? `${flat.slice(0, 17)}…` : flat;
}

class ChipWidget extends WidgetType {
  constructor(readonly token: string) {
    super();
  }
  eq(other: ChipWidget) {
    return other.token === this.token;
  }
  // Let the editor handle the mouse on chips (place the cursor before or after the chip); do not ignore the event.
  ignoreEvent() {
    return false;
  }
  toDOM() {
    const el = document.createElement("span");
    el.className =
      "cm-token mx-0.5 inline-block rounded bg-muted px-1 align-baseline font-mono text-[0.8em] leading-snug text-muted-foreground select-none";
    el.textContent = tokenLabel(this.token);
    el.title = `${this.token} (giữ nguyên)`;
    el.dataset.token = this.token;
    return el;
  }
}

const bold = Decoration.mark({ class: "font-bold" });

/** Chips for every placeholder/tag (atomic: the cursor jumps over it, Backspace deletes the whole chip) and bold text between `<b>` and `</b>`. */
function build(text: string, known: ReadonlySet<string> | null): { chips: DecorationSet; all: DecorationSet } {
  // With `known`, only tags in that set become chips; other text matching the regex (the user types `<` and later `>`) is shown verbatim
  // so it can be seen and fixed, instead of being wrapped into a chip that swallows text.
  const ranges = tokenRanges(text).filter((r) => !known || known.has(r.text));
  const widgets = ranges.map((r) => Decoration.replace({ widget: new ChipWidget(r.text) }).range(r.from, r.to));
  const marks = [];
  const open: number[] = []; // nested `<b>` are paired with a stack; a stray `</b>` or an unclosed `<b>` is not bold
  for (const r of ranges) {
    if (r.text === "<b>") open.push(r.to);
    else if (r.text === "</b>") {
      const from = open.pop();
      if (from !== undefined && r.from > from) marks.push(bold.range(from, r.from));
    }
  }
  return { chips: Decoration.set(widgets, true), all: Decoration.set([...widgets, ...marks], true) };
}

// A StateField rather than a plugin: a tag can span several lines (`<` … `>` on two lines), and only decorations from
// state may replace line breaks. Only chips are atomic; the cursor can still move into bold ranges.
const tokens = (known: ReadonlySet<string> | null) =>
  StateField.define<{ chips: DecorationSet; all: DecorationSet }>({
    create: (state) => build(state.doc.toString(), known),
    update: (value, tr) => (tr.docChanged ? build(tr.state.doc.toString(), known) : value),
    provide: (f) => [EditorView.decorations.from(f, (v) => v.all), EditorView.atomicRanges.of((view) => view.state.field(f).chips)],
  });

const theme = EditorView.theme({
  "&": { fontSize: "inherit" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "inherit", lineHeight: "1.6", maxHeight: "18rem", overflow: "auto" },
  ".cm-content": { padding: "0", minHeight: "2.5rem", caretColor: "var(--foreground)", overflowWrap: "anywhere" },
  ".cm-line": { padding: "0" },
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--foreground)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground, .cm-selectionBackground": {
    background: "color-mix(in oklab, var(--primary) 25%, transparent)",
  },
});

/** Marker for `EditorView.updateListener`: changes caused by an external `value` are not reported back to `onChange`. */
const External = Annotation.define<boolean>();

export interface TokenEditorHandle {
  /** Replace the selection with `text`, put the cursor right after it and take focus. */
  insert(text: string): void;
  focus(): void;
}

interface Props {
  value: string;
  onChange(next: string): void;
  /** `id` of the element that names the box (the box is `contenteditable`, with no `<label for>`). */
  labelledBy?: string;
  invalid?: boolean;
  autoFocus?: boolean;
  /** Valid tags (exact text). When given, only these become chips; otherwise every match of the tag rule becomes a chip. */
  known?: readonly string[];
  className?: string;
  ref?: Ref<TokenEditorHandle>;
}

/**
 * Text edit box with placeholders and tags (`{v1}`, `<b>`, `<style id='2'>`…): shows them as atomic chips, keeps the raw string as the value.
 * Cmd+Enter and Esc are not captured: they bubble up to the dialog (save, close).
 */
export function TokenEditor({ value, onChange, labelledBy, invalid, autoFocus, known, className, ref }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  const attrs = useRef(new Compartment());
  const tokenExt = useRef(new Compartment());
  const knownKey = known ? JSON.stringify(known) : null;

  const contentAttributes = (): Record<string, string> => ({
    role: "textbox",
    "aria-multiline": "true",
    spellcheck: "false",
    ...(labelledBy ? { "aria-labelledby": labelledBy } : {}),
    ...(invalid ? { "aria-invalid": "true" } : {}),
  });

  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: created only once; the value and props are synced afterwards in the two effects below
  useEffect(() => {
    const v = new EditorView({
      parent: host.current ?? undefined,
      state: EditorState.create({
        doc: value,
        extensions: [
          history(),
          // By default Mod-Enter inserts a blank line and Escape collapses the selection (swallowing the key): both must bubble up to the dialog.
          keymap.of([...defaultKeymap.filter((k) => k.key !== "Mod-Enter" && k.key !== "Escape"), ...historyKeymap]),
          EditorView.lineWrapping,
          tokenExt.current.of(tokens(known ? new Set(known) : null)),
          theme,
          attrs.current.of(EditorView.contentAttributes.of(contentAttributes())),
          EditorView.updateListener.of((u) => {
            if (u.docChanged && !u.transactions.some((t) => t.annotation(External))) onChangeRef.current(u.state.doc.toString());
          }),
        ],
      }),
    });
    view.current = v;
    if (autoFocus) v.focus();
    return () => {
      v.destroy();
      view.current = null;
    };
  }, []);

  useEffect(() => {
    const v = view.current;
    if (v && v.state.doc.toString() !== value)
      v.dispatch({
        changes: { from: 0, to: v.state.doc.length, insert: value },
        annotations: [External.of(true), Transaction.addToHistory.of(false)],
      });
  }, [value]);

  // When the set of valid tags changes (another paragraph), rebuild the decorations.
  // biome-ignore lint/correctness/useExhaustiveDependencies: knownKey stands for the content of `known`, whose identity changes on every render
  useEffect(() => {
    view.current?.dispatch({ effects: tokenExt.current.reconfigure(tokens(known ? new Set(known) : null)) });
  }, [knownKey]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: contentAttributes only reads labelledBy and invalid
  useEffect(() => {
    view.current?.dispatch({ effects: attrs.current.reconfigure(EditorView.contentAttributes.of(contentAttributes())) });
  }, [labelledBy, invalid]);

  useImperativeHandle(ref, () => ({
    insert(text) {
      const v = view.current;
      if (!v) return;
      const { from, to } = v.state.selection.main;
      v.dispatch({ changes: { from, to, insert: text }, selection: { anchor: from + text.length }, scrollIntoView: true });
      v.focus();
    },
    focus: () => view.current?.focus(),
  }));

  return (
    <div
      ref={host}
      data-slot="token-editor"
      aria-invalid={invalid || undefined}
      className={cn(
        "min-h-16 w-full rounded-lg border border-input px-2.5 py-2 text-base transition-colors focus-within:border-ring focus-within:ring-3 focus-within:ring-ring/50 aria-invalid:border-destructive aria-invalid:ring-3 aria-invalid:ring-destructive/20 md:text-sm dark:bg-input/30 dark:aria-invalid:border-destructive/50 dark:aria-invalid:ring-destructive/40",
        className,
      )}
    />
  );
}
