import { MessageSquare, Pencil, Sparkles, StickyNote } from "lucide-react";
import type { MouseEvent } from "react";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { cn } from "@/lib/utils";
import type { HighlightColor } from "../../translate/sidecar";
import type { AnchorRect } from "./anchor";
import { Floating } from "./floating";
import { HIGHLIGHT_META } from "./highlight-colors";

/** A button that can be disabled: `blocked` is the reason (shown in the tooltip), null means clickable. */
export interface Gate {
  blocked: string | null;
}

export interface SelectionActions {
  /** Reason highlighting or noting is unavailable (single pane, notes not loaded, corrupt file); null means enabled. */
  highlightBlocked: string | null;
  /** Most recently used colour: the H key uses it, and its swatch has a border. */
  lastColor: HighlightColor;
  onHighlight(color: HighlightColor): void;
  onNote(): void;
  onExplain(): void;
  onAsk(): void;
}

interface Props {
  anchor: AnchorRect;
  /** Colour swatches, Note, Explain, Ask: for a hand selection or a clicked paragraph (selected whole). */
  selection: SelectionActions;
  /** Edit the paragraph's translation (translated side only). */
  edit?: Gate & { onEdit(): void };
}

/**
 * The single floating bar on the page, on a selection or a click on a paragraph (which selects the whole paragraph): 4 highlight colour
 * swatches, Note, Explain, Ask, and Edit translation on the translated side. Buttons do not take focus on click, so the page selection
 * stays intact until it is handled. In a narrow window the buttons wrap.
 */
export function SelectionBar({ anchor, selection, edit }: Props) {
  const keep = (e: MouseEvent) => e.preventDefault();
  const hlBlocked = selection.highlightBlocked;
  return (
    <Floating
      anchor={anchor}
      role="toolbar"
      aria-label="Thao tác với đoạn đã chọn"
      className="w-auto max-w-[calc(100vw-16px)] flex-row flex-wrap items-center gap-0.5 p-1"
      onMouseDown={keep}
    >
      <div role="group" aria-label="Highlight theo màu" className="flex items-center gap-0.5 px-0.5">
        {HIGHLIGHT_META.map(({ color, name, meaning, swatch }) => {
          const last = color === selection.lastColor;
          return (
            <Button
              key={color}
              variant="ghost"
              size="icon-sm"
              data-color={color}
              data-last={last}
              disabled={hlBlocked !== null}
              aria-label={`Highlight ${name}: ${meaning}`}
              title={hlBlocked ?? (last ? `${meaning} (H)` : meaning)}
              onClick={() => selection.onHighlight(color)}
            >
              <span
                aria-hidden
                className={cn("size-4 rounded-full ring-1 ring-foreground/20", swatch, last && "ring-2 ring-foreground/60")}
              />
            </Button>
          );
        })}
      </div>
      <Separator orientation="vertical" className="mx-0.5 h-5" />
      <Button
        variant="ghost"
        size="sm"
        onClick={selection.onNote}
        disabled={hlBlocked !== null}
        title={hlBlocked ?? "Highlight và viết ghi chú (N)"}
      >
        <StickyNote />
        Ghi chú
      </Button>
      <Separator orientation="vertical" className="mx-0.5 h-5" />
      <Button variant="ghost" size="sm" onClick={selection.onExplain} title="Giải thích phần đã chọn (E)">
        <Sparkles />
        Giải thích
      </Button>
      <Button variant="ghost" size="sm" onClick={selection.onAsk} title="Hỏi AI về phần đã chọn trong tab Hỏi AI">
        <MessageSquare />
        Hỏi
      </Button>
      {edit && (
        <>
          <Separator orientation="vertical" className="mx-0.5 h-5" />
          <Button
            variant="ghost"
            size="sm"
            onClick={edit.onEdit}
            disabled={edit.blocked !== null}
            title={edit.blocked ?? "Sửa bản dịch của đoạn này"}
          >
            <Pencil />
            Sửa bản dịch
          </Button>
        </>
      )}
    </Floating>
  );
}
