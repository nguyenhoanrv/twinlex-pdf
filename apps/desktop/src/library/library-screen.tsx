import { FileText, Plus, Search } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyMedia, EmptyTitle } from "@/components/ui/empty";
import { InputGroup, InputGroupAddon, InputGroupInput } from "@/components/ui/input-group";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import type { LogSnapshot } from "../shell/log-dialog";
import type { Controller } from "../state/controller";
import { toasts as appToasts, type Toasts } from "../state/toasts";
import { addRecent, baseName, listRecents, type RecentEntry, type RecentView } from "../translate/client";
import { ContinueRow } from "./continue-row";
import { covers as appCovers, type Cover, type CoverLoader } from "./doc-cover";
import { DocGrid } from "./doc-grid";
import {
  byOpened,
  continueReading,
  type DocView,
  docTitle,
  docView,
  FILTERS,
  type LibraryFilter,
  matchesFilter,
  matchesQuery,
  monthTiles,
} from "./library-model";
import { QueueList } from "./queue-list";
import { SummaryTiles } from "./summary-tiles";

export interface LibraryScreenProps {
  controller: Controller;
  /** Opens the Translate dialog for `pdf` (does not translate directly). */
  onTranslate(pdf: string): void;
  /** Opens the batch Translate dialog for the selected documents (does not translate directly); when absent, cards have no checkbox. */
  onTranslateMany?(pdfs: string[]): void;
  onSettings(): void;
  onShowLog(snapshot: LogSnapshot): void;
  /** The chosen filter, when the owner keeps it (the sidebar can ask for "needs attention"). */
  filter?: LibraryFilter;
  onFilter?(filter: LibraryFilter): void;
  covers?: CoverLoader;
  toasts?: Toasts;
  now?: () => Date;
}

/** A writable library entry (without the two fields Rust computes itself). */
const entryOf = ({ pdf_exists: _p, outputs_exist: _o, ...entry }: RecentView): RecentEntry => entry;

/** Library screen: filter and search, monthly summary tiles, Continue reading, the three-step queue, the document grid with covers. */
export function LibraryScreen({
  controller,
  onTranslate,
  onTranslateMany,
  onSettings,
  onShowLog,
  filter: filterProp,
  onFilter,
  covers = appCovers,
  toasts = appToasts,
  now = () => new Date(),
}: LibraryScreenProps) {
  const { state, dispatch } = controller;
  const { recents, queue, runStats } = state;
  const [filterState, setFilterState] = useState<LibraryFilter>("all");
  const filter = filterProp ?? filterState;
  const setFilter = (next: LibraryFilter) => {
    setFilterState(next);
    onFilter?.(next);
  };
  const [query, setQuery] = useState("");
  const [authors, setAuthors] = useState<ReadonlyMap<string, string>>(new Map());
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const today = now();

  const onCover = useCallback((pdf: string, cover: Cover) => {
    if (cover.status !== "ok" || !cover.author) return;
    const author = cover.author;
    setAuthors((m) => (m.get(pdf) === author ? m : new Map(m).set(pdf, author)));
  }, []);

  const docs = useMemo(() => [...recents].sort(byOpened).map((r) => docView(r, queue)), [recents, queue]);
  // Drop selected documents that are no longer in the Library (Forgotten) from the selection
  const selected = useMemo(() => new Set([...picked].filter((pdf) => recents.some((r) => r.pdf === pdf))), [picked, recents]);
  const select = useCallback((pdf: string, on: boolean) => {
    setPicked((s) => {
      const next = new Set(s);
      if (on) next.add(pdf);
      else next.delete(pdf);
      return next;
    });
  }, []);
  const shown = docs.filter((d) => matchesFilter(d, filter) && matchesQuery(d, query, authors.get(d.recent.pdf) ?? null));
  const tiles = monthTiles(runStats?.runs ?? [], recents, today);
  const titleOf = (pdf: string) => {
    const r = recents.find((x) => x.pdf === pdf);
    return r ? docTitle(r) : baseName(pdf);
  };

  const forget = async (doc: DocView) => {
    const entry = entryOf(doc.recent);
    try {
      await controller.forgetRecent(entry.pdf);
    } catch (error) {
      toasts.error(`Không bỏ được “${doc.title}” khỏi thư viện`, { description: String(error) });
      return;
    }
    toasts.show(`Đã bỏ “${doc.title}” khỏi thư viện. File vẫn còn trên máy.`, {
      undo: async () => {
        await addRecent(entry);
        dispatch({ type: "recents_loaded", recents: await listRecents() });
        return true;
      },
    });
  };
  const unqueue = async (id: string) => {
    const removed = await controller.cancelJob(id);
    if (removed) toasts.show(`Đã bỏ “${titleOf(removed.job.pdf)}” khỏi hàng đợi.`, { undo: () => controller.restoreJob(removed) });
  };
  const dismiss = (id: string) => {
    const removed = controller.removeJob(id);
    if (removed) toasts.show(`Đã bỏ thẻ lỗi của “${titleOf(removed.job.pdf)}”.`, { undo: () => controller.restoreJob(removed) });
  };
  const clearFilters = () => {
    setFilter("all");
    setQuery("");
  };

  return (
    <main className="h-full overflow-y-auto bg-background" aria-label="Thư viện">
      <div className="mx-auto grid max-w-[1160px] gap-8 px-8 pt-8 pb-10 *:min-w-0 max-[900px]:px-6 max-[900px]:pt-6 max-[560px]:px-3 max-[560px]:pt-4">
        <div className="flex flex-wrap items-end justify-between gap-4 max-[760px]:items-stretch">
          <h1 className="text-[28px] leading-tight font-bold tracking-tight max-[560px]:text-2xl">Thư viện</h1>
          <div className="flex flex-wrap items-center gap-2 max-[760px]:w-full max-[760px]:flex-col max-[760px]:items-stretch">
            <ToggleGroup
              aria-label="Lọc theo trạng thái"
              value={[filter]}
              onValueChange={(value: unknown[]) => {
                const next = value[0];
                if (typeof next === "string") setFilter(next as LibraryFilter);
              }}
              variant="outline"
              size="sm"
              spacing={0}
              className="max-[760px]:w-full max-[760px]:overflow-x-auto"
            >
              {FILTERS.map((f) => (
                <ToggleGroupItem key={f.value} value={f.value} className="max-[760px]:flex-1">
                  {f.label}
                </ToggleGroupItem>
              ))}
            </ToggleGroup>
            <InputGroup className="w-60 max-[760px]:w-full">
              <InputGroupInput
                type="search"
                placeholder="Tìm bài hoặc tác giả"
                aria-label="Tìm bài hoặc tác giả"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
              />
              <InputGroupAddon>
                <Search />
              </InputGroupAddon>
            </InputGroup>
          </div>
        </div>

        <SummaryTiles tiles={tiles} onReading={() => setFilter("reading")} />

        <ContinueRow items={continueReading(recents)} loader={covers} now={today} onOpen={controller.openPdf} />

        <QueueList
          jobs={queue.jobs}
          titleOf={titleOf}
          settingsModel={state.settings.model}
          onOpen={controller.openPdf}
          onStop={(id) => void controller.cancelJob(id)}
          onUnqueue={(id) => void unqueue(id)}
          onRetry={controller.retryJob}
          onDismiss={dismiss}
          onSettings={onSettings}
          onShowLog={onShowLog}
        />

        <section aria-labelledby="docs-h">
          <h2 id="docs-h" className="mb-2 flex items-baseline gap-2 text-[15px] font-semibold">
            Tài liệu
            <span className="font-medium text-muted-foreground">
              {filter === "all" && !query.trim() ? docs.length : `${shown.length}/${docs.length}`}
            </span>
          </h2>
          {onTranslateMany && selected.size > 0 && (
            <div
              className="mb-3 flex flex-wrap items-center gap-2 rounded-lg border bg-muted/50 px-3 py-2"
              role="region"
              aria-label="Các bài đã chọn"
            >
              <span className="mr-auto text-sm font-medium">Đã chọn {selected.size} bài</span>
              <Button size="sm" onClick={() => onTranslateMany([...selected])}>
                Dịch…
              </Button>
              <Button size="sm" variant="outline" onClick={() => setPicked(new Set())}>
                Bỏ chọn
              </Button>
            </div>
          )}
          {shown.length > 0 ? (
            <DocGrid
              docs={shown}
              loader={covers}
              onOpen={controller.openPdf}
              onTranslate={onTranslate}
              onForget={(d) => void forget(d)}
              onCover={onCover}
              selected={onTranslateMany ? selected : undefined}
              onSelect={onTranslateMany ? select : undefined}
            />
          ) : docs.length === 0 ? (
            <Empty className="border-[1.5px] border-dashed border-border py-12">
              <EmptyHeader>
                <EmptyMedia variant="icon" className="size-12 rounded-xl bg-primary/10 text-primary">
                  <FileText className="size-[22px]" />
                </EmptyMedia>
                <EmptyTitle>Thư viện còn trống</EmptyTitle>
                <EmptyDescription>
                  Kéo thả PDF vào cửa sổ hoặc bấm Mở PDF. Thả nhiều file thì chúng được thêm vào Thư viện; mỗi bài được dịch qua hộp thoại
                  Dịch.
                </EmptyDescription>
              </EmptyHeader>
              <EmptyContent>
                <Button onClick={() => void controller.pickPdf()}>
                  <Plus data-icon="inline-start" />
                  Mở PDF
                </Button>
              </EmptyContent>
            </Empty>
          ) : (
            <Empty className="border-[1.5px] border-dashed border-border py-12">
              <EmptyHeader>
                <EmptyTitle>Không có tài liệu phù hợp</EmptyTitle>
                <EmptyDescription>
                  {query.trim() ? `Không có bài nào khớp “${query.trim()}”.` : "Không có bài nào ở trạng thái này."}
                </EmptyDescription>
              </EmptyHeader>
              <EmptyContent>
                <Button variant="outline" onClick={clearFilters}>
                  Xóa bộ lọc
                </Button>
              </EmptyContent>
            </Empty>
          )}
        </section>
      </div>
    </main>
  );
}
