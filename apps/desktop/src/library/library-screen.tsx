import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Plus, Search } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { PageHeader } from "@/components/shared/page-header";
import { Segmented } from "@/components/shared/segmented";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { InputGroup, InputGroupAddon, InputGroupInput } from "@/components/ui/input-group";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import type { LogSnapshot } from "../shell/log-dialog";
import type { Controller } from "../state/controller";
import { toasts as appToasts, type Toasts } from "../state/toasts";
import { addRecent, baseName, listRecents, type RecentEntry, type RecentView, relinkRecent } from "../translate/client";
import { covers as appCovers, type Cover, type CoverLoader } from "./doc-cover";
import { DocGrid } from "./doc-grid";
import {
  type DocView,
  docTitle,
  docView,
  FILTERS,
  type LibraryFilter,
  type LibrarySort,
  matchesFilter,
  matchesQuery,
  readingNow,
  SORTS,
  sortDocs,
} from "./library-model";
import { QueueList } from "./queue-list";
import { ReadingHero } from "./reading-hero";
import { RelinkDialog } from "./relink-dialog";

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
}

const SORT_KEY = "twinlex.library-sort";

function storedSort(): LibrarySort {
  try {
    const value = window.localStorage.getItem(SORT_KEY);
    return SORTS.find((s) => s.value === value)?.value ?? "read";
  } catch {
    return "read";
  }
}

/** A writable library entry (without the two fields Rust computes itself). */
const entryOf = ({ pdf_exists: _p, outputs_exist: _o, ...entry }: RecentView): RecentEntry => entry;

/** Library screen: what is being read, the queue, and the shelf with its filter, order and search. */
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
}: LibraryScreenProps) {
  const { state, dispatch } = controller;
  const { recents, queue } = state;
  const [filterState, setFilterState] = useState<LibraryFilter>("all");
  const filter = filterProp ?? filterState;
  const setFilter = (next: LibraryFilter) => {
    setFilterState(next);
    onFilter?.(next);
  };
  const [sort, setSortState] = useState<LibrarySort>(storedSort);
  const setSort = (next: LibrarySort) => {
    setSortState(next);
    try {
      window.localStorage.setItem(SORT_KEY, next);
    } catch {
      // storage unavailable: the order is kept until the app closes
    }
  };
  const [query, setQuery] = useState("");
  const [authors, setAuthors] = useState<ReadonlyMap<string, string>>(new Map());
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  /** A moved original whose new place has no translation: waits for the user. */
  const [relinking, setRelinking] = useState<{ from: string; to: string } | null>(null);

  const onCover = useCallback((pdf: string, cover: Cover) => {
    if (cover.status !== "ok" || !cover.author) return;
    const author = cover.author;
    setAuthors((m) => (m.get(pdf) === author ? m : new Map(m).set(pdf, author)));
  }, []);

  const docs = useMemo(
    () =>
      sortDocs(
        recents.map((r) => docView(r, queue)),
        sort,
      ),
    [recents, queue, sort],
  );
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
  const now = readingNow(recents);
  const titleOf = (pdf: string) => {
    const r = recents.find((x) => x.pdf === pdf);
    return r ? docTitle(r) : baseName(pdf);
  };

  const refresh = async () => dispatch({ type: "recents_loaded", recents: await listRecents() });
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
        await refresh();
        return true;
      },
    });
  };
  const moveTo = async (from: string, to: string, untranslated: boolean) => {
    try {
      if ((await relinkRecent(from, to, untranslated)) === "no_translation") return setRelinking({ from, to });
      setRelinking(null);
      await refresh();
      toasts.show(`Đã trỏ tới ${baseName(to)}.`);
    } catch (error) {
      setRelinking(null);
      toasts.error("Không đổi được chỗ của file gốc", { description: String(error) });
    }
  };
  const relink = async (doc: DocView) => {
    const to = await openDialog({ multiple: false, filters: [{ name: "PDF", extensions: ["pdf"] }] });
    if (typeof to === "string") await moveTo(doc.recent.pdf, to, false);
  };
  const unqueue = async (id: string) => {
    const removed = await controller.cancelJob(id);
    if (removed) toasts.show(`Đã bỏ “${titleOf(removed.job.pdf)}” khỏi hàng đợi.`, { undo: () => controller.restoreJob(removed) });
  };
  const dismiss = (id: string) => {
    const removed = controller.removeJob(id);
    if (removed) toasts.show(`Đã bỏ thẻ lỗi của “${titleOf(removed.job.pdf)}”.`, { undo: () => controller.restoreJob(removed) });
  };

  return (
    <main className="h-full overflow-y-auto" aria-label="Thư viện">
      <div className="mx-auto grid max-w-[1360px] gap-8 px-10 pt-8 pb-12 *:min-w-0 max-[1024px]:px-6 max-[1024px]:pt-6 max-[760px]:px-4 max-[760px]:pt-4">
        {docs.length === 0 ? (
          <PageHeader title="Thư viện" />
        ) : (
          <>
            <h1 className="sr-only">Thư viện</h1>
            {now && <ReadingHero recent={now} loader={covers} author={authors.get(now.pdf) ?? null} onOpen={controller.openPdf} />}
          </>
        )}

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

        {docs.length === 0 ? (
          <Empty>
            <EmptyHeader>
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
          <section aria-labelledby="docs-h" className="grid gap-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-wrap items-center gap-3">
                <h2 id="docs-h" className="font-heading text-2xl font-semibold tracking-tight">
                  Kệ sách
                </h2>
                {onTranslateMany && selected.size > 0 && (
                  <div className="flex flex-wrap items-center gap-2" role="region" aria-label="Các bài đã chọn">
                    <span className="text-sm font-medium">Đã chọn {selected.size} bài</span>
                    <Button size="sm" onClick={() => onTranslateMany([...selected])}>
                      Dịch…
                    </Button>
                    <Button size="sm" variant="outline" onClick={() => setPicked(new Set())}>
                      Bỏ chọn
                    </Button>
                  </div>
                )}
              </div>
              <div className="flex max-w-full min-w-0 flex-wrap items-center gap-2">
                <Segmented
                  label="Lọc kệ sách"
                  value={filter}
                  onChange={setFilter}
                  items={FILTERS.map((f) => ({ ...f, count: docs.filter((d) => matchesFilter(d, f.value)).length }))}
                />
                <Select items={SORTS} value={sort} onValueChange={(v) => v && setSort(v as LibrarySort)}>
                  <SelectTrigger aria-label="Sắp xếp kệ sách" className="w-36">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {SORTS.map((s) => (
                      <SelectItem key={s.value} value={s.value}>
                        {s.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                <InputGroup className="w-56 max-[760px]:w-full">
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
            {shown.length > 0 ? (
              <DocGrid
                docs={shown}
                loader={covers}
                authors={authors}
                onOpen={controller.openPdf}
                onTranslate={onTranslate}
                onForget={(d) => void forget(d)}
                onRelink={(d) => void relink(d)}
                onCover={onCover}
                selected={onTranslateMany ? selected : undefined}
                onSelect={onTranslateMany ? select : undefined}
              />
            ) : (
              <Empty>
                <EmptyHeader>
                  <EmptyTitle>Không có bài nào khớp</EmptyTitle>
                  <EmptyDescription>
                    {query.trim() ? `Không thấy bài nào có “${query.trim()}”.` : "Không có bài nào ở trạng thái này."}
                  </EmptyDescription>
                </EmptyHeader>
                <EmptyContent>
                  <Button
                    variant="outline"
                    onClick={() => {
                      setFilter("all");
                      setQuery("");
                    }}
                  >
                    Xem tất cả
                  </Button>
                </EmptyContent>
              </Empty>
            )}
          </section>
        )}
      </div>
      <RelinkDialog
        file={relinking?.to ?? null}
        onConfirm={() => relinking && void moveTo(relinking.from, relinking.to, true)}
        onClose={() => setRelinking(null)}
      />
    </main>
  );
}
