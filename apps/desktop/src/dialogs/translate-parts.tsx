// Parts shared by the Translate dialog (single document) and the batch Translate dialog (several documents): the three estimate tiles, the two run switches, the reason the Start button is locked.
import { Clock, TriangleAlert } from "lucide-react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Field, FieldContent, FieldDescription, FieldLabel } from "@/components/ui/field";
import { Switch } from "@/components/ui/switch";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { formatUsd } from "../library/library-model";
import { formatDuration } from "../state/run-cost";
import { type ModelContext, type NoticeSettings, settingsNotices } from "../state/settings";
import type { AppState, Settings } from "../state/store";
import type { EnvCheck } from "../translate/client";
import { type Estimate, ROUGH_NOTE } from "../translate/estimate";
import { type Detection, isSourceChoice, SOURCE_NAMES, type SourceChoice, type SourceLang } from "../translate/source-lang";

/** The part of the estimate the three tiles need (the batch dialog adds several estimates into one). */
export type EstimateView = Pick<Estimate, "pages" | "usd" | "plan" | "seconds" | "rough" | "imagePages">;

/** Estimated time, rounded to the minute. */
export const estimateTime = (seconds: number): string =>
  seconds < 90 ? "dưới 2 phút" : `~${formatDuration(Math.round(seconds / 60) * 60)}`;
/** Estimated cost; null means the provider reported no price on the runs used as coefficients. */
export const estimateCost = (usd: number | null): string =>
  usd === null ? "chưa biết giá" : usd < 0.01 ? "dưới 0,01 USD" : `~${formatUsd(usd)}`;

function Stat({ value, label }: { value: string; label: string }) {
  return (
    <Card className="gap-0.5 rounded-lg bg-muted p-3 ring-0">
      <b className="font-mono text-xl leading-tight font-bold tracking-tight whitespace-nowrap tabular-nums">{value}</b>
      <span className="text-xs text-muted-foreground">{label}</span>
    </Card>
  );
}

/**
 * Three figures: pages to translate, estimated time and cost (`estimate.ts`). `estimate` null means characters are still being counted; `pages` null means the page count
 * cannot be computed yet (invalid page field, document not loaded). Rough estimates and image pages get a note underneath.
 */
export function EstimateStats({ pages, estimate }: { pages: number | null; estimate: EstimateView | null }) {
  const busy = pages !== null && pages > 0 && estimate === null;
  const time = pages === null || pages === 0 ? "—" : estimate ? estimateTime(estimate.seconds) : "…";
  const cost = pages === null || pages === 0 ? "—" : estimate ? estimateCost(estimate.usd) : "…";
  const notes = [
    busy ? "Đang đếm chữ để ước tính…" : null,
    estimate?.rough ? `Đây là ${ROUGH_NOTE}.` : null,
    estimate?.imagePages ? `Có ${estimate.imagePages} trang ảnh, tính thô.` : null,
  ].filter(Boolean);
  return (
    <div className="grid gap-2" aria-live="polite">
      <div className="grid grid-cols-3 gap-2 max-[900px]:grid-cols-2" role="group" aria-label="Ước tính">
        <Stat value={pages === null ? "—" : String(pages)} label="trang sẽ dịch" />
        <Stat value={time} label="thời gian ước tính" />
        {estimate?.plan && pages ? (
          <Stat value="theo gói" label={`dùng gói ${estimate.plan}`} />
        ) : (
          <Stat value={cost} label="chi phí ước tính" />
        )}
      </div>
      {notes.length > 0 && (
        <p className="text-xs text-muted-foreground" data-testid="estimate-note">
          {notes.join(" ")}
        </p>
      )}
    </div>
  );
}

/** Choices for one translation; not saved to Settings. */
export interface RunChoice {
  review: boolean;
  fresh: boolean;
  /** Source language: `auto` lets the core detect it (the app only guesses for display). */
  sourceLang: SourceChoice;
}

/** Default choices of the Translate dialog. */
export const defaultChoice = (review: boolean): RunChoice => ({ review, fresh: false, sourceLang: "auto" });

/** Source language used for the estimate: the user's manual choice, else what was guessed, else English. */
export const effectiveSource = (choice: SourceChoice, detected: Detection | null): SourceLang =>
  choice !== "auto" ? choice : (detected?.lang ?? "en");

/** Line saying what the source language is taken to be and why, for the dialog's language field. */
export function sourceLangLine(choice: SourceChoice, detected: Detection | null, locked: SourceLang | null): string {
  if (locked) return `Ngôn ngữ nguồn: ${SOURCE_NAMES[locked]} (theo bản dịch đã có)`;
  if (choice !== "auto") return `Ngôn ngữ nguồn: ${SOURCE_NAMES[choice]} (bạn chọn)`;
  if (detected?.lang) return `Ngôn ngữ nguồn: ${SOURCE_NAMES[detected.lang]} (tự nhận)`;
  if (detected?.ambiguousCjk) return "Ngôn ngữ nguồn: chưa rõ (nhiều chữ Hán, ít kana). Hãy chọn tay nếu là tiếng Nhật.";
  if (detected && detected.letters > 0) return "Ngôn ngữ nguồn: chưa đủ chữ để đoán, lõi sẽ tự nhận khi dịch";
  return "Ngôn ngữ nguồn: tự nhận khi OCR";
}

/**
 * Source language field: a status line and three options Tự nhận / Tiếng Anh / Tiếng Nhật (Auto-detect / English / Japanese). `locked` is the language of the existing translation (append and rebuild
 * always use it): only the line is shown, no choice. The core detects again at run time and the core's result is final.
 */
export function SourceLangField({
  choice,
  detected,
  locked = null,
  line,
  onChange,
}: {
  choice: SourceChoice;
  detected: Detection | null;
  locked?: SourceLang | null;
  line?: string;
  onChange(next: SourceChoice): void;
}) {
  return (
    <Field data-testid="source-lang">
      <FieldLabel>Ngôn ngữ nguồn</FieldLabel>
      {!locked && (
        <ToggleGroup
          aria-label="Ngôn ngữ nguồn"
          value={[choice]}
          onValueChange={(value: unknown[]) => {
            const next = value[0];
            if (isSourceChoice(next)) onChange(next);
          }}
          variant="outline"
          size="sm"
          spacing={0}
        >
          <ToggleGroupItem value="auto">Tự nhận</ToggleGroupItem>
          <ToggleGroupItem value="en">Tiếng Anh</ToggleGroupItem>
          <ToggleGroupItem value="ja">Tiếng Nhật</ToggleGroupItem>
        </ToggleGroup>
      )}
      <FieldDescription data-testid="source-lang-line">{line ?? sourceLangLine(choice, detected, locked)}</FieldDescription>
    </Field>
  );
}

/** Switches of one run: review the translation; retranslate from scratch (only `showFresh`: a first translation of a document, where it drops the cached
 * translations and extracts the glossary again); "Dịch lại bằng câu mới" (only when `newSentences` is given: pages translated again call the LLM instead of
 * reusing the saved sentences). */
export function RunSwitches({
  choice,
  onChange,
  showFresh = true,
  newSentences,
}: {
  choice: RunChoice;
  onChange(next: RunChoice): void;
  showFresh?: boolean;
  newSentences?: { checked: boolean; onChange(next: boolean): void };
}) {
  return (
    <div className="grid gap-3 rounded-lg border p-3">
      <Field orientation="horizontal">
        <FieldContent>
          <FieldLabel htmlFor="run-review">Soát lại bản dịch</FieldLabel>
          <FieldDescription>
            Gọi model thêm một lượt để đọc lại từng đoạn. Chậm và tốn gần gấp đôi, thường chỉ sửa vài chỗ.
          </FieldDescription>
        </FieldContent>
        <Switch id="run-review" checked={choice.review} onCheckedChange={(review) => onChange({ ...choice, review })} />
      </Field>
      {showFresh && (
        <Field orientation="horizontal">
          <FieldContent>
            <FieldLabel htmlFor="run-fresh">Dịch lại từ đầu</FieldLabel>
            <FieldDescription>Bỏ qua bản dịch đã lưu tạm và rút lại bảng thuật ngữ.</FieldDescription>
          </FieldContent>
          <Switch id="run-fresh" checked={choice.fresh} onCheckedChange={(fresh) => onChange({ ...choice, fresh })} />
        </Field>
      )}
      {newSentences && (
        <Field orientation="horizontal">
          <FieldContent>
            <FieldLabel htmlFor="run-new-sentences">Dịch lại bằng câu mới</FieldLabel>
            <FieldDescription>
              Gửi lại các đoạn của trang dịch lại cho model. Tắt thì dàn lại trang bằng câu đã lưu, gần như không tốn tiền.
            </FieldDescription>
          </FieldContent>
          <Switch id="run-new-sentences" checked={newSentences.checked} onCheckedChange={newSentences.onChange} />
        </Field>
      )}
    </div>
  );
}

/** Why translation cannot start (core missing, config file or key missing, invalid model syntax), or null. `context` names the managed model file. */
export function startBlocker(
  settings: NoticeSettings,
  envCheck: EnvCheck | null,
  core: AppState["core"],
  context: ModelContext,
): string | null {
  if (core.status === "missing") return "Chưa tìm thấy lõi dịch twinlex. Cài lõi hoặc chọn đường dẫn tới lõi trong Cài đặt.";
  return settingsNotices(settings, envCheck, context).find((n) => n.level === "error")?.text ?? null;
}

/** Reason the Start button is locked, with "Mở Cài đặt". */
export function BlockerAlert({ reason, onOpenSettings }: { reason: string; onOpenSettings(): void }) {
  return (
    <Alert variant="destructive">
      <TriangleAlert />
      <AlertDescription className="flex flex-col items-start gap-2">
        <span>{reason}</span>
        <Button type="button" variant="outline" size="sm" onClick={onOpenSettings}>
          Mở Cài đặt
        </Button>
      </AlertDescription>
    </Alert>
  );
}

/** Another document is translating: this translation goes into the queue. */
export function QueueAlert({ many = false }: { many?: boolean }) {
  return (
    <Alert>
      <Clock />
      <AlertDescription>
        {many
          ? "Một tài liệu khác đang dịch. Các bài này sẽ vào hàng đợi và tự chạy khi tới lượt."
          : "Một tài liệu khác đang dịch. Tài liệu này sẽ vào hàng đợi và tự chạy khi tới lượt."}
      </AlertDescription>
    </Alert>
  );
}

/** Model that will be used: the Settings model field, otherwise the model the core reports from the config file. */
export const modelInUse = (settings: Pick<Settings, "model">, envCheck: EnvCheck | null): string | null =>
  settings.model.trim() || envCheck?.model || null;
