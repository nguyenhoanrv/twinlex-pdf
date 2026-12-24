import { cn } from "cn";
import { ArrowRight } from "lucide-react";
import type { ReactNode } from "react";
import { Card } from "@/components/ui/card";
import { formatUsd, type MonthTiles } from "./library-model";

const monthName = (key: string) => `tháng ${Number(key.slice(5, 7))}`;
const TILE = "gap-0.5 rounded-lg bg-muted p-4 ring-0 text-left";
const LINK =
  "transition-[transform,box-shadow,background-color] duration-200 ease-out hover:-translate-y-0.5 hover:bg-accent hover:shadow-md motion-reduce:transition-none outline-none focus-visible:ring-3 focus-visible:ring-ring/50";

function Tile({ label, value, sub, className }: { label: string; value: ReactNode; sub: ReactNode; className?: string }) {
  return (
    <>
      <span className="text-sm font-medium text-foreground/80">{label}</span>
      <b
        className={cn(
          "font-mono text-[clamp(22px,2.2vw,28px)] leading-tight font-bold tracking-tight whitespace-nowrap tabular-nums",
          className,
        )}
      >
        {value}
      </b>
      <span className="text-xs text-muted-foreground">{sub}</span>
    </>
  );
}

/** Four summary tiles atop the Library: this month's cost vs last month, pages translated this month, documents in progress, Stats link. */
export function SummaryTiles({ tiles, onReading, onStats }: { tiles: MonthTiles; onReading(): void; onStats?(): void }) {
  const { current, previous } = tiles;
  const trend = current.usd === previous.usd ? "" : current.usd < previous.usd ? "↓ " : "↑ ";
  const perPage =
    current.usdPerPage === null
      ? current.pages > 0
        ? "dùng gói"
        : "chưa có trang nào"
      : `trung bình ${formatUsd(current.usdPerPage)}/trang`;
  return (
    <section aria-label="Tóm tắt tháng này" className="grid min-w-0 grid-cols-4 gap-3 max-[900px]:grid-cols-2">
      <Card className={TILE}>
        <Tile
          label={`Chi phí ${monthName(tiles.month)}`}
          value={formatUsd(current.usd)}
          sub={`${trend}${monthName(tiles.previousMonth)}: ${formatUsd(previous.usd)}${current.unpricedRuns ? ` · ${current.unpricedRuns} lần chưa biết giá` : ""}${current.planRuns ? ` · ${current.planRuns} lần dùng gói` : ""}`}
        />
      </Card>
      <Card className={TILE}>
        <Tile label="Đã dịch tháng này" value={`${current.pages} trang`} sub={`${current.docs} bài · ${perPage}`} />
      </Card>
      <button type="button" className={cn("flex flex-col text-card-foreground", TILE, LINK)} onClick={onReading}>
        <Tile label="Đang đọc dở" value={`${tiles.reading} bài`} sub="Bấm để lọc thư viện" />
      </button>
      {onStats && (
        <button
          type="button"
          className={cn("flex flex-col justify-center gap-1.5", TILE, LINK, "bg-transparent ring-1 ring-border")}
          onClick={onStats}
        >
          <b className="inline-flex items-center gap-1.5 text-[15px] font-semibold text-primary">
            Xem thống kê
            <ArrowRight className="size-4" aria-hidden="true" />
          </b>
          <span className="text-xs text-muted-foreground">Chi phí theo tháng, so sánh model</span>
        </button>
      )}
    </section>
  );
}
