import { ChevronDown } from "lucide-react";
import { type FormEvent, type KeyboardEvent, useEffect, useMemo, useRef, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { type Chapter, chapterOf, chapterSet, chapterStatus } from "../pdf/chapters";
import { count, intersect, isEmpty, minus, type PageSet, toSpec, union, wholeDoc } from "../pdf/page-set";
import type { ModelContext } from "../state/settings";
import type { AppState, Settings, Translation } from "../state/store";
import type { EnvCheck, RetranslateMode } from "../translate/client";
import { type Estimate, estimate as estimateOf } from "../translate/estimate";
import type { RunRecord } from "../translate/sidecar";
import { sourceLangOf } from "../translate/source-lang";
import { readPageInput } from "./page-input";
import {
  BlockerAlert,
  defaultChoice,
  EstimateStats,
  effectiveSource,
  modelInUse,
  QueueAlert,
  type RunChoice,
  RunSwitches,
  SourceLangField,
  startBlocker,
} from "./translate-parts";
import type { BookView } from "./use-book-plan";

/** What a preselected page selects: the chapter containing it, or the page alone. */
export type PreselectScope = "chapter" | "page";

/** A translation the user has chosen in the dialog. */
export interface TranslateRequest {
  /** Page range; null means the whole document. */
  pages: string | null;
  /** true: translate the `pages` pages (into the existing translation, or a first translation of just those pages); false: translate the whole document. */
  append: boolean;
  numPages: number;
  estimate: Estimate | null;
  choice: RunChoice;
  /** With `append`: how the already translated pages of `pages` are translated again; null leaves them alone. */
  retranslate?: RetranslateMode | null;
}

interface Props {
  open: boolean;
  /** File name of the open document. */
  fileName: string;
  settings: Settings;
  envCheck: EnvCheck | null;
  core: AppState["core"];
  /** The managed model file's path (the only configuration that counts). */
  modelContext: ModelContext;
  /** The Library's run log (estimate coefficients). */
  history: readonly RunRecord[];
  translation: Translation | null;
  /** Chapters, sets of translated and pending pages, and character counts of the open document. */
  book: BookView;
  /** Preselected page when the dialog is opened from the "chưa dịch" banner: the chapter containing it is preselected (without a table of contents it is filled into the page field). */
  preselectPage?: number | null;
  /** "page": the preselected page alone is filled into the page field (right-click on a page), not replaced by its chapter. */
  preselectScope?: PreselectScope;
  /** Another document is translating: this translation goes into the queue. */
  queueBusy?: boolean;
  onOpenSettings(): void;
  onStart(request: TranslateRequest): void;
  onClose(): void;
}

type RowStatus = "done" | "queued" | "partial" | "none";

/** Flatten the chapter tree into a list (both top level and children). */
const flatten = (chapters: Chapter[]): Chapter[] => chapters.flatMap((c) => [c, ...flatten(c.children)]);
const range = (c: Chapter) => (c.start === c.end ? `tr. ${c.start}` : `tr. ${c.start}–${c.end}`);

const ROW_BADGE: Record<Exclude<RowStatus, "none">, string> = { done: "Đã dịch", queued: "Trong hàng đợi", partial: "Dịch một phần" };

/** Do not capture Enter when focus is on a button or a select (Enter presses them); input fields submit the form themselves. */
const OWNS_ENTER = "button, a, input, textarea, select, [role=switch], [role=checkbox], [role=radio], [contenteditable=true]";

/** "5–8, 31" for display. */
const pretty = (set: PageSet, numPages: number) => (toSpec(set, numPages) ?? "").replace(/-/g, "–").replace(/,/g, ", ");

/**
 * Translate dialog of the open document: the only way to start a paid translation. One way to choose pages (chapters and a page field); the dialog splits
 * the choice into pages translated for the first time and already translated pages translated again, and says so. Nothing chosen means every page not yet
 * translated, never a page already translated. The estimate tiles update with the choice and the switches; the page field is validated on blur. The
 * switches only apply to this run and are not saved to Settings.
 * The dialog's state is kept when it is closed temporarily to open Settings ("Đổi model…") and then comes back; for a new dialog the caller remounts the component.
 */
export function TranslateDialog({
  open,
  fileName,
  settings,
  envCheck,
  core,
  modelContext,
  history,
  translation,
  book,
  preselectPage = null,
  preselectScope = "chapter",
  queueBusy = false,
  onOpenSettings,
  onStart,
  onClose,
}: Props) {
  const { numPages, chapters, translated, queued, request, chars, version, detected } = book;
  // A translation without a paragraph map (it failed, or predates it) has no translation memory to splice pages into: it can only be
  // translated again as a whole, the old way.
  const legacy = translation !== null && (!!translation.result.paragraph_map_error || translation.result.paragraph_count == null);
  const hasTranslation = translation !== null && !legacy;

  const [chosen, setChosen] = useState<ReadonlySet<string>>(new Set());
  const [text, setText] = useState(preselectPage === null ? "" : String(preselectPage));
  const [showError, setShowError] = useState(false);
  const [choice, setChoice] = useState<RunChoice>(defaultChoice(!settings.noReview));
  const [newSentences, setNewSentences] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  // The table of contents loads after the dialog opens: select the chapter containing the preselected page (or its untranslated pages),
  // replacing the page number that was filled in.
  const preselected = useRef(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `translated` and `queued` are read once, when the table of contents arrives
  useEffect(() => {
    if (preselected.current || preselectPage === null || preselectScope === "page" || !chapters.length) return;
    preselected.current = true;
    const chapter = chapterOf(chapters, preselectPage);
    if (!chapter) return;
    // A chapter translated in part: choose only its untranslated pages, never translate pages again unasked.
    const rest = minus(chapterSet(chapter), union(translated, queued));
    const partial = !isEmpty(rest) && count(rest) < count(chapterSet(chapter));
    if (!partial) setChosen(new Set([chapter.id]));
    setText((t) => (t !== String(preselectPage) ? t : partial ? (toSpec(rest, numPages) ?? "") : ""));
  }, [chapters, preselectPage, preselectScope]);

  const all = useMemo(() => flatten(chapters), [chapters]);
  const typed = useMemo(() => readPageInput(text, numPages), [text, numPages]);
  const done = useMemo(() => union(translated, queued), [translated, queued]);
  const selection = useMemo(
    () => all.filter((c) => chosen.has(c.id)).reduce<PageSet>((acc, c) => union(acc, chapterSet(c)), typed.set),
    [all, chosen, typed.set],
  );

  // Nothing chosen: every page neither translated nor pending (the whole document on a first translation). Already translated pages are only translated again when chosen.
  const wholeFirst = !hasTranslation && isEmpty(selection) && isEmpty(queued);
  const fresh = useMemo<PageSet>(
    () => (numPages ? minus(isEmpty(selection) ? wholeDoc(numPages) : selection, done) : []),
    [numPages, selection, done],
  );
  const redo = useMemo<PageSet>(
    () => (hasTranslation ? minus(intersect(selection, translated), queued) : []),
    [hasTranslation, selection, translated, queued],
  );
  const pages = useMemo(() => (legacy ? translated : union(fresh, redo)), [legacy, translated, fresh, redo]);
  const mode: RetranslateMode | null = isEmpty(redo) ? null : newSentences ? "fresh" : "reuse";

  useEffect(() => {
    if (open && numPages) request(pages);
  }, [open, numPages, pages, request]);

  const model = modelInUse(settings, envCheck);
  // Adding to a translation uses its language (the core does not detect it again); a first translation follows the choice or what was guessed.
  const locked = translation && !legacy ? sourceLangOf(translation.result) : null;
  const sourceLang = locked ?? effectiveSource(choice.sourceLang, detected);
  const estimate = useMemo(
    () =>
      numPages && !isEmpty(pages)
        ? estimateOf({ pages, chars, history, model, review: choice.review, sourceLang, freePages: mode === "reuse" ? redo : undefined })
        : null,
    // `version` changes when more character counts arrive
    [pages, redo, mode, chars, version, history, model, choice.review, numPages, sourceLang],
  );

  const blocker = startBlocker(settings, envCheck, core, modelContext);
  const inputError = legacy ? null : typed.error;
  const n = count(pages);
  const ready = numPages > 0 && n > 0 && !inputError && !blocker;

  const submit = () => {
    if (inputError) {
      setShowError(true);
      input.current?.focus();
      return;
    }
    if (!ready) return;
    if (legacy) onStart({ pages: translation?.result.pages ?? null, append: false, numPages, estimate, choice });
    else if (wholeFirst) onStart({ pages: null, append: false, numPages, estimate, choice });
    else onStart({ pages: toSpec(pages, numPages) ?? `1-${numPages}`, append: true, numPages, estimate, choice, retranslate: mode });
  };
  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    submit();
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== "Enter" || e.nativeEvent.isComposing || e.shiftKey || e.metaKey || e.ctrlKey || e.altKey) return;
    if ((e.target as HTMLElement).closest(OWNS_ENTER)) return;
    e.preventDefault();
    submit();
  };
  const pick = (spec: string) => {
    setChosen(new Set());
    setText(spec);
    setShowError(false);
  };

  const toggle = (c: Chapter) =>
    setChosen((prev) => {
      const next = new Set(prev);
      if (next.has(c.id)) next.delete(c.id);
      else next.add(c.id);
      return next;
    });
  const rowStatus = (c: Chapter): RowStatus => {
    if (chapterStatus(c, translated) === "done") return "done";
    const s = chapterStatus(c, done);
    return s === "done" ? "queued" : s;
  };
  const row = (c: Chapter) => {
    const status = rowStatus(c);
    const locked = status === "queued";
    const id = `chapter-${c.id}`;
    return (
      <li key={c.id} data-status={status} className="flex flex-col gap-1">
        <div className="flex items-center gap-2">
          <Checkbox id={id} checked={chosen.has(c.id) || locked} disabled={locked} onCheckedChange={() => toggle(c)} />
          <Label htmlFor={id} className="flex min-w-0 flex-1 items-center gap-2 font-normal">
            <span className="truncate">{c.title}</span>
            <span className="flex-none text-xs text-muted-foreground">{range(c)}</span>
            {status !== "none" && (
              <Badge variant="secondary" className="ml-auto flex-none">
                {ROW_BADGE[status]}
              </Badge>
            )}
          </Label>
        </div>
        {c.children.length > 0 && (
          <Collapsible className="ml-6">
            <CollapsibleTrigger render={<Button type="button" variant="ghost" size="xs" />}>
              <ChevronDown />
              {c.children.length} mục con
            </CollapsibleTrigger>
            <CollapsibleContent keepMounted>
              <ul className="mt-1 flex flex-col gap-1">{c.children.map(row)}</ul>
            </CollapsibleContent>
          </Collapsible>
        )}
      </li>
    );
  };

  const allDone = numPages > 0 && isEmpty(minus(wholeDoc(numPages), translated));
  const nothing = numPages > 0 && n === 0 && !inputError;

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogContent className="flex max-h-[calc(100dvh-2rem)] flex-col gap-0 overflow-hidden p-0 sm:max-w-xl" onKeyDown={onKeyDown}>
        <DialogHeader className="border-b p-4 pr-12">
          <DialogTitle>Dịch tài liệu</DialogTitle>
          <DialogDescription className="truncate">{numPages ? `${fileName} · ${numPages} trang` : fileName}</DialogDescription>
        </DialogHeader>
        <form className="flex min-h-0 flex-auto flex-col" onSubmit={onSubmit} noValidate>
          <div className="grid min-h-0 flex-auto gap-4 overflow-y-auto p-4" data-testid="translate-body">
            <EstimateStats pages={inputError ? null : numPages ? n : null} estimate={inputError ? null : estimate} />

            {legacy && (
              <p className="text-sm text-muted-foreground" data-testid="translate-legacy">
                Bản dịch này chưa có bản đồ đoạn nên không dịch thêm hay dịch lại từng trang được. Dịch lại cả phần đã dịch để có bản đồ
                đoạn, rồi chọn trang như bình thường.
              </p>
            )}

            {!legacy && chapters.length > 0 && (
              <Field>
                <FieldLabel>Chương</FieldLabel>
                <ul className="flex max-h-60 flex-col gap-1 overflow-y-auto rounded-md border p-2" aria-label="Chương của tài liệu">
                  {chapters.map(row)}
                </ul>
              </Field>
            )}

            {!legacy && (
              <Field data-invalid={(showError && !!inputError) || undefined}>
                <FieldLabel htmlFor="translate-pages">{chapters.length ? "Thêm trang gõ tay" : "Trang cần dịch"}</FieldLabel>
                <Input
                  ref={input}
                  id="translate-pages"
                  placeholder="Ví dụ 1-3, 7"
                  inputMode="numeric"
                  autoComplete="off"
                  value={text}
                  aria-invalid={(showError && !!inputError) || undefined}
                  aria-describedby="translate-pages-help"
                  onChange={(e) => setText(e.target.value)}
                  onBlur={() => setShowError(true)}
                />
                {showError && inputError ? (
                  <FieldError>{inputError}</FieldError>
                ) : (
                  <FieldDescription id="translate-pages-help">
                    {chapters.length ? "Cộng thêm vào các chương đã chọn. " : ""}
                    {hasTranslation
                      ? "Gõ được cả trang đã dịch. Để trống là mọi trang chưa dịch."
                      : isEmpty(queued)
                        ? "Để trống là cả tài liệu."
                        : "Để trống là mọi trang chưa dịch."}
                  </FieldDescription>
                )}
                {hasTranslation && !isEmpty(translated) && (
                  <div className="flex flex-wrap gap-x-3 text-xs">
                    <Button type="button" variant="link" size="xs" className="h-auto p-0" onClick={() => pick("")}>
                      Mọi trang chưa dịch
                    </Button>
                    <Button
                      type="button"
                      variant="link"
                      size="xs"
                      className="h-auto p-0"
                      onClick={() => pick(toSpec(translated, numPages) ?? "")}
                    >
                      Mọi trang đã dịch
                    </Button>
                  </div>
                )}
              </Field>
            )}

            {hasTranslation && n > 0 && !inputError && (
              <div className="grid gap-1 rounded-lg border p-3 text-sm" data-testid="translate-summary">
                {!isEmpty(fresh) && (
                  <p>
                    Dịch mới {count(fresh)} trang: <span className="text-muted-foreground">{pretty(fresh, numPages)}</span>
                  </p>
                )}
                {!isEmpty(redo) && (
                  <>
                    <p>
                      Dịch lại {count(redo)} trang: <span className="text-muted-foreground">{pretty(redo, numPages)}</span>
                    </p>
                    <p className="text-xs text-muted-foreground">
                      Trang dịch lại thay bản cũ. Chỗ bạn sửa (đoạn và thuật ngữ) vẫn được áp; ghi chú và đánh dấu trên các trang này có thể
                      cần xem lại.
                    </p>
                  </>
                )}
              </div>
            )}
            {nothing && (
              <p className="text-sm text-muted-foreground" role="status">
                {allDone && isEmpty(selection) ? "Mọi trang đã dịch. Chọn trang để dịch lại." : "Các trang đã chọn đang chờ dịch."}
              </p>
            )}

            <SourceLangField
              choice={choice.sourceLang}
              detected={detected}
              locked={locked}
              onChange={(next) => setChoice({ ...choice, sourceLang: next })}
            />
            <RunSwitches
              choice={choice}
              onChange={setChoice}
              showFresh={!hasTranslation}
              newSentences={isEmpty(redo) ? undefined : { checked: newSentences, onChange: setNewSentences }}
            />
            <p className="text-xs text-muted-foreground">Model {model ?? "theo file cấu hình"}.</p>
            {queueBusy && <QueueAlert />}
            {blocker && <BlockerAlert reason={blocker} onOpenSettings={onOpenSettings} />}
            {!numPages && (
              <p className="text-sm text-muted-foreground" role="status">
                Đang đọc tài liệu…
              </p>
            )}
          </div>
          <DialogFooter className="m-0 rounded-b-xl">
            <Button type="button" variant="ghost" className="sm:mr-auto" onClick={onOpenSettings}>
              Đổi model…
            </Button>
            <Button type="button" variant="outline" onClick={onClose}>
              Hủy
            </Button>
            <Button type="submit" disabled={!ready && !inputError}>
              {n > 0 && !inputError ? `Dịch ${n} trang` : "Bắt đầu dịch"}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
