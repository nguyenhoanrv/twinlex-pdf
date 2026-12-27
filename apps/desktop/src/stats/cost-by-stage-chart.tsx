import { Sparkles } from "lucide-react";
import { Bar, BarChart, XAxis, YAxis } from "recharts";
import { type ChartConfig, ChartContainer, ChartTooltip, ChartTooltipContent } from "@/components/ui/chart";
import type { PassStats } from "../state/run-stats";
import type { PassName } from "../translate/client";
import { percent, usd } from "./stats-data";

export const PASS_LABELS: Record<PassName, string> = { glossary: "Rút thuật ngữ", draft: "Dịch nháp", review: "Soát" };

export const PASS_CONFIG = {
  glossary: { label: PASS_LABELS.glossary, color: "var(--chart-4)" },
  draft: { label: PASS_LABELS.draft, color: "var(--chart-2)" },
  review: { label: PASS_LABELS.review, color: "var(--chart-1)" },
} satisfies ChartConfig;

/** Cost by pass (from each run's `usage`): one segmented bar, a legend with numbers, and a hint sentence about the review pass. */
export function CostByStageChart({ passes }: { passes: PassStats[] }) {
  const total = passes.reduce((s, p) => s + p.usd, 0);
  const plan = passes.some((p) => p.planRuns > 0);
  const unpriced = passes.reduce((s, p) => s + p.unpricedRuns, 0);
  const row = Object.fromEntries(passes.map((p) => [p.pass, p.usd]));
  const review = passes.find((p) => p.pass === "review");
  return (
    <div className="flex flex-col gap-4">
      {total > 0 ? (
        <ChartContainer
          config={PASS_CONFIG}
          className="aspect-auto h-16 w-full"
          aria-label={passes.map((p) => `${PASS_LABELS[p.pass]} ${percent(p.usd / total)}`).join(", ")}
        >
          <BarChart data={[row]} layout="vertical" margin={{ top: 0, right: 0, bottom: 0, left: 0 }} accessibilityLayer>
            <XAxis type="number" hide domain={[0, total]} />
            <YAxis type="category" hide />
            <ChartTooltip
              cursor={false}
              content={
                <ChartTooltipContent
                  hideLabel
                  formatter={(value, name) => <TooltipRow name={name as PassName} value={Number(value)} total={total} />}
                />
              }
            />
            {passes.map((p, i) => (
              <Bar
                key={p.pass}
                dataKey={p.pass}
                stackId="pass"
                fill={`var(--color-${p.pass})`}
                radius={i === 0 ? [4, 0, 0, 4] : i === passes.length - 1 ? [0, 4, 4, 0] : 0}
              />
            ))}
          </BarChart>
        </ChartContainer>
      ) : (
        <p className="text-sm text-muted-foreground">
          {plan ? "Các lần trong khoảng này dùng gói, không tính tiền." : "Chưa có chi phí nào trong khoảng này."}
        </p>
      )}
      <dl className="grid grid-cols-[auto_minmax(0,1fr)_auto_3.5rem] items-center gap-x-3 gap-y-2 text-sm">
        {passes.map((p) => (
          <div key={p.pass} className="contents">
            <span className="size-2.5 rounded-sm" style={{ background: PASS_CONFIG[p.pass].color }} aria-hidden />
            <dt>{PASS_LABELS[p.pass]}</dt>
            <dd className="text-right font-mono">{p.usd === 0 && p.planRuns > 0 ? "theo gói" : usd(p.usd)}</dd>
            <dd className="text-right font-mono text-muted-foreground">{total > 0 ? percent(p.usd / total) : "—"}</dd>
          </div>
        ))}
      </dl>
      {unpriced > 0 && <p className="text-[13px] text-muted-foreground">{unpriced} lượt không biết giá nên chưa được cộng vào.</p>}
      {review && review.usd > 0 && total > 0 && (
        <p className="flex gap-2 text-[13px] text-muted-foreground">
          <Sparkles className="mt-0.5 size-4 shrink-0" aria-hidden />
          <span>
            Lượt soát chiếm {percent(review.usd / total)} chi phí. Tắt lượt soát sẽ tiết kiệm khoảng {usd(review.usd)} trong khoảng này,
            nhưng các lỗi thuật ngữ và câu tối nghĩa sẽ không được sửa.
          </span>
        </p>
      )}
    </div>
  );
}

function TooltipRow({ name, value, total }: { name: PassName; value: number; total: number }) {
  return (
    <span className="flex w-full justify-between gap-3">
      <span>{PASS_LABELS[name] ?? name}</span>
      <span className="font-mono">
        {usd(value)} · {percent(value / total)}
      </span>
    </span>
  );
}
