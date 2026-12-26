import { Sparkles } from "lucide-react";
import { useId } from "react";
import { Badge } from "@/components/ui/badge";
import { type ChartConfig, ChartStyle } from "@/components/ui/chart";
import { formatNumber, type ModelRow, percent, usdPerPage } from "./stats-data";

type Metric = "usdPerPage" | "secondsPerPage" | "changedRate";

const METRICS: { key: Metric; title: string; format(v: number): string }[] = [
  { key: "usdPerPage", title: "Chi phí mỗi trang", format: usdPerPage },
  { key: "secondsPerPage", title: "Thời gian mỗi trang", format: (v) => `${formatNumber(Math.round(v))} giây` },
  { key: "changedRate", title: "Đoạn phải sửa khi soát", format: percent },
];

const UNKNOWN_MODEL = "Không rõ model";

/** Short readable name (the part after the last "/"); the full name is in the title. */
const shortName = (model: string | null): string => (model ? model.split("/").filter(Boolean).pop() || model : UNKNOWN_MODEL);

/**
 * Per-model color via `ChartConfig`. Keys are indices (`m0`, `m1`…), never model names: `ChartStyle` interpolates keys into a
 * `<style>` tag, while model names are read from files and must only be rendered as plain React text.
 */
export function modelChartConfig(rows: readonly ModelRow[]): ChartConfig {
  return Object.fromEntries(rows.map((row, i) => [`m${i}`, { label: shortName(row.model), color: `var(--chart-${(i % 5) + 1})` }]));
}

/** Model comparison: one block per metric, one row with a bar per model; lower is better, and the lowest value is marked. */
export function ModelCompare({ rows }: { rows: ModelRow[] }) {
  const id = `models-${useId().replace(/:/g, "")}`;
  const config = modelChartConfig(rows);
  if (!rows.length) return <p className="text-sm text-muted-foreground">Chưa có lần chạy nào.</p>;
  return (
    <div data-chart={id} className="grid grid-cols-[repeat(auto-fit,minmax(16rem,1fr))] gap-x-12 gap-y-6">
      <ChartStyle id={id} config={config} />
      {METRICS.map((metric) => {
        const values = rows.map((r) => r[metric.key]).filter((v): v is number => v !== null);
        const max = Math.max(0, ...values);
        const min = values.length > 1 ? Math.min(...values) : null;
        return (
          <section key={metric.key} className="flex flex-col gap-2" aria-label={metric.title}>
            <h3 className="text-[13px] font-medium text-muted-foreground">{metric.title}</h3>
            {rows.map((row, i) => {
              const value = row[metric.key];
              return (
                <div
                  // biome-ignore lint/suspicious/noArrayIndexKey: rows are stateless, and every list uses the same order
                  key={i}
                  className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 text-sm"
                >
                  <span className="col-span-2 flex min-w-0 flex-col leading-tight" title={row.model ?? undefined}>
                    <span className="truncate font-medium">{shortName(row.model)}</span>
                    <small className="text-xs text-muted-foreground">
                      {row.docs} bài · {row.pages} trang
                    </small>
                  </span>
                  <span className="h-2 overflow-hidden rounded-full bg-muted" aria-hidden>
                    <i
                      className="block h-full rounded-full"
                      style={{ width: value === null || max === 0 ? 0 : `${(value / max) * 100}%`, background: `var(--color-m${i})` }}
                    />
                  </span>
                  <span className="flex items-center justify-end gap-1.5 font-mono">
                    {value === null ? (
                      <span className="text-muted-foreground">{metric.key === "usdPerPage" && row.plan ? "theo gói" : "chưa có số"}</span>
                    ) : (
                      metric.format(value)
                    )}
                    {min !== null && value === min && (
                      <Badge variant="secondary" className="font-sans">
                        thấp nhất
                      </Badge>
                    )}
                  </span>
                </div>
              );
            })}
          </section>
        );
      })}
      <p className="col-span-full flex gap-2 text-[13px] text-muted-foreground">
        <Sparkles className="mt-0.5 size-4 shrink-0" aria-hidden />
        <span>
          Tỉ lệ đoạn phải sửa thấp nghĩa là bản dịch nháp tốt hơn. Thời gian tính từ lúc bắt đầu tới lúc xong của các lần dịch thành công.
        </span>
      </p>
    </div>
  );
}
