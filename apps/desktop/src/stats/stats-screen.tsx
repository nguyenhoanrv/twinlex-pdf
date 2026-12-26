import { ChartColumn, Plus } from "lucide-react";
import { type ReactNode, useMemo, useState } from "react";
import { Metric } from "@/components/shared/metric";
import { PageHeader } from "@/components/shared/page-header";
import { Section } from "@/components/shared/section";
import { Segmented } from "@/components/shared/segmented";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { Skeleton } from "@/components/ui/skeleton";
import type { RecentView } from "../translate/client";
import type { RunStats } from "../translate/sidecar";
import { CostByMonthChart } from "./cost-by-month-chart";
import { CostByStageChart } from "./cost-by-stage-chart";
import { DocCosts } from "./doc-costs";
import { ModelCompare } from "./model-compare";
import {
  docRows,
  docsWithoutRuns,
  longMonth,
  modelRows,
  monthHint,
  rangeView,
  type StatsRange,
  spanLabel,
  usd,
  usdNumber,
  usdPerPage,
} from "./stats-data";

interface Props {
  /** Run logs of all Library documents; null until reading finishes. */
  stats: RunStats | null;
  recents: readonly RecentView[];
  onOpen(): void;
  /** The "today" reference (tests pass it in to pin the current month). */
  now?: Date;
}

const RANGES: { value: string; range: StatsRange; label: string }[] = [
  { value: "3", range: 3, label: "3 tháng" },
  { value: "6", range: 6, label: "6 tháng" },
  { value: "all", range: "all", label: "Tất cả" },
];

/** Stats screen: cost by month, by pass, and model comparison, computed from the `runs.jsonl` of Library documents. */
export function StatsScreen({ stats, recents, onOpen, now: fixedNow }: Props) {
  const [range, setRange] = useState<StatsRange>(6);
  const now = useMemo(() => fixedNow ?? new Date(), [fixedNow]);
  const runs = stats?.runs;
  const view = useMemo(() => rangeView(runs ?? [], range, now), [runs, range, now]);
  const models = useMemo(() => modelRows(runs ?? []), [runs]);
  const docs = useMemo(() => docRows(runs ?? []), [runs]);
  const missing = stats ? docsWithoutRuns(stats, recents) : 0;
  const year = now.getFullYear();

  const picker = runs && runs.length > 0 && (
    <Segmented
      label="Khoảng thời gian"
      value={String(range)}
      onChange={(value) => {
        const picked = RANGES.find((r) => r.value === value);
        if (picked) setRange(picked.range);
      }}
      items={RANGES}
    />
  );

  let body: ReactNode;
  if (!stats) {
    body = (
      <div className="grid grid-cols-3 gap-6 max-[760px]:grid-cols-1" role="group" aria-busy="true" aria-label="Đang đọc sổ lần chạy">
        {[0, 1, 2].map((i) => (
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
      top
        ? `tốn nhiều nhất: ${top.month.startsWith(`${year}-`) ? `Tháng ${Number(top.month.slice(5))}` : longMonth(top.month)} (${usd(top.usd)})`
        : null,
    ]
      .filter(Boolean)
      .join(" · ");
    // Only plan runs: there is no price, which is not the same as costing nothing
    const byPlan = total.usd === 0 && total.planRuns > 0 && total.unpricedRuns === 0;
    body = (
      <>
        <div className="grid gap-2">
          <dl className="flex flex-wrap gap-x-18 gap-y-4">
            <Metric label="Tổng chi phí" value={byPlan ? "theo gói" : usdNumber(total.usd)} unit={byPlan ? undefined : "USD"} />
            <Metric label="Số trang đã dịch" value={total.pages} unit={`trang, ${view.docs} bài`} />
            <Metric
              label="Trung bình mỗi trang"
              value={total.usdPerPage === null ? (total.planRuns ? "theo gói" : "—") : usdPerPage(total.usdPerPage).replace(" USD", "")}
              unit={total.usdPerPage === null ? undefined : "USD"}
            />
          </dl>
          <p className="text-[13px] text-muted-foreground">{costSub}</p>
          {missing > 0 && (
            <p className="text-[13px] text-muted-foreground">
              {missing} bài không đủ số liệu (dịch trước khi app ghi sổ lần chạy, hoặc sổ không đọc được).
            </p>
          )}
        </div>
        <Section
          title="Chi phí theo tháng"
          hint={`${monthHint(view)}${view.shortOf !== null ? ` Mới có ${view.shortOf} tháng dữ liệu, ít hơn khoảng đã chọn.` : ""} Rê chuột hoặc Tab vào biểu đồ rồi dùng phím mũi tên để xem số trang.`}
        >
          <div className="mt-4">
            <CostByMonthChart months={months} current={view.current} />
          </div>
        </Section>
        <Section title="Tiền đi vào đâu" hint={`${span} · tổng ${usd(summary.passes.reduce((s, p) => s + p.usd, 0))}`}>
          <div className="mt-4">
            <CostByStageChart passes={summary.passes} />
          </div>
        </Section>
        <Section title="So sánh model" hint="Tính trên mọi lần dịch. Thấp hơn là tốt hơn ở cả ba chỉ số.">
          <div className="mt-4">
            <ModelCompare rows={models} />
          </div>
        </Section>
        <Section title="Từng bài trong thư viện" hint="Toàn bộ lịch sử dịch.">
          <DocCosts rows={docs} recents={recents} />
        </Section>
      </>
    );
  }

  return (
    <main className="h-full overflow-y-auto" aria-label="Thống kê">
      <div className="mx-auto grid max-w-[1360px] gap-10 px-10 pt-8 pb-12 *:min-w-0 max-[1024px]:px-6 max-[1024px]:pt-6 max-[760px]:px-4 max-[760px]:pt-4">
        <div className="-mb-10">
          <PageHeader title="Thống kê">{picker}</PageHeader>
        </div>
        {body}
      </div>
    </main>
  );
}
