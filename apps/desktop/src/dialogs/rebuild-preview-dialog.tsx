import { cn } from "cn";
import { useId, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import type { ParagraphMap } from "../pdf/parmap";
import type { PendingChanges } from "../state/edits";
import { formatEstimate } from "../translate/estimate";
import { type ParagraphItem, paragraphLabel, type RebuildItem, type RebuildSummary, readable, type TermItem } from "./rebuild-plan";

/** Description of the changes, e.g. "2 đoạn sửa tay, 1 thuật ngữ". */
export function describePending(p: Record<keyof Omit<PendingChanges, "total">, readonly unknown[]>): string {
  const parts: string[] = [];
  if (p.edited.length) parts.push(`${p.edited.length} đoạn sửa tay`);
  if (p.restored.length) parts.push(`${p.restored.length} đoạn về bản máy dịch`);
  if (p.terms.length) parts.push(`${p.terms.length} thuật ngữ`);
  return parts.join(", ");
}

/** Footer line: number of paragraphs to retranslate and the estimate of the LLM part. */
export function summaryText(s: RebuildSummary): string {
  if (!s.paragraphs) return "Không đoạn nào phải dịch lại; không gọi LLM nên không tốn phí.";
  const parts = [
    s.applied ? `${s.applied} đoạn áp chỗ sửa tay` : null,
    s.llm ? `${s.llm} đoạn chứa thuật ngữ đã đổi gọi lại LLM` : null,
  ].filter(Boolean);
  const cost = s.estimate ? formatEstimate(s.estimate) : "không gọi LLM nên không tốn phí";
  return `${s.paragraphs} đoạn sẽ dịch lại (${parts.join(", ")}) · ${cost}.`;
}

interface Props {
  open: boolean;
  items: readonly RebuildItem[];
  map: ParagraphMap | null;
  /** Number of paragraphs to retranslate and the estimate for the currently checked items. */
  summarize(selected: readonly RebuildItem[]): RebuildSummary;
  /** Why a rebuild is not possible right now (the core is running on this document), or null. */
  locked: string | null;
  /** `keep`: items still checked (rebuild); `drop`: unchecked items (cancel their edits). */
  onConfirm(keep: RebuildItem[], drop: RebuildItem[]): void;
  onClose(): void;
}

const Old = ({ children }: { children: string }) => (
  <span className="text-muted-foreground line-through decoration-muted-foreground/60">{children}</span>
);

function ParagraphRow({ item, map }: { item: ParagraphItem; map: ParagraphMap | null }) {
  return (
    <span className="flex min-w-0 flex-col gap-1">
      <span className="text-xs text-muted-foreground">{paragraphLabel(map, item.paragraph)}</span>
      <Old>{readable(item.before)}</Old>
      {item.after !== null && <span>{readable(item.after)}</span>}
      {item.restore && <span className="text-xs text-muted-foreground">Về bản máy dịch</span>}
    </span>
  );
}

function TermRow({ item }: { item: TermItem }) {
  const { source, before, after } = item;
  return (
    <span className="min-w-0">
      <b className="font-medium">{source}</b>: {item.change === "added" && <>thêm mới “{after}”</>}
      {item.change === "removed" && <>xóa thuật ngữ đã thêm “{before}”</>}
      {(item.change === "changed" || item.change === "reverted") && (
        <>
          {before !== null && (
            <>
              <Old>{before}</Old> →{" "}
            </>
          )}
          {item.change === "reverted" ? <>về bản máy rút “{after}”</> : after}
        </>
      )}
    </span>
  );
}

const itemLabel = (item: RebuildItem, map: ParagraphMap | null) =>
  item.kind === "paragraph" ? `Giữ chỗ sửa ở ${paragraphLabel(map, item.paragraph)}` : `Giữ thuật ngữ ${item.source}`;

/** The "Xem lại trước khi dựng lại" dialog: edited paragraphs and terms (old struck through → new); unchecking an item cancels that edit. */
export function RebuildPreviewDialog({ open, items, map, summarize, locked, onConfirm, onClose }: Props) {
  const id = useId();
  const [off, setOff] = useState<ReadonlySet<string>>(() => new Set());
  const keep = useMemo(() => items.filter((i) => !off.has(i.key)), [items, off]);
  const summary = useMemo(() => summarize(keep), [summarize, keep]);
  const paragraphs = items.filter((i): i is ParagraphItem => i.kind === "paragraph");
  const terms = items.filter((i): i is TermItem => i.kind === "term");
  const counts = { edited: paragraphs.filter((i) => !i.restore), restored: paragraphs.filter((i) => i.restore), terms };
  const toggle = (key: string, on: boolean) =>
    setOff((prev) => {
      const next = new Set(prev);
      if (on) next.delete(key);
      else next.add(key);
      return next;
    });

  const group = (title: string, list: readonly RebuildItem[]) =>
    list.length > 0 && (
      <section className="flex flex-col gap-2">
        <h3 className="text-sm font-medium">{title}</h3>
        <ul className="flex flex-col divide-y rounded-md border">
          {list.map((item, i) => (
            <li key={item.key} className={cn("flex items-start gap-3 p-3", off.has(item.key) && "opacity-60")}>
              <Checkbox
                id={`${id}-${title}-${i}`}
                className="mt-0.5"
                checked={!off.has(item.key)}
                onCheckedChange={(on) => toggle(item.key, on)}
                aria-label={itemLabel(item, map)}
              />
              <Label htmlFor={`${id}-${title}-${i}`} className="block min-w-0 flex-1 cursor-pointer text-sm leading-normal font-normal">
                {item.kind === "paragraph" ? <ParagraphRow item={item} map={map} /> : <TermRow item={item} />}
              </Label>
            </li>
          ))}
        </ul>
      </section>
    );

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-3xl">
        <DialogHeader className="border-b p-4 pr-12">
          <DialogTitle>Xem lại trước khi dựng lại</DialogTitle>
          <DialogDescription>
            {items.length ? `${describePending(counts)}. ` : ""}Bỏ chọn mục nào thì chỗ sửa đó bị hủy. Chỉ các đoạn liên quan được dịch lại.
          </DialogDescription>
        </DialogHeader>
        <div className="flex min-h-0 flex-col gap-4 overflow-auto p-4">
          {items.length === 0 && <p className="text-sm text-muted-foreground">Không còn chỗ sửa nào chưa dựng lại.</p>}
          {group("Đoạn đã sửa", paragraphs)}
          {group("Thuật ngữ đã sửa", terms)}
        </div>
        <DialogFooter className="mx-0 mb-0 items-center">
          <p className="mr-auto text-xs text-muted-foreground" role="status">
            {locked ?? (keep.length ? summaryText(summary) : "Không còn mục nào được chọn.")}
          </p>
          <Button variant="outline" onClick={onClose}>
            Dựng lại sau
          </Button>
          <Button
            variant={keep.length ? "default" : "destructive"}
            disabled={!!locked || items.length === 0}
            autoFocus
            onClick={() =>
              onConfirm(
                keep,
                items.filter((i) => off.has(i.key)),
              )
            }
          >
            {keep.length ? `Dựng lại ${keep.length} mục` : "Hủy mọi chỗ sửa"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
