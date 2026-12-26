import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";
import type { NarrowPane } from "../shell/title-bar";
import { SOURCE_LABELS, type SourceLang } from "../translate/source-lang";

interface Props {
  side: NarrowPane;
  /** Single pane (window ≤760px with a translation): replace the right-hand text with a swipe hint and two dots showing the visible pane. */
  single: boolean;
  /** Right-hand text: file name (original) or "model · translation date" (translation). */
  detail: string | null;
  /** Focus mode: the pane header fades out and reappears when hovering the pane. */
  focus?: boolean;
  /** Language of the original (label of the original pane: EN, JA); missing means English. */
  sourceLang?: SourceLang;
}

const LABEL: Record<NarrowPane, { tag: string; name: string; hint: string }> = {
  src: { tag: "EN", name: "Bản gốc", hint: "Vuốt sang trái để xem bản dịch" },
  dst: { tag: "VI", name: "Bản dịch", hint: "Vuốt sang phải để xem bản gốc" },
};

/** Reading pane header: language label and pane name; on the right, the file name or the model and translation date. */
export function PaneHead({ side, single, detail, focus = false, sourceLang = "en" }: Props) {
  const { tag: fixedTag, name, hint } = LABEL[side];
  const tag = side === "src" ? SOURCE_LABELS[sourceLang] : fixedTag;
  return (
    <div
      className={cn(
        "flex h-9 shrink-0 items-center justify-between gap-2 px-4 text-xs text-muted-foreground",
        focus && "opacity-0 transition-opacity group-hover/pane:opacity-100 motion-reduce:transition-none",
      )}
    >
      <span className="inline-flex shrink-0 items-center gap-2 font-semibold text-foreground/80">
        <Badge variant={side === "dst" ? "default" : "secondary"} className="font-mono">
          {tag}
        </Badge>
        {name}
      </span>
      {single ? (
        <span className="inline-flex items-center gap-2 whitespace-nowrap" aria-hidden="true">
          {hint}
          <span className="inline-flex gap-1">
            {(["src", "dst"] as const).map((s) => (
              <i
                key={s}
                data-on={s === side || undefined}
                className="block size-1.5 rounded-full bg-muted-foreground/30 data-on:w-4 data-on:rounded-[3px] data-on:bg-primary"
              />
            ))}
          </span>
        </span>
      ) : (
        <span className="inline-flex min-w-0 items-center gap-1">
          {detail && (
            <span className="min-w-0 truncate" title={detail}>
              {detail}
            </span>
          )}
        </span>
      )}
    </div>
  );
}

/** "model · translation date" of the translation; only the date when the model is missing. */
export function translationDetail(model: string | null | undefined, date: string | null | undefined): string | null {
  const d = date ? new Date(date) : null;
  const day = d && !Number.isNaN(d.getTime()) ? d.toLocaleDateString("vi-VN", { dateStyle: "medium" }) : null;
  const parts = [model?.trim() || null, day].filter((p): p is string => !!p);
  return parts.length ? parts.join(" · ") : null;
}
