import { ArrowLeft, ChartColumn, Plus } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { RecentView } from "../translate/client";
import type { RunStats } from "../translate/sidecar";
import { CostByMonthChart } from "./cost-by-month-chart";
import { CostByStageChart } from "./cost-by-stage-chart";
import { ModelCompare } from "./model-compare";
import { docsWithoutRuns, longMonth, modelRows, monthHint, rangeView, type StatsRange, spanLabel, usd, usdPerPage } from "./stats-data";

interface Props {
  /** Run logs of all Library documents; null until reading finishes. */
  stats: RunStats | null;
  recents: readonly RecentView[];
  onLibrary(): void;
  onOpen(): void;
  /** The "today" reference (tests pass it in to pin the current month). */
  now?: Date;
}

const RANGES: { value: string; range: StatsRange; label: string }[] = [
  { value: "3", range: 3, label: "3 tháng" },
  { value: "6", range: 6, label: "6 tháng" },
  { value: "all", range: "all", label: "Tất cả" },
];

function Tile({ label, value, sub }: { label: string; value: string; sub: string }) {
  return (
    <div className="flex min-w-0 flex-col gap-1 rounded-lg border bg-card p-4">
      <span className="text-[13px] text-muted-foreground">{label}</span>
      <b className="truncate font-mono text-xl font-semibold">{value}</b>
      <span className="truncate text-xs text-muted-foreground">{sub}</span>
    </div>
  );
}

/** Stats screen: cost by month, by pass, and model comparison, computed from the `runs.jsonl` of Library documents. */
export function StatsScreen({ stats, recents, onLibrary, onOpen, now: fixedNow }: Props) {
  const [range, setRange] = useState<StatsRange>(6);
  const now = useMemo(() => fixedNow ?? new Date(), [fixedNow]);
  const runs = stats?.runs;
  const view = useMemo(() => rangeView(runs ?? [], range, now), [runs, range, now]);
  const models = useMemo(() => modelRows(runs ?? []), [runs]);
  const missing = stats ? docsWithoutRuns(stats, recents) : 0;
  const year = now.getFullYear();

  const head = (
    <div className="flex flex-wrap items-end justify-between gap-3">
      <div className="flex flex-col items-start gap-1">
        <Button variant="ghost" size="sm" onClick={onLibrary} className="-ml-2">
          <ArrowLeft />
          Thư viện
        </Button>
        <h1 className="text-2xl font-semibold">Thống kê</h1>
      </div>
      {runs && runs.length > 0 && (
        <ToggleGroup
          value={[String(range)]}
          onValueChange={(v: string[]) => {
            const picked = RANGES.find((r) => r.value === v[0]);
            if (picked) setRange(picked.range);
          }}
          variant="outline"
          spacing={0}
          aria-label="Khoảng thời gian"
        >
          {RANGES.map((r) => (
            <ToggleGroupItem key={r.value} value={r.value}>
              {r.label}
            </ToggleGroupItem>
          ))}
        </ToggleGroup>
      )}
    </div>
  );

  let body: ReactNode;
  if (!stats) {
    body = (
      <div className="grid grid-cols-4 gap-3 max-[900px]:grid-cols-2" role="group" aria-busy="true" aria-label="Đang đọc sổ lần chạy">
        {[0, 1, 2, 3].map((i) => (
          <Skeleton key={i} className="h-24" />
        ))}
      </div>
    );
  } else if (!stats.runs.length) {
    body = (
      <Empty className="border">
        <EmptyHeader>
          <EmptyMedia variant="icon">
            <ChartColumn />
          </EmptyMedia>
          <EmptyTitle>Chưa có lần dịch nào</EmptyTitle>
          <EmptyDescription>Số liệu chi phí, số trang và so sánh model hiện ở đây sau lần dịch đầu tiên.</EmptyDescription>
        </EmptyHeader>
        <EmptyContent>
          <Button onClick={onOpen}>
            <Plus />
            Mở PDF
          </Button>
        </EmptyContent>
      </Empty>
    );
  } else {
    const { summary, months } = view;
    const { total } = summary;
    const span = months.length ? spanLabel(months[0].month, months[months.length - 1].month) : "";
    const top = months.reduce<(typeof months)[number] | null>((a, m) => (m.usd > (a?.usd ?? 0) ? m : a), null);
    const costSub = [
      span,
      total.failedRuns ? `gồm ${total.failedRuns} lần lỗi hoặc bị hủy` : null,
      total.unpricedRuns ? `${total.unpricedRuns} lần không biết giá` : null,
      total.planRuns ? `${total.planRuns} lần dùng gói, không tính tiền` : null,
    ]
      .filter(Boolean)
      .join(" · ");
    body = (
      <>
        <div className="grid grid-cols-4 gap-3 max-[900px]:grid-cols-2">
          <Tile label="Tổng chi phí" value={usd(total.usd)} sub={costSub} />
          <Tile label="Số trang đã dịch" value={`${total.pages} trang`} sub={`${view.docs} bài`} />
          <Tile
            label="Chi phí mỗi trang"
            value={total.usdPerPage === null ? "—" : usdPerPage(total.usdPerPage)}
            sub="trung bình mọi model"
          />
          <Tile
            label="Tháng tốn nhiều nhất"
            value={top ? (top.month.startsWith(`${year}-`) ? `Tháng ${Number(top.month.slice(5))}` : longMonth(top.month)) : "—"}
            sub={top ? usd(top.usd) : "chưa tốn gì"}
          />
        </div>
        <p className="text-sm text-muted-foreground">
          {monthHint(view)}
          {view.shortOf !== null && ` Mới có ${view.shortOf} tháng dữ liệu, ít hơn khoảng đã chọn.`}
        </p>
        {missing > 0 && (
          <p className="text-[13px] text-muted-foreground">
            {missing} bài không đủ số liệu (dịch trước khi app ghi sổ lần chạy, hoặc sổ không đọc được).
          </p>
        )}
        <div className="grid grid-cols-2 gap-4 max-[900px]:grid-cols-1">
          <Card className="col-span-2 max-[900px]:col-span-1">
            <CardHeader>
              <CardTitle>Chi phí theo tháng</CardTitle>
              <CardDescription>
                {months.length} tháng{view.shortOf !== null ? ` (mới có ${view.shortOf} tháng)` : ""} · rê chuột hoặc Tab vào biểu đồ rồi
                dùng phím mũi tên để xem số trang
              </CardDescription>
            </CardHeader>
            <CardContent>
              <CostByMonthChart months={months} current={view.current} />
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>Chi phí theo lượt</CardTitle>
              <CardDescription>
                {span} · tổng {usd(summary.passes.reduce((s, p) => s + p.usd, 0))}
              </CardDescription>
            </CardHeader>
            <CardContent>
              <CostByStageChart passes={summary.passes} />
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>So sánh model</CardTitle>
              <CardDescription>Toàn bộ lịch sử dịch. Thấp hơn là tốt hơn ở cả ba chỉ số.</CardDescription>
            </CardHeader>
            <CardContent>
              <ModelCompare rows={models} />
            </CardContent>
          </Card>
        </div>
      </>
    );
  }

  return (
    <main className="min-h-0 flex-1 overflow-y-auto bg-background" aria-label="Thống kê">
      <div className="mx-auto flex max-w-6xl flex-col gap-5 p-6 max-[560px]:p-4">
        {head}
        {body}
      </div>
    </main>
  );
}
