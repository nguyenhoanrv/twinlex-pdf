import { ChevronDown } from "lucide-react";
import { type FormEvent, type KeyboardEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { DialogBody, DialogBottom, DialogFrame, DialogTop } from "@/components/shared/dialog-parts";
import { Segmented } from "@/components/shared/segmented";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Dialog } from "@/components/ui/dialog";
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { type Chapter, chapterOf, chapterSet, chapterStatus } from "../pdf/chapters";
import { count, emptySet, intersect, isEmpty, minus, type PageSet, toSpec, union, wholeDoc } from "../pdf/page-set";
import type { ModelContext } from "../state/settings";
import type { AppState, Settings, Translation } from "../state/store";
import type { EnvCheck, RetranslateMode } from "../translate/client";
import { type Estimate, estimate as estimateOf } from "../translate/estimate";
import type { RunRecord } from "../translate/sidecar";
import { SOURCE_NAMES, sourceLangOf } from "../translate/source-lang";
import { readPageInput } from "./page-input";
import {
  BlockerAlert,
  defaultChoice,
  EstimateStats,
  effectiveSource,
  modelInUse,
  NewSentencesSwitch,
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
  /** Cover of the document, next to the title. */
  media?: ReactNode;
  /** Choosing the model in the dialog: `row` in the body; `setup` (when set up another AI) replaces the whole dialog content. */
  modelChoice?: { row: ReactNode; setup: ReactNode | null };
  onOpenSettings(): void;
  onStart(request: TranslateRequest): void;
  onClose(): void;
}

/** "rest": every page not translated yet; "pick": the chapters and pages chosen in the dialog. */
type Scope = "rest" | "pick";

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
  media,
  modelChoice,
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
  // the chosen chapters and pages are kept while looking at "rest"
  const [scope, setScope] = useState<Scope>(preselectPage === null ? "rest" : "pick");
  const [more, setMore] = useState(false);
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
  /** Pages neither translated nor pending. */
  const rest = useMemo<PageSet>(() => (numPages ? minus(wholeDoc(numPages), done) : []), [numPages, done]);
  const picking = scope === "pick" || (numPages > 0 && isEmpty(rest));
  const selection = useMemo(
    () => (picking ? all.filter((c) => chosen.has(c.id)).reduce<PageSet>((acc, c) => union(acc, chapterSet(c)), typed.set) : emptySet),
    [picking, all, chosen, typed.set],
  );

  // Already translated pages are only translated again when chosen.
  const wholeFirst = !hasTranslation && !picking && isEmpty(queued);
  const fresh = useMemo<PageSet>(
    () => (picking ? (numPages ? minus(selection, done) : []) : rest),
    [picking, numPages, selection, done, rest],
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
  const inputError = legacy || !picking ? null : typed.error;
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
    setScope("pick");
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
      <li key={c.id} data-status={status} className="flex flex-col gap-1 py-0.5">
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

  const lang = locked ?? (choice.sourceLang === "auto" ? null : choice.sourceLang);
  const summary = [
    lang ? SOURCE_NAMES[lang] : "Tự nhận ngôn ngữ",
    choice.review ? "có soát lại" : "không soát lại",
    ...(choice.fresh && !hasTranslation ? ["dịch lại từ đầu"] : []),
  ].join(", ");
  const top = (
    <DialogTop title="Dịch sang tiếng Việt" description={numPages ? `${fileName} · ${numPages} trang` : fileName} media={media} />
  );

  return (
    <Dialog open={open} onOpenChange={(next) => !next && onClose()}>
      <DialogFrame onKeyDown={modelChoice?.setup ? undefined : onKeyDown}>
        {modelChoice?.setup ?? (
          <form className="contents" onSubmit={onSubmit} noValidate>
            {top}
            <DialogBody data-testid="translate-body">
              {legacy && (
                <p className="text-sm text-muted-foreground" data-testid="translate-legacy">
                  Bản dịch này chưa có bản đồ đoạn nên không dịch thêm hay dịch lại từng trang được. Dịch lại cả phần đã dịch để có bản đồ
                  đoạn, rồi chọn trang như bình thường.
                </p>
              )}

              {!legacy && numPages > 0 && (
                <div className="grid gap-3">
                  <h3 className="text-sm font-medium">Trang cần dịch</h3>
                  {!isEmpty(rest) && (
                    <Segmented
                      label="Chọn trang cần dịch"
                      stretch
                      value={scope}
                      onChange={(next: Scope) => setScope(next)}
                      items={[
                        {
                          value: "rest",
                          label: `${count(rest) === numPages ? "Cả tài liệu" : "Phần chưa dịch"}, ${count(rest)} trang`,
                        },
                        { value: "pick", label: "Chọn trang" },
                      ]}
                    />
                  )}

                  {picking && chapters.length > 0 && (
                    <ul className="max-h-56 overflow-y-auto rounded-md border p-2" aria-label="Chương của tài liệu">
                      {chapters.map(row)}
                    </ul>
                  )}

                  {picking && (
                    <Field data-invalid={(showError && !!inputError) || undefined}>
                      <FieldLabel htmlFor="translate-pages">{chapters.length ? "Hoặc gõ số trang" : "Số trang"}</FieldLabel>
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
                          {hasTranslation ? "Gõ được cả trang đã dịch." : ""}
                        </FieldDescription>
                      )}
                      {hasTranslation && !isEmpty(translated) && (
                        <Button
                          type="button"
                          variant="link"
                          size="xs"
                          className="h-auto justify-self-start p-0"
                          onClick={() => pick(toSpec(translated, numPages) ?? "")}
                        >
                          Chọn mọi trang đã dịch
                        </Button>
                      )}
                    </Field>
                  )}

                  {!picking && !isEmpty(done) && (
                    <p className="text-sm text-muted-foreground">
                      Trang <span className="tabular-nums">{pretty(rest, numPages)}</span>
                    </p>
                  )}

                  {picking && hasTranslation && n > 0 && !inputError && (
                    <div className="grid gap-1 rounded-md bg-muted p-3 text-sm" data-testid="translate-summary">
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
                            Trang dịch lại thay bản cũ. Chỗ bạn sửa (đoạn và thuật ngữ) vẫn được áp; ghi chú và đánh dấu trên các trang này
                            có thể cần xem lại.
                          </p>
                        </>
                      )}
                    </div>
                  )}
                  {!isEmpty(redo) && <NewSentencesSwitch checked={newSentences} onChange={setNewSentences} />}
                  {nothing && (!picking || !isEmpty(selection) || allDone) && (
                    <p className="text-sm text-muted-foreground" role="status">
                      {allDone && isEmpty(selection) ? "Mọi trang đã dịch. Chọn trang để dịch lại." : "Các trang đã chọn đang chờ dịch."}
                    </p>
                  )}
                </div>
              )}

              {modelChoice?.row ?? <p className="text-xs text-muted-foreground">Model {model ?? "theo file cấu hình"}.</p>}
              {blocker && <BlockerAlert reason={blocker} onOpenSettings={onOpenSettings} />}

              <Collapsible open={more} onOpenChange={setMore} className="border-t pt-3">
                <CollapsibleTrigger
                  render={<Button type="button" variant="ghost" className="h-auto w-full justify-between py-1.5 text-left" />}
                >
                  <span className="grid min-w-0">
                    <b className="font-medium">Tùy chọn khác</b>
                    <small className="truncate text-xs font-normal text-muted-foreground">{summary}</small>
                  </span>
                  <ChevronDown className={more ? "rotate-180" : undefined} />
                </CollapsibleTrigger>
                <CollapsibleContent className="grid gap-4 px-2.5 pt-3">
                  <SourceLangField
                    choice={choice.sourceLang}
                    detected={detected}
                    locked={locked}
                    onChange={(next) => setChoice({ ...choice, sourceLang: next })}
                  />
                  <RunSwitches choice={choice} onChange={setChoice} showFresh={!hasTranslation} />
                </CollapsibleContent>
              </Collapsible>

              {!numPages && (
                <p className="text-sm text-muted-foreground" role="status">
                  Đang đọc tài liệu…
                </p>
              )}
            </DialogBody>
            <DialogBottom>
              {queueBusy && <p className="w-full text-xs text-muted-foreground">Đang dịch bài khác. Bài này sẽ tự chạy khi tới lượt.</p>}
              <EstimateStats pages={inputError ? null : numPages ? n : null} estimate={inputError ? null : estimate} />
              <Button type="button" variant="outline" onClick={onClose}>
                Hủy
              </Button>
              <Button type="submit" disabled={!ready && !inputError}>
                {n > 0 && !inputError ? `Dịch ${n} trang` : numPages && picking ? "Chưa chọn trang" : "Bắt đầu dịch"}
              </Button>
            </DialogBottom>
          </form>
        )}
      </DialogFrame>
    </Dialog>
  );
}
