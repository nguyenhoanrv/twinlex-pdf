import { type FormEvent, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { DocView } from "../library/library-model";
import { wholeDoc } from "../pdf/page-set";
import type { BatchItem } from "../state/controller";
import type { ModelContext } from "../state/settings";
import type { AppState, Settings } from "../state/store";
import type { EnvCheck } from "../translate/client";
import { type Estimate, estimate as estimateOf } from "../translate/estimate";
import type { RunRecord } from "../translate/sidecar";
import { SOURCE_NAMES } from "../translate/source-lang";
import type { CountPdf, PdfChars } from "./pdf-chars";
import {
  BlockerAlert,
  defaultChoice,
  EstimateStats,
  type EstimateView,
  effectiveSource,
  estimateCost,
  estimateTime,
  modelInUse,
  QueueAlert,
  type RunChoice,
  RunSwitches,
  SourceLangField,
  startBlocker,
} from "./translate-parts";

interface Props {
  open: boolean;
  /** Documents selected in the Library. */
  docs: readonly DocView[];
  settings: Settings;
  envCheck: EnvCheck | null;
  core: AppState["core"];
  /** The managed model file's path (the only configuration that counts). */
  modelContext: ModelContext;
  history: readonly RunRecord[];
  queueBusy?: boolean;
  /** Count the characters of each page of a PDF that is not open. */
  countPdf: CountPdf;
  onOpenSettings(): void;
  onStart(items: BatchItem[], choice: RunChoice): void;
  onClose(): void;
}

/** Why a document is left out of the batch translation; null means it can be translated (whole document). */
export function batchSkip(doc: DocView): string | null {
  switch (doc.status) {
    case "done":
    case "partial":
      return "Đã dịch. Mở bài để dịch thêm hoặc dịch lại.";
    case "waiting":
    case "running":
      return "Trong hàng đợi.";
    case "missing_pdf":
      return "Không thấy file gốc.";
    default:
      return null;
  }
}

type Count = { status: "counting" } | { status: "ok"; value: PdfChars } | { status: "error"; message: string };

/**
 * Batch Translate dialog: several documents selected in the Library, each translated as a whole document with the same choices. Lists each document with its estimate and the total; documents already
 * translated, in the queue, with a missing file or unreadable for the estimate get a stated reason and are not enqueued.
 */
export function BatchTranslateDialog({
  open,
  docs,
  settings,
  envCheck,
  core,
  modelContext,
  history,
  queueBusy = false,
  countPdf,
  onOpenSettings,
  onStart,
  onClose,
}: Props) {
  const [choice, setChoice] = useState<RunChoice>(defaultChoice(!settings.noReview));
  const [counts, setCounts] = useState<ReadonlyMap<string, Count>>(new Map());

  const eligible = useMemo(() => docs.filter((d) => batchSkip(d) === null).map((d) => d.recent.pdf), [docs]);
  // Each PDF is counted once per dialog opening (the component is remounted for each new selection); results arriving after the dialog is unmounted are dropped.
  const started = useRef(new Set<string>());
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  useEffect(() => {
    if (!open) return;
    const set = (pdf: string, value: Count) => mounted.current && setCounts((m) => new Map(m).set(pdf, value));
    for (const pdf of eligible) {
      if (started.current.has(pdf)) continue;
      started.current.add(pdf);
      countPdf(pdf).then(
        (value) => set(pdf, { status: "ok", value }),
        (error: unknown) => set(pdf, { status: "error", message: error instanceof Error ? error.message : String(error) }),
      );
    }
  }, [open, eligible, countPdf]);

  const model = modelInUse(settings, envCheck);
  const rows = docs.map((doc) => {
    const pdf = doc.recent.pdf;
    const skip = batchSkip(doc);
    const c = skip ? undefined : counts.get(pdf);
    // each document detects its own language from the existing character count; the shared choice only takes effect when the user changes it away from "Tự nhận"
    const lang = effectiveSource(choice.sourceLang, c?.status === "ok" ? c.value.detected : null);
    const est: Estimate | null =
      c?.status === "ok" && c.value.numPages > 0
        ? estimateOf({
            pages: wholeDoc(c.value.numPages),
            chars: (p) => c.value.chars[p - 1] ?? null,
            history,
            model,
            review: choice.review,
            sourceLang: lang,
          })
        : null;
    const reason =
      skip ??
      (c?.status === "error"
        ? `Không đọc được PDF để ước tính: ${c.message}`
        : c?.status === "ok" && !c.value.numPages
          ? "PDF không có trang nào."
          : null);
    return { doc, est, reason, counting: !reason && !est, lang: est ? lang : null };
  });
  const ready = rows.filter((r) => r.est);
  const counting = rows.some((r) => r.counting);
  const total: EstimateView | null =
    ready.length && !counting
      ? ready.reduce<EstimateView>(
          (t, { est }) => ({
            plan: t.plan,
            pages: t.pages + est!.pages,
            seconds: t.seconds + est!.seconds,
            usd: t.usd === null || est!.usd === null ? null : t.usd + est!.usd,
            rough: t.rough || est!.rough,
            imagePages: t.imagePages + est!.imagePages,
          }),
          { pages: 0, seconds: 0, usd: 0, plan: ready[0].est!.plan, rough: false, imagePages: 0 },
        )
      : null;

  const blocker = startBlocker(settings, envCheck, core, modelContext);
  const canStart = !blocker && !counting && ready.length > 0;
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (canStart)
      onStart(
        ready.map(({ doc, est }) => ({ pdf: doc.recent.pdf, estimate: est })),
        choice,
      );
  };

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-xl">
        <DialogHeader className="border-b p-4 pr-12">
          <DialogTitle>Dịch {docs.length} tài liệu</DialogTitle>
          <DialogDescription>Mỗi bài được dịch cả tài liệu với cùng lựa chọn, lần lượt trong hàng đợi.</DialogDescription>
        </DialogHeader>
        <form className="flex min-h-0 flex-auto flex-col" onSubmit={submit}>
          <div className="grid min-h-0 flex-auto gap-4 overflow-y-auto p-4" data-testid="translate-body">
            <EstimateStats pages={counting ? null : (total?.pages ?? 0)} estimate={total} />
            {counting && <p className="text-xs text-muted-foreground">Đang đếm chữ từng bài để ước tính…</p>}
            <ul className="flex flex-col divide-y rounded-lg border" aria-label="Các bài sẽ dịch">
              {rows.map(({ doc, est, reason, counting: busy, lang }) => (
                <li key={doc.recent.pdf} className="flex items-center gap-3 px-3 py-2" data-skipped={reason ? "true" : undefined}>
                  <span className="grid min-w-0 flex-1">
                    <span className="truncate font-medium" title={doc.recent.pdf}>
                      {doc.title}
                    </span>
                    {reason && <span className="text-xs text-muted-foreground">{reason}</span>}
                    {lang && (
                      <span className="text-xs text-muted-foreground" data-testid="row-source-lang">
                        {SOURCE_NAMES[lang]}
                      </span>
                    )}
                  </span>
                  {est && (
                    <span className="flex-none text-right font-mono text-xs whitespace-nowrap tabular-nums">
                      {est.pages} trang · {estimateTime(est.seconds)} · {est.plan ? `dùng gói ${est.plan}` : estimateCost(est.usd)}
                    </span>
                  )}
                  {busy && <span className="flex-none text-xs text-muted-foreground">đang ước tính…</span>}
                </li>
              ))}
            </ul>
            <SourceLangField
              choice={choice.sourceLang}
              detected={null}
              line={choice.sourceLang === "auto" ? "Mỗi bài tự nhận ngôn ngữ nguồn riêng (bản scan: khi OCR)." : undefined}
              onChange={(next) => setChoice({ ...choice, sourceLang: next })}
            />
            <RunSwitches choice={choice} onChange={setChoice} />
            <p className="text-xs text-muted-foreground">Model {model ?? "theo file cấu hình"}.</p>
            {queueBusy && <QueueAlert many />}
            {blocker && <BlockerAlert reason={blocker} onOpenSettings={onOpenSettings} />}
          </div>
          <DialogFooter className="m-0 rounded-b-xl">
            <Button type="button" variant="ghost" className="sm:mr-auto" onClick={onOpenSettings}>
              Đổi model…
            </Button>
            <Button type="button" variant="outline" onClick={onClose}>
              Hủy
            </Button>
            <Button type="submit" disabled={!canStart}>
              {ready.length > 1 ? `Bắt đầu dịch ${ready.length} bài` : "Bắt đầu dịch"}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
