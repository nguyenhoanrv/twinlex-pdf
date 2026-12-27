import { ChevronDown } from "lucide-react";
import { Bar, BarChart, CartesianGrid, LabelList, XAxis, YAxis } from "recharts";
import { Button } from "@/components/ui/button";
import { type ChartConfig, ChartContainer, ChartTooltip, ChartTooltipContent } from "@/components/ui/chart";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { longMonth, type MonthRow, shortMonth, usd, usdNumber, usdPerPage } from "./stats-data";

const config = { usd: { label: "Chi phí", color: "var(--chart-1)" } } satisfies ChartConfig;

interface Props {
  months: MonthRow[];
  /** Current month ("YYYY-MM"): always has a value label. */
  current: string;
}

/**
 * Bar chart of cost by month: value labels on the tallest bar and the current month's bar, a tooltip on hover or when tabbing into the
 * chart and using arrow keys (Recharts' accessibility layer), and "Xem bảng số" for people who cannot read the chart.
 */
export function CostByMonthChart({ months, current }: Props) {
  const year = Number(current.slice(0, 4));
  const max = Math.max(0, ...months.map((m) => m.usd));
  const data = months.map((m) => ({
    month: m.month,
    label: shortMonth(m.month, year),
    usd: m.usd,
    pages: m.pages,
    value: (m.usd > 0 && m.usd === max) || m.month === current ? usdNumber(m.usd) : null,
  }));
  return (
    <div className="flex flex-col gap-3">
      <ChartContainer config={config} className="aspect-auto h-60 w-full" aria-label="Chi phí dịch theo tháng">
        <BarChart data={data} margin={{ top: 22, right: 8, left: 0, bottom: 0 }} accessibilityLayer>
          <CartesianGrid vertical={false} />
          <XAxis dataKey="label" tickLine={false} axisLine={false} tickMargin={8} />
          <YAxis tickLine={false} axisLine={false} width={44} tickFormatter={(v: number) => (v === 0 ? "0" : `${v} USD`)} />
          <ChartTooltip
            cursor={false}
            content={
              <ChartTooltipContent
                labelFormatter={(_, payload) => {
                  const row = payload?.[0]?.payload as (typeof data)[number] | undefined;
                  return row ? `${longMonth(row.month)} · ${row.pages} trang` : "";
                }}
                formatter={(value) => <span className="font-mono">{usd(Number(value))}</span>}
                hideIndicator
              />
            }
          />
          <Bar dataKey="usd" fill="var(--color-usd)" radius={4} maxBarSize={96}>
            <LabelList dataKey="value" position="top" offset={6} className="fill-foreground font-mono" fontSize={11} />
          </Bar>
        </BarChart>
      </ChartContainer>
      <Collapsible>
        <CollapsibleTrigger render={<Button variant="ghost" size="sm" className="group/table" />}>
          Xem bảng số
          <ChevronDown className="transition-transform group-data-[panel-open]/table:rotate-180" />
        </CollapsibleTrigger>
        <CollapsibleContent>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Tháng</TableHead>
                <TableHead className="text-right">Chi phí</TableHead>
                <TableHead className="text-right">Số trang</TableHead>
                <TableHead className="text-right">Số bài</TableHead>
                <TableHead className="text-right">Mỗi trang</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody className="font-mono">
              {months.map((m) => (
                <TableRow key={m.month}>
                  <TableCell className="font-sans">{longMonth(m.month)}</TableCell>
                  <TableCell className="text-right">{m.usd === 0 && m.planRuns > 0 ? "theo gói" : usd(m.usd)}</TableCell>
                  <TableCell className="text-right">{m.pages}</TableCell>
                  <TableCell className="text-right">{m.docs}</TableCell>
                  <TableCell className="text-right">{m.usdPerPage === null ? "—" : usdPerPage(m.usdPerPage)}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </CollapsibleContent>
      </Collapsible>
    </div>
  );
}
