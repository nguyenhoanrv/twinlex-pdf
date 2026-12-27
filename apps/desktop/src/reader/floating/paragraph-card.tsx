import { zodResolver } from "@hookform/resolvers/zod";
import { ArrowLeft, CircleAlert, Copy, MessageSquare, Pencil, Sparkles, StickyNote, Trash2 } from "lucide-react";
import { type MouseEvent, type ReactNode, useId, useRef } from "react";
import { Controller, useForm } from "react-hook-form";
import { z } from "zod";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Field, FieldError, FieldLabel } from "@/components/ui/field";
import { Textarea } from "@/components/ui/textarea";
import { keyHint } from "@/lib/platform";
import { cn } from "@/lib/utils";
import { MAX_NOTE } from "../../state/notes";
import { toasts } from "../../state/toasts";
import type { HighlightColor } from "../../translate/sidecar";
import { SafeMarkdown } from "../safe-markdown";
import type { PickedQuote } from "../use-reading";
import type { AnchorRect } from "./anchor";
import { FloatingCard } from "./floating";
import { HIGHLIGHT_META, meaningOf } from "./highlight-colors";
import type { Gate } from "./selection-bar";

export interface ParagraphCardActions {
  color(color: HighlightColor): void;
  unmark(): void;
  note(): void;
  saveNote(note: string): Promise<string | null>;
  back(): void;
  explain(picked: PickedQuote | null): void;
  ask(picked: PickedQuote | null): void;
}

export interface ParagraphCardProps {
  anchor: AnchorRect;
  page: number;
  mode: "view" | "note" | "explain";
  /** The translation as it is now (with an edit that is not rebuilt yet) and the original. */
  translation: string;
  original: string;
  terms: readonly { source: string; target: string }[];
  /** The highlight the card works on; null when the paragraph is not marked. */
  highlight: { color: HighlightColor; note?: string } | null;
  /** Reason marking or noting is unavailable; null when it works. */
  highlightBlocked: string | null;
  /** Says the paragraph was edited by hand; null when it was not. */
  edited: string | null;
  /** The core refused the hand edit: why, what was typed, and why it cannot be changed right now (null when it can). */
  rejected: { reason: string; attempt: string | null; blocked: string | null; onFix(): void; onDiscard(): void } | null;
  /** Edit the paragraph's translation; absent when there is nowhere to keep edits. */
  edit?: Gate & { onEdit(): void };
  actions: ParagraphCardActions;
  /** The explanation, in mode `explain`. */
  explanation?: ReactNode;
  /** H, N, E pressed with the focus inside the card; true when it was one of them. */
  onKey(e: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "isComposing">): boolean;
  onClose(): void;
}

const noteSchema = z.object({ note: z.string().max(MAX_NOTE, `Ghi chú dài tối đa ${MAX_NOTE} ký tự`) });

/** Writing the note inside the card. Cmd+Enter saves. */
function NoteForm({ initial, onSave, onCancel }: { initial: string; onSave(note: string): Promise<string | null>; onCancel(): void }) {
  const textId = useId();
  const { control, handleSubmit, setError, clearErrors, formState } = useForm({
    resolver: zodResolver(noteSchema),
    defaultValues: { note: initial },
  });
  const save = handleSubmit(async (v) => {
    const reason = await onSave(v.note);
    if (reason) setError("root", { message: reason });
  });
  return (
    <form
      className="flex flex-col gap-2"
      onSubmit={save}
      onKeyDown={(e) => {
        if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          void save();
        }
      }}
    >
      <Controller
        name="note"
        control={control}
        render={({ field, fieldState }) => (
          <Field data-invalid={fieldState.invalid || !!formState.errors.root}>
            <FieldLabel htmlFor={textId}>Ghi chú của bạn</FieldLabel>
            <Textarea
              id={textId}
              autoFocus
              rows={4}
              aria-invalid={fieldState.invalid}
              {...field}
              onChange={(e) => {
                field.onChange(e);
                clearErrors("root");
              }}
            />
            <FieldError errors={[fieldState.error, formState.errors.root]} />
          </Field>
        )}
      />
      <div className="flex items-center justify-end gap-2">
        <span className="mr-auto text-xs text-muted-foreground">{keyHint(["⌘", "Enter"])} để lưu</span>
        <Button type="button" variant="outline" size="sm" onClick={onCancel}>
          Hủy
        </Button>
        <Button type="submit" size="sm" disabled={formState.isSubmitting}>
          Lưu ghi chú
        </Button>
      </div>
    </form>
  );
}

/** The words selected inside the card, if the selection lies in the translation or in the original. */
function pickedIn(root: HTMLElement | null): PickedQuote | null {
  const sel = window.getSelection();
  const text = sel?.toString().trim() ?? "";
  if (!root || !sel || text.length < 2) return null;
  const node = sel.anchorNode instanceof Element ? sel.anchorNode : sel.anchorNode?.parentElement;
  const quote = node?.closest<HTMLElement>("[data-quote]");
  const side = quote?.dataset.quote;
  return quote && root.contains(quote) && (side === "src" || side === "dst") ? { text, side } : null;
}

// a button must not clear the selection made inside the card before it reads it
const keepSelection = (e: MouseEvent) => e.preventDefault();

/**
 * The card of a clicked paragraph: translation, the note, glossary terms and original, with the highlight colours and Note, Explain,
 * Ask, Edit translation. Note and Explain open inside the card. While it only shows the paragraph a click outside closes it.
 */
export function ParagraphCard({
  anchor,
  page,
  mode,
  translation,
  original,
  terms,
  highlight,
  highlightBlocked,
  edited,
  rejected,
  edit,
  actions,
  explanation,
  onKey,
  onClose,
}: ParagraphCardProps) {
  const body = useRef<HTMLDivElement>(null);
  const copy = () =>
    void navigator.clipboard.writeText(translation).then(
      () => toasts.show("Đã sao chép bản dịch của đoạn"),
      () => toasts.error(`Không sao chép được. Hãy bôi chọn rồi bấm ${keyHint(["⌘", "C"])}.`),
    );

  return (
    <FloatingCard
      anchor={anchor}
      label={`Đoạn văn trang ${page}`}
      title={`Trang ${page}`}
      layoutKey={mode}
      onClose={onClose}
      closeOnOutside={mode === "view"}
      estimatedHeight={420}
      className="w-[min(560px,calc(100vw-16px))]"
      onKeyDown={(e) => {
        const typing = (e.target as Element).closest("input, textarea");
        if (mode === "view" && !typing && onKey(e.nativeEvent)) e.preventDefault();
      }}
    >
      <div ref={body} className="flex shrink-0 flex-col gap-3">
        {mode === "note" && <NoteForm initial={highlight?.note ?? ""} onSave={actions.saveNote} onCancel={actions.back} />}
        {mode === "explain" && (
          <>
            {explanation}
            <Button variant="ghost" size="sm" className="self-start" onClick={actions.back}>
              <ArrowLeft />
              Về đoạn văn
            </Button>
          </>
        )}
        {mode === "view" && (
          <>
            {rejected && (
              <Alert variant="destructive">
                <CircleAlert />
                <AlertTitle>Chỗ sửa bị từ chối</AlertTitle>
                <AlertDescription>
                  <p>{rejected.reason}</p>
                  <p className="text-xs text-muted-foreground">Trang đang hiện bản máy dịch.</p>
                  {rejected.attempt !== null && (
                    <p className="text-xs break-words whitespace-pre-wrap text-foreground">Bản bạn đã sửa: {rejected.attempt}</p>
                  )}
                  <div className="mt-2 flex gap-2">
                    <Button size="sm" onClick={rejected.onFix} disabled={rejected.blocked !== null} title={rejected.blocked ?? undefined}>
                      Sửa lại
                    </Button>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={rejected.onDiscard}
                      disabled={rejected.blocked !== null}
                      title={rejected.blocked ?? undefined}
                    >
                      Bỏ chỗ sửa
                    </Button>
                  </div>
                </AlertDescription>
              </Alert>
            )}
            <p data-quote="dst" className="font-serif text-[1.1rem] leading-relaxed break-words select-text">
              {translation}
            </p>
            {edited && <p className="text-xs text-muted-foreground">{edited}</p>}
            {highlight?.note && (
              <div data-testid="note-view" className="rounded-md bg-muted px-3 py-2 text-sm">
                <SafeMarkdown text={highlight.note} />
              </div>
            )}
            {terms.length > 0 && (
              <ul aria-label="Thuật ngữ trong đoạn" className="flex flex-wrap gap-x-5 gap-y-1 text-sm">
                {terms.map((t) => (
                  <li key={t.source} className="flex gap-1.5">
                    <b className="font-semibold">{t.target}</b>
                    <span className="text-muted-foreground">{t.source}</span>
                  </li>
                ))}
              </ul>
            )}
            <p
              data-quote="src"
              className="border-t pt-3 font-serif text-[0.95rem] leading-relaxed break-words text-muted-foreground italic select-text"
            >
              {original}
            </p>
          </>
        )}
      </div>
      {mode !== "explain" && (
        <div className="sticky -bottom-2.5 -mb-2.5 flex flex-col gap-1.5 border-t bg-popover py-2">
          <div role="group" aria-label="Highlight theo màu" className="flex items-center gap-1">
            {HIGHLIGHT_META.map(({ color, name, meaning, swatch }) => (
              <Button
                key={color}
                variant="ghost"
                size="icon-sm"
                aria-pressed={highlight?.color === color}
                disabled={highlightBlocked !== null}
                aria-label={`Highlight ${name}: ${meaning}`}
                title={highlightBlocked ?? meaning}
                onClick={() => actions.color(color)}
              >
                <span
                  aria-hidden
                  className={cn(
                    "size-4 rounded-full ring-1 ring-foreground/20",
                    swatch,
                    highlight?.color === color && "ring-2 ring-foreground/70",
                  )}
                />
              </Button>
            ))}
            <span className="min-w-0 flex-1 truncate text-xs text-muted-foreground">{highlight ? meaningOf(highlight.color) : ""}</span>
            {highlight && (
              <Button variant="ghost" size="icon-sm" onClick={actions.unmark} aria-label="Bỏ đánh dấu" title="Bỏ đánh dấu">
                <Trash2 />
              </Button>
            )}
            <Button variant="ghost" size="icon-sm" onClick={copy} aria-label="Chép bản dịch" title="Chép bản dịch">
              <Copy />
            </Button>
          </div>
          {mode === "view" && (
            <div role="group" aria-label="Thao tác với đoạn văn" className="flex flex-wrap gap-1">
              <Button
                variant="ghost"
                size="sm"
                onClick={actions.note}
                disabled={highlightBlocked !== null}
                title={highlightBlocked ?? "Ghi chú (N)"}
              >
                <StickyNote />
                {highlight?.note ? "Sửa ghi chú" : "Ghi chú"}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onMouseDown={keepSelection}
                onClick={() => actions.explain(pickedIn(body.current))}
                title="Giải thích đoạn này, hoặc phần chữ đang bôi trong thẻ (E)"
              >
                <Sparkles />
                Giải thích
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onMouseDown={keepSelection}
                onClick={() => actions.ask(pickedIn(body.current))}
                title="Hỏi AI về đoạn này, hoặc phần chữ đang bôi trong thẻ"
              >
                <MessageSquare />
                Hỏi AI
              </Button>
              {edit && (
                <Button variant="ghost" size="sm" onClick={edit.onEdit} disabled={edit.blocked !== null} title={edit.blocked ?? undefined}>
                  <Pencil />
                  Sửa bản dịch
                </Button>
              )}
            </div>
          )}
        </div>
      )}
    </FloatingCard>
  );
}
