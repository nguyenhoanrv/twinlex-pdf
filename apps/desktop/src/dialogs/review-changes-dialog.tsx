import { useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { ParagraphMap } from "../pdf/parmap";
import type { ReviewEntry } from "../translate/sidecar";
import { paragraphLabel, readable } from "./rebuild-plan";

/** One change made by the review pass, linked to a paragraph of the map via `source_key`. */
export interface ReviewRow {
  key: string;
  /** First paragraph (in map order) with this source text; null when it could not be linked. */
  paragraphId: string | null;
  page: number | null;
  /** "Trang 3 · đoạn 2"; null when it could not be linked. */
  label: string | null;
  draft: string;
  final: string;
  reason: string | null;
}

/** Reason written by the core in English (`review.py`) and the text shown to the reader. */
const REASONS: Record<string, string> = { "reference kept verbatim": "giữ nguyên văn tài liệu tham khảo" };

/**
 * Changes made by the review pass (`status: changed` from `load_review`; Rust has already filtered to the runs still in effect and taken the newest line per paragraph), linked to
 * the paragraph map via `source_key`, sorted by page and then map order; lines that could not be linked come last.
 */
export function reviewRows(map: ParagraphMap | null, entries: readonly ReviewEntry[]): ReviewRow[] {
  const paragraphs = map?.file.paragraphs ?? [];
  const first = new Map<string, number>();
  paragraphs.forEach((p, i) => first.has(p.source_key) || first.set(p.source_key, i));
  const rows = entries.flatMap((e) => {
    if (e.status !== "changed" || typeof e.final !== "string") return [];
    const i = first.get(e.source_key);
    const p = i === undefined ? null : paragraphs[i];
    const reason = e.reason ? (REASONS[e.reason] ?? e.reason) : null;
    return [
      {
        order: i ?? Number.POSITIVE_INFINITY,
        row: {
          key: `${e.run_id}:${e.source_key}`,
          paragraphId: p?.id ?? null,
          page: p?.page ?? null,
          label: p ? paragraphLabel(map, p) : null,
          draft: e.draft ?? "",
          final: e.final,
          reason,
        },
      },
    ];
  });
  return rows.sort((a, b) => a.order - b.order).map((r) => r.row);
}

const UNKNOWN = "unknown";

interface Props {
  open: boolean;
  map: ParagraphMap | null;
  entries: readonly ReviewEntry[];
  /** Reading `review.jsonl`. */
  loading: boolean;
  onGo(paragraphId: string): void;
  onClose(): void;
}

/** The "Các chỗ lượt soát đã sửa" dialog: struck-through draft, reviewed version, reason; filter by page; "Tới đoạn" jumps to the paragraph in the translation. */
export function ReviewChangesDialog({ open, map, entries, loading, onGo, onClose }: Props) {
  const rows = useMemo(() => reviewRows(map, entries), [map, entries]);
  const [filter, setFilter] = useState("all");
  const pages = useMemo(() => {
    const counts = new Map<string, number>();
    for (const r of rows)
      counts.set(r.page === null ? UNKNOWN : String(r.page), (counts.get(r.page === null ? UNKNOWN : String(r.page)) ?? 0) + 1);
    return [...counts];
  }, [rows]);
  const active = filter === "all" || pages.some(([p]) => p === filter) ? filter : "all";
  const shown = rows.filter((r) => active === "all" || (r.page === null ? UNKNOWN : String(r.page)) === active);
  const total = map?.file.paragraphs.length ?? 0;

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-3xl">
        <DialogHeader className="border-b p-4 pr-12">
          <DialogTitle>Các chỗ lượt soát đã sửa</DialogTitle>
          <DialogDescription>
            {loading
              ? "Đang đọc nhật ký lượt soát…"
              : `${rows.length} đoạn${total ? ` trên ${total}` : ""}. Bản nháp gạch ngang, bản sau khi soát ở dưới.`}{" "}
            Đoạn lấy từ bộ nhớ đệm không qua lượt soát lần này nên không có trong danh sách.
          </DialogDescription>
        </DialogHeader>
        <div className="flex min-h-0 flex-col gap-3 overflow-auto p-4">
          {rows.length > 0 && (
            <ToggleGroup
              size="sm"
              spacing={1}
              className="flex-wrap"
              aria-label="Lọc theo trang"
              value={[active]}
              onValueChange={(v: string[]) => setFilter(v[0] ?? "all")}
            >
              <ToggleGroupItem value="all" className="rounded-full text-xs">
                Tất cả · {rows.length}
              </ToggleGroupItem>
              {pages.map(([page, n]) => (
                <ToggleGroupItem key={page} value={page} className="rounded-full text-xs">
                  {page === UNKNOWN ? "Không rõ trang" : `Trang ${page}`} · {n}
                </ToggleGroupItem>
              ))}
            </ToggleGroup>
          )}
          {!loading && rows.length === 0 && <p className="text-sm text-muted-foreground">Lượt soát chưa sửa đoạn nào của bản dịch này.</p>}
          <ul className="flex flex-col divide-y rounded-md border empty:hidden">
            {shown.map((r) => (
              <li key={r.key} className="flex items-start gap-3 p-3 text-sm">
                <span className="flex min-w-0 flex-1 flex-col gap-1">
                  <span className="text-xs text-muted-foreground">{r.label ?? "Không rõ trang"}</span>
                  {r.draft && (
                    <span className="text-muted-foreground line-through decoration-muted-foreground/60">{readable(r.draft)}</span>
                  )}
                  <span>{readable(r.final)}</span>
                  {r.reason && <span className="text-xs text-muted-foreground italic">Lý do: {r.reason}</span>}
                </span>
                {r.paragraphId && (
                  <Button variant="ghost" size="sm" onClick={() => onGo(r.paragraphId!)}>
                    Tới đoạn
                  </Button>
                )}
              </li>
            ))}
          </ul>
        </div>
        <DialogFooter className="mx-0 mb-0">
          <Button onClick={onClose}>Đóng danh sách</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
