import { cn } from "@/lib/utils";
import type { NarrowPane } from "../shell/title-bar";
import { SOURCE_NAMES, type SourceLang } from "../translate/source-lang";

interface Props {
  side: NarrowPane;
  /** Single pane (window ≤760px with a translation): a swipe hint and two dots showing the visible pane. */
  single: boolean;
  /** Focus mode: the pane header fades out and reappears when hovering the pane. */
  focus?: boolean;
  /** Language of the original; missing means English. */
  sourceLang?: SourceLang;
}

const LABEL: Record<NarrowPane, { name: string; hint: string }> = {
  src: { name: "Bản gốc", hint: "Vuốt sang trái để xem bản dịch" },
  dst: { name: "Bản dịch", hint: "Vuốt sang phải để xem bản gốc" },
};

/** Reading pane header, centred: pane name and language. */
export function PaneHead({ side, single, focus = false, sourceLang = "en" }: Props) {
  const { name, hint } = LABEL[side];
  return (
    <div
      className={cn(
        "flex h-9 shrink-0 items-center justify-center gap-2 px-4 text-[13px] font-[550] whitespace-nowrap text-foreground",
        focus && "opacity-0 transition-opacity group-hover/pane:opacity-100 motion-reduce:transition-none",
      )}
    >
      <span>{name}</span>
      <small className="text-[13px] font-normal text-foreground/80">{side === "src" ? SOURCE_NAMES[sourceLang] : "Tiếng Việt"}</small>
      {single && (
        <span className="ml-1 inline-flex gap-1" title={hint} role="img" aria-label={hint}>
          {(["src", "dst"] as const).map((s) => (
            <i
              key={s}
              data-on={s === side || undefined}
              className="block size-1.5 rounded-full bg-muted-foreground/30 data-on:w-4 data-on:rounded-[3px] data-on:bg-primary"
            />
          ))}
        </span>
      )}
    </div>
  );
}
