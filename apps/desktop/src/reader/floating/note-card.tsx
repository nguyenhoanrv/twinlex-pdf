import { zodResolver } from "@hookform/resolvers/zod";
import { Copy, MessageSquare, PanelRight, Pencil, Sparkles, StickyNote, Trash2 } from "lucide-react";
import { useId, useState } from "react";
import { Controller, useForm, useWatch } from "react-hook-form";
import { z } from "zod";
import { Button } from "@/components/ui/button";
import { Field, FieldError, FieldLabel } from "@/components/ui/field";
import { Textarea } from "@/components/ui/textarea";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { keyHint } from "@/lib/platform";
import { cn } from "@/lib/utils";
import { MAX_NOTE } from "../../state/notes";
import type { HighlightColor } from "../../translate/sidecar";
import { SafeMarkdown } from "../safe-markdown";
import type { AnchorRect } from "./anchor";
import { FloatingCard } from "./floating";
import { HIGHLIGHT_META, meaningOf } from "./highlight-colors";
import type { Gate } from "./selection-bar";

/** Actions on an existing highlight (the card opens when a highlight on the page is clicked). */
export interface HighlightTools {
  onCopy(): void;
  onExplain(): void;
  onAsk(): void;
  /** Edit the translation of the paragraph containing the highlight; only for highlights on the translated side. */
  edit?: Gate & { onEdit(): void };
  onOpenNotes(): void;
  onRemove(): void;
}

interface Props {
  anchor: AnchorRect;
  /** The highlighted text, shown briefly at the top of the card. */
  quote: string;
  color: HighlightColor;
  /** The existing note; empty when adding a new one. */
  initial?: string;
  /**
   * Present when the card is open for an existing highlight: colour changes apply immediately, with action buttons and
   * "Bỏ highlight" (remove highlight).
   */
  tools?: HighlightTools;
  /** Changes the colour of an existing highlight (applied immediately on the page and in the Notes tab). */
  onColor?(color: HighlightColor): void;
  /** Saves; returns the reason if saving failed (the card stays open so the text is not lost). */
  onSave(note: string, color: HighlightColor): Promise<string | null> | string | null;
  onClose(): void;
}

const noteSchema = z.object({ note: z.string().max(MAX_NOTE, `Ghi chú dài tối đa ${MAX_NOTE} ký tự`) });

/**
 * Note card: add a note to the current selection (creates a highlight in the chosen colour) or view and edit an existing highlight
 * (colour, note, Copy, Explain, Ask, Edit translation, Open in the Notes tab, Remove highlight). Cmd+Enter saves; Esc and ✕ close
 * without saving; clicking outside does not close it.
 */
export function NoteCard({ anchor, quote, color: initialColor, initial = "", tools, onColor, onSave, onClose }: Props) {
  const [color, setColor] = useState(initialColor);
  const textId = useId();
  const { control, handleSubmit, setError, clearErrors, formState } = useForm({
    resolver: zodResolver(noteSchema),
    defaultValues: { note: initial },
  });
  const note = useWatch({ control, name: "note" });
  const existing = !!tools;
  // An existing highlight that already has a note opens as rendered text (notes are markdown, often AI-written), edited on request;
  // a new highlight or one without a note goes straight to the textarea.
  const [editing, setEditing] = useState(!initial.trim());
  // a new highlight can be saved even with nothing typed (highlight only); an existing one needs a note change (colour applies immediately)
  const canSave = !formState.isSubmitting && (!existing || note.trim() !== initial.trim());

  const save = handleSubmit(async (v) => {
    const reason = await onSave(v.note, color);
    if (reason) setError("root", { message: reason });
    else onClose();
  });

  const pick = (next: HighlightColor) => {
    setColor(next);
    onColor?.(next);
  };

  return (
    <FloatingCard
      anchor={anchor}
      label={existing ? "Highlight" : "Thêm ghi chú"}
      title={
        <>
          <StickyNote className="size-4" />
          {existing ? "Highlight" : "Ghi chú"}
        </>
      }
      onClose={onClose}
      takeFocus
      estimatedHeight={existing ? 360 : 280}
      onKeyDown={(e) => {
        if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          if (canSave) void save();
        }
      }}
    >
      <p className="line-clamp-2 text-xs text-muted-foreground" title={quote}>
        {quote ? `“${quote}”` : "(không có chữ)"}
      </p>
      <div className="flex items-center gap-2">
        <ToggleGroup
          aria-label="Màu highlight"
          size="sm"
          spacing={1}
          value={[color]}
          onValueChange={(v: unknown[]) => {
            const next = v.find((x): x is HighlightColor => HIGHLIGHT_META.some((m) => m.color === x));
            if (next) pick(next);
          }}
        >
          {HIGHLIGHT_META.map((m) => (
            <ToggleGroupItem
              key={m.color}
              value={m.color}
              aria-label={`${m.meaning} (${m.name})`}
              title={m.meaning}
              className="size-7 min-w-7 p-0"
            >
              <span
                aria-hidden
                className={cn("size-4 rounded-full ring-1 ring-foreground/20", m.swatch, m.color === color && "ring-2 ring-foreground/60")}
              />
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
        <span className="text-xs text-muted-foreground">{meaningOf(color)}</span>
      </div>
      {tools && (
        <div role="group" aria-label="Thao tác với đoạn highlight" className="flex flex-wrap gap-1">
          <Button variant="outline" size="xs" onClick={tools.onCopy} title="Sao chép chữ được highlight">
            <Copy />
            Sao chép
          </Button>
          <Button variant="outline" size="xs" onClick={tools.onExplain} title="Giải thích đoạn highlight">
            <Sparkles />
            Giải thích
          </Button>
          <Button variant="outline" size="xs" onClick={tools.onAsk} title="Hỏi AI về đoạn highlight">
            <MessageSquare />
            Hỏi
          </Button>
          {tools.edit && (
            <Button
              variant="outline"
              size="xs"
              onClick={tools.edit.onEdit}
              disabled={tools.edit.blocked !== null}
              title={tools.edit.blocked ?? "Sửa bản dịch của đoạn này"}
            >
              <Pencil />
              Sửa bản dịch
            </Button>
          )}
          <Button variant="outline" size="xs" onClick={tools.onOpenNotes} title="Xem highlight này trong tab Ghi chú">
            <PanelRight />
            Mở trong tab Ghi chú
          </Button>
        </div>
      )}
      <form className="flex flex-col gap-2" onSubmit={save}>
        {editing ? (
          <Controller
            name="note"
            control={control}
            render={({ field, fieldState }) => (
              <Field data-invalid={fieldState.invalid || !!formState.errors.root}>
                <FieldLabel htmlFor={textId} className="text-xs">
                  Nội dung ghi chú
                </FieldLabel>
                <Textarea
                  id={textId}
                  autoFocus
                  rows={3}
                  placeholder="Có thể để trống"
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
        ) : (
          <div className="flex flex-col gap-1">
            <span className="text-xs font-medium">Ghi chú</span>
            <div data-testid="note-view" className="max-h-60 overflow-y-auto rounded-md border bg-muted/30 px-3 py-2 text-sm">
              <SafeMarkdown text={initial} />
            </div>
          </div>
        )}
        <div className="flex flex-wrap items-center gap-2">
          {tools ? (
            <Button type="button" variant="destructive" size="sm" onClick={tools.onRemove}>
              <Trash2 />
              Bỏ highlight
            </Button>
          ) : (
            <span className="text-xs text-muted-foreground">{keyHint(["⌘", "Enter"])} để lưu</span>
          )}
          <span className="flex-1" />
          <Button type="button" variant="outline" size="sm" onClick={onClose}>
            {editing ? "Hủy" : "Đóng"}
          </Button>
          {editing ? (
            <Button type="submit" size="sm" disabled={!canSave}>
              Lưu ghi chú
            </Button>
          ) : (
            <Button type="button" size="sm" onClick={() => setEditing(true)}>
              <Pencil />
              Sửa ghi chú
            </Button>
          )}
        </div>
      </form>
    </FloatingCard>
  );
}
