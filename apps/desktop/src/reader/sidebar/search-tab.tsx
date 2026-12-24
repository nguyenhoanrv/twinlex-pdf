import { cn } from "cn";
import { ChevronDown, ChevronUp, Search as SearchIcon } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { InputGroup, InputGroupAddon, InputGroupInput } from "@/components/ui/input-group";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { keyHint } from "@/lib/platform";
import type { Reader } from "../../pdf/reader";
import type { SearchPane, SearchResult } from "../../pdf/search";
import { useAppState } from "../../state/store";
import { useSearchSnapshot } from "../use-reader";
import { PanelBody, PanelHead, PanelNote, SWITCH_ITEM } from "./panel";

/** Maximum number of results drawn in the list (a very common word can match thousands of places); previous/next still visit every match. */
export const MAX_LISTED = 500;

const paneName = (pane: SearchPane) => (pane === "right" ? "bản dịch" : "bản gốc");

/** Results grouped by page, keeping their index in the flat list to know which one is selected. */
function byPage(results: readonly SearchResult[]): { page: number; items: { r: SearchResult; i: number }[] }[] {
  const groups: { page: number; items: { r: SearchResult; i: number }[] }[] = [];
  results.slice(0, MAX_LISTED).forEach((r, i) => {
    const last = groups[groups.length - 1];
    if (last && last.page === r.page) last.items.push({ r, i });
    else groups.push({ page: r.page, items: [{ r, i }] });
  });
  return groups;
}

/**
 * Search tab: search the translation or the original (pdf.js), a per-page result list with excerpts, click to go there. Enter
 * searches, Enter again goes to the next result, Shift+Enter to the previous; ⌘F focuses the field, ⌘G / ⇧⌘G step through
 * results from anywhere.
 */
export function SearchTab({ reader }: { reader: Reader | null }) {
  const { translation, searchFocus } = useAppState();
  const snap = useSearchSnapshot(reader);
  // searching the translation only when the right pane is the translation (two-pane mode)
  const hasRight = !!translation;
  const pane: SearchPane = hasRight ? snap.pane : "left";
  const [query, setQuery] = useState(snap.query);
  const input = useRef<HTMLInputElement>(null);
  const groups = useMemo(() => byPage(snap.results), [snap.results]);

  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, [searchFocus]);

  // the selected match changed (⌘G, previous/next): scroll the list to it
  useEffect(() => {
    if (snap.active < 0) return;
    document.querySelector<HTMLElement>(`[data-search-result="${snap.active}"]`)?.scrollIntoView?.({ block: "nearest" });
  }, [snap.active]);

  const submit = (shift: boolean) => {
    if (!reader) return;
    if (query !== snap.query || pane !== snap.pane) reader.search.find(query, pane);
    else if (shift) reader.search.prev();
    else reader.search.next();
  };
  const switchPane = (next: SearchPane) => {
    if (!reader || next === pane) return;
    if (query.trim()) reader.search.find(query, next);
    else reader.search.setPane(next);
  };

  const searched = !!snap.query && snap.query === query && snap.pane === pane;
  return (
    <>
      <PanelHead title="Tìm trong tài liệu" />
      <PanelBody className="flex flex-col gap-2">
        <InputGroup>
          <InputGroupAddon>
            <SearchIcon />
          </InputGroupAddon>
          <InputGroupInput
            ref={input}
            type="search"
            placeholder="Từ hoặc cụm từ"
            aria-label="Từ cần tìm"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                e.preventDefault();
                submit(e.shiftKey);
              }
              if (e.key === "Escape") {
                setQuery("");
                reader?.search.clear();
              }
            }}
          />
        </InputGroup>
        {hasRight && (
          <ToggleGroup
            variant="outline"
            size="sm"
            spacing={0}
            className="w-full"
            aria-label="Tìm trong"
            value={[pane]}
            onValueChange={(v: string[]) => v[0] && switchPane(v[0] as SearchPane)}
          >
            <ToggleGroupItem value="right" className={SWITCH_ITEM}>
              Bản dịch
            </ToggleGroupItem>
            <ToggleGroupItem value="left" className={SWITCH_ITEM}>
              Bản gốc
            </ToggleGroupItem>
          </ToggleGroup>
        )}
        <div className="flex items-center gap-1">
          <p className="min-w-0 flex-1 text-sm text-muted-foreground" role="status">
            {!searched && "Enter để tìm; Enter lần nữa tới kết quả sau."}
            {searched && snap.status === "pending" && snap.results.length === 0 && "Đang tìm…"}
            {searched &&
              snap.results.length > 0 &&
              `${snap.results.length} kết quả${snap.active >= 0 ? ` · đang xem ${snap.active + 1}` : ""}`}
            {searched && snap.status === "empty" && `Không thấy “${snap.query}” trong ${paneName(pane)}.`}
          </p>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={() => submit(true)}
            disabled={!searched || snap.total === 0}
            aria-label="Kết quả trước"
            title={`Kết quả trước (${keyHint(["⇧", "⌘", "G"])})`}
          >
            <ChevronUp />
          </Button>
          <Button
            variant="ghost"
            size="icon-sm"
            onClick={() => submit(false)}
            disabled={!query.trim()}
            aria-label="Kết quả sau"
            title={`Kết quả sau (${keyHint(["⌘", "G"])})`}
          >
            <ChevronDown />
          </Button>
        </div>
        {searched && snap.status === "empty" && hasRight && (
          <Button variant="outline" size="sm" className="self-start" onClick={() => switchPane(pane === "right" ? "left" : "right")}>
            Thử tìm trong {paneName(pane === "right" ? "left" : "right")}
          </Button>
        )}
        {searched && groups.length > 0 && (
          <ul className="flex flex-col gap-2" aria-label="Kết quả tìm kiếm">
            {groups.map((g) => (
              <li key={g.page}>
                <p className="px-2 pb-0.5 text-xs font-medium text-muted-foreground">Trang {g.page}</p>
                <ul className="flex flex-col gap-0.5">
                  {g.items.map(({ r, i }) => (
                    <li key={i}>
                      <button
                        type="button"
                        data-search-result={i}
                        aria-current={i === snap.active ? "true" : undefined}
                        className={cn(
                          "w-full rounded-md px-2 py-1.5 text-left text-sm leading-normal text-muted-foreground hover:bg-sidebar-accent",
                          i === snap.active && "bg-background text-foreground shadow-sm",
                        )}
                        onClick={() => reader?.search.select(i)}
                      >
                        <span className="line-clamp-3">
                          {r.before}
                          <mark className="rounded-sm bg-hl-yellow text-foreground">{r.match}</mark>
                          {r.after}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              </li>
            ))}
          </ul>
        )}
        {searched && snap.results.length > MAX_LISTED && (
          <PanelNote>
            Hiện {MAX_LISTED} kết quả đầu; dùng {keyHint(["⌘", "G"])} để đi tiếp.
          </PanelNote>
        )}
      </PanelBody>
    </>
  );
}
