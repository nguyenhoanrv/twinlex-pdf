import { cn } from "cn";
import { CalendarDays, ChevronDown, Cpu } from "lucide-react";
import { type ReactNode, useId } from "react";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { formatDate } from "../../state/library";
import { formatDuration, formatUsd } from "../../state/run-cost";
import { PASS_COLORS } from "../../state/run-stats";
import { planText } from "../../translate/plans";
import { type PassFigures, type RunRow, type TranslationReport, tokensOf } from "./report-data";

const number = new Intl.NumberFormat("vi-VN");
const percent = new Intl.NumberFormat("vi-VN", { style: "percent", maximumFractionDigits: 1 });
const capitalize = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** A white card of the tab; `title` names the region. */
export function ReportCard({ title, aside, children }: { title: string; aside?: ReactNode; children: ReactNode }) {
  const id = useId();
  return (
    <section className="flex flex-col gap-3 rounded-lg bg-card p-3 text-card-foreground shadow-raised" aria-labelledby={id}>
      <div className="flex items-baseline justify-between gap-2">
        <h3 id={id} className="text-[13px] font-semibold">
          {title}
        </h3>
        {aside && <span className="shrink-0 text-xs text-muted-foreground">{aside}</span>}
      </div>
      {children}
    </section>
  );
}

/** What the translation cost, how long it ran, which model and when. */
export function CostCard({ report, date }: { report: TranslationReport; date: string }) {
  const { totalUsd, planRuns, unpricedRuns, seconds, tokens, models, runs } = report;
  const onPlan = totalUsd === null && planRuns > 0 && unpricedRuns === 0;
  const notes = [
    onPlan && "Đã gồm trong gói, không tính tiền riêng.",
    totalUsd !== null && "Ước tính theo giá nhà cung cấp báo.",
    totalUsd === null && !onPlan && "Nhà cung cấp không báo giá.",
    totalUsd !== null && unpricedRuns > 0 && `${unpricedRuns} lần chạy không biết giá, chưa cộng vào.`,
    !onPlan && planRuns > 0 && `${planRuns} lần chạy dùng gói, không tính tiền.`,
  ].filter(Boolean);
  return (
    <ReportCard title="Chi phí" aside={runs.length > 1 ? `${runs.length} lần chạy` : undefined}>
      <div>
        <p className="text-2xl leading-tight font-semibold tracking-tight">
          {onPlan ? capitalize(planText(report.model)) : totalUsd === null ? "Chưa rõ giá" : formatUsd(totalUsd)}
        </p>
        <p className="mt-1 text-xs text-muted-foreground">{notes.join(" ")}</p>
      </div>
      <dl className="grid grid-cols-[minmax(0,1fr)_minmax(33%,auto)] gap-3 border-t pt-3">
        <Tile label="Thời gian chạy" value={seconds === null ? "—" : formatDuration(seconds)} />
        <Tile label="Số token" value={tokens > 0 ? number.format(tokens) : "—"} />
      </dl>
      <ul className="grid gap-1.5 border-t pt-3 text-xs text-muted-foreground">
        {models.length > 0 && (
          <li className="flex gap-2">
            <Cpu className="mt-px size-3.5 shrink-0" aria-label="Model" />
            <span className="min-w-0 break-words">{models.join(", ")}</span>
          </li>
        )}
        <li className="flex gap-2">
          <CalendarDays className="mt-px size-3.5 shrink-0" aria-label="Ngày dịch" />
          {formatDate(date)}
        </li>
      </ul>
    </ReportCard>
  );
}

function Tile({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="mt-0.5 text-[15px] leading-snug font-semibold">{value}</dd>
    </div>
  );
}

/** The three passes: one bar split by share, then a row for each. */
export function PassesCard({ report }: { report: TranslationReport }) {
  const { passes, shareOf, reviewOff } = report;
  const ran = passes.filter((p) => p.share > 0);
  return (
    <ReportCard title="Các lượt dịch" aside={ran.length > 0 ? (shareOf === "usd" ? "chia theo tiền" : "chia theo token") : undefined}>
      {ran.length > 0 && (
        <div className="flex h-2 gap-0.5" role="img" aria-label={ran.map((p) => `${p.label} ${percent.format(p.share)}`).join(", ")}>
          {ran.map((p) => (
            <span
              key={p.pass}
              title={`${p.label}: ${percent.format(p.share)}`}
              className="min-w-1 first:rounded-l-full last:rounded-r-full"
              style={{ flex: `${p.share} 1 0`, background: PASS_COLORS[p.pass] }}
            />
          ))}
        </div>
      )}
      <ul className="grid gap-2.5" aria-label="Các lượt dịch">
        {passes.map((p) => (
          <PassRow key={p.pass} pass={p} byMoney={shareOf === "usd"} off={p.pass === "review" && reviewOff} />
        ))}
      </ul>
    </ReportCard>
  );
}

function PassRow({ pass, byMoney, off }: { pass: PassFigures; byMoney: boolean; off: boolean }) {
  const ran = pass.calls > 0;
  const facts = [
    `${number.format(pass.promptTokens)} vào`,
    `${number.format(pass.completionTokens)} ra`,
    `${number.format(pass.calls)} lần gọi`,
    !byMoney && pass.usd > 0 && formatUsd(pass.usd),
  ].filter(Boolean);
  return (
    <li className="grid grid-cols-[10px_minmax(0,1fr)_auto] items-baseline gap-x-2 text-sm">
      <span
        className={cn("size-2.5 rounded-[3px]", !ran && "border border-line-strong")}
        style={ran ? { background: PASS_COLORS[pass.pass] } : undefined}
        aria-hidden
      />
      <span className={cn(!ran && "text-muted-foreground")}>{pass.label}</span>
      <span className={cn("text-right tabular-nums", ran ? "font-medium" : "text-muted-foreground")}>
        {!ran ? (off ? "đã tắt" : "bỏ qua") : byMoney ? formatUsd(pass.usd) : `${number.format(tokensOf(pass))} token`}
      </span>
      {ran && <span className="col-span-2 col-start-2 text-xs text-muted-foreground tabular-nums">{facts.join(" · ")}</span>}
    </li>
  );
}

/** How much the review pass had to fix. Not shown when the pass is off: its row in "Các lượt dịch" already says so. */
export function ReviewCard({ report, onOpenReview }: { report: TranslationReport; onOpenReview?(): void }) {
  const { reviewed, changed, reviewRejected } = report;
  const rate = reviewed && changed !== null ? changed / reviewed : 0;
  return (
    <ReportCard title="Lượt soát đã sửa" aside={reviewed ? percent.format(rate) : undefined}>
      {reviewed === null || changed === null ? (
        <p className="text-sm text-muted-foreground">Bản dịch này không ghi số đoạn lượt soát đã soát.</p>
      ) : (
        <div className="grid gap-2">
          <p className="text-sm text-muted-foreground">
            <b className="text-xl font-semibold tracking-tight text-foreground">{number.format(changed)}</b> trên {number.format(reviewed)}{" "}
            đoạn đã soát
          </p>
          <div className="h-2 overflow-hidden rounded-full bg-muted" aria-hidden>
            <div className="h-full rounded-full" style={{ width: `${rate * 100}%`, background: PASS_COLORS.review }} />
          </div>
          {reviewRejected > 0 && (
            <p className="text-xs text-muted-foreground">{number.format(reviewRejected)} đoạn bị chốt chặn từ chối, giữ bản nháp.</p>
          )}
        </div>
      )}
      {onOpenReview && (
        <Button variant="outline" size="sm" className="self-start" onClick={onOpenReview}>
          Xem các chỗ sửa
        </Button>
      )}
    </ReportCard>
  );
}

/** Where the paragraphs of the latest run came from. */
export function SourcesCard({ sources, many }: { sources: NonNullable<TranslationReport["sources"]>; many: boolean }) {
  const items: [string, number][] = [
    ["AI dịch mới", sources.llm_items],
    ["Dùng lại", sources.memory],
    ["Sửa tay", sources.override],
  ];
  return (
    <ReportCard title="Nguồn đoạn dịch" aside={many ? "lần gần nhất" : undefined}>
      <dl className="grid grid-cols-3 gap-2">
        {items.map(([label, n]) => (
          <div key={label} className="flex flex-col-reverse justify-end">
            <dt className="text-xs text-muted-foreground">{label}</dt>
            <dd className={cn("text-xl leading-tight font-semibold tracking-tight", n === 0 && "text-muted-foreground")}>
              {number.format(n)}
            </dd>
          </div>
        ))}
      </dl>
    </ReportCard>
  );
}

const KIND_LABELS: Record<RunRow["kind"], string> = { translate: "Dịch", append: "Dịch thêm", rebuild: "Dựng lại" };
const STATUS_LABELS: Record<RunRow["status"], string | null> = { ok: null, error: "bị lỗi", cancelled: "đã hủy" };

/** Time of each step and the list of runs, closed until asked for. */
export function DetailsCard({ report }: { report: TranslationReport }) {
  const { steps, runs } = report;
  if (steps.length === 0 && runs.length < 2) return null;
  return (
    <Collapsible className="rounded-lg bg-card text-card-foreground shadow-raised">
      <CollapsibleTrigger className="group flex w-full items-center justify-between rounded-lg p-3 text-[13px] font-semibold outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset">
        {runs.length > 1 ? "Từng bước và từng lần chạy" : "Thời gian từng bước"}
        <ChevronDown className="size-3.5 transition-transform group-data-[panel-open]:rotate-180 motion-reduce:transition-none" />
      </CollapsibleTrigger>
      <CollapsibleContent className="grid gap-3 px-3 pt-1 pb-3 text-sm">
        {steps.length > 0 && (
          <dl className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-3 gap-y-1.5" aria-label="Thời gian từng bước">
            {steps.map((s) => (
              <div key={s.label} className="contents">
                <dt className="text-muted-foreground">{s.label}</dt>
                <dd className="text-right font-medium tabular-nums">{formatDuration(s.seconds)}</dd>
              </div>
            ))}
          </dl>
        )}
        {runs.length > 1 && (
          <ul className={cn("grid gap-2.5", steps.length > 0 && "border-t pt-3")} aria-label="Các lần chạy">
            {runs.map((r) => (
              <li key={r.id} className="grid grid-cols-[minmax(0,1fr)_auto] gap-x-3">
                <span>
                  {KIND_LABELS[r.kind]}
                  {r.pages && ` trang ${r.pages}`}
                  {STATUS_LABELS[r.status] && <span className="text-warning"> · {STATUS_LABELS[r.status]}</span>}
                </span>
                <span className="text-right font-medium tabular-nums">
                  {r.usd !== null ? formatUsd(r.usd) : r.plan ? "theo gói" : "chưa rõ giá"}
                </span>
                <span className="text-xs text-muted-foreground">{formatDate(r.date)}</span>
                <span className="text-right text-xs text-muted-foreground tabular-nums">
                  {r.seconds === null ? "" : formatDuration(r.seconds)}
                </span>
              </li>
            ))}
          </ul>
        )}
      </CollapsibleContent>
    </Collapsible>
  );
}
