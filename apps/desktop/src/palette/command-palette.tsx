// ⌘K: open a document, find words in the whole library, go to a screen, run a command.
import { BookOpen, Search } from "lucide-react";
import { useState } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import { PageStrip } from "@/components/shared/page-strip";
import { Command, CommandGroup, CommandInput, CommandItem, CommandList } from "@/components/ui/command";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { type CoverLoader, covers } from "../library/doc-cover";
import { docTitle, translatedPageOf } from "../library/library-model";
import { baseName, type RecentView } from "../translate/client";
import type { SearchHit } from "../translate/library-api";
import type { Command as AppCommand } from "./commands";
import { matches } from "./find-match";
import { useLibrarySearch } from "./use-library-search";

const MAX_DOCS = 7;

interface Props {
  open: boolean;
  onClose(): void;
  recents: readonly RecentView[];
  commands: readonly AppCommand[];
  onOpenDoc(pdf: string): void;
  onOpenHit(hit: SearchHit): void;
  loader?: CoverLoader;
  search?: (query: string, limit: number) => Promise<SearchHit[]>;
}

export function CommandPalette({ open, onClose, ...props }: Props) {
  return (
    <Dialog open={open} onOpenChange={(next) => next || onClose()}>
      {/* Hung from the top, with its own height: under `inset-0 h-fit`, WebKitGTK makes a box with a full-height child taller than the window. */}
      <DialogContent
        className="top-[12dvh] bottom-auto mt-0 flex h-auto translate-y-0 flex-col gap-0 overflow-hidden p-0 sm:max-w-[780px]"
        showCloseButton={false}
      >
        <DialogTitle className="sr-only">Tìm và chạy lệnh</DialogTitle>
        <DialogDescription className="sr-only">Tìm bài, nội dung hoặc lệnh</DialogDescription>
        {open && <Body onClose={onClose} {...props} />}
      </DialogContent>
    </Dialog>
  );
}

/** Mounted only while open, so the query starts empty every time. */
function Body({ onClose, recents, commands, onOpenDoc, onOpenHit, loader = covers, search }: Omit<Props, "open">) {
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState("");
  const hits = useLibrarySearch(query, search);
  const docs = recents
    .filter((r) => r.pdf_exists && matches(`${docTitle(r)} ${r.title ?? ""} ${baseName(r.pdf)}`, query))
    .slice(0, MAX_DOCS);
  const shown = commands.filter((c) => matches(c.group === "Đi tới" ? `đi tới ${c.title}` : c.title, query));
  const run = (action: () => void) => () => {
    onClose();
    action();
  };
  const titleOf = (pdf: string) => {
    const recent = recents.find((r) => r.pdf === pdf);
    return recent ? docTitle(recent) : baseName(pdf);
  };
  const hitValue = (h: SearchHit) => `hit:${h.pdf}:${h.paragraph_id}`;

  const peekDoc = recents.find((r) => selected === `doc:${r.pdf}`);
  const peekHit = hits.find((h) => selected === hitValue(h));
  const peekCommand = shown.find((c) => selected === `cmd:${c.id}`);
  const peek = peekDoc ?? (peekHit && recents.find((r) => r.pdf === peekHit.pdf));
  const page = peekHit?.page ?? 1;

  return (
    <Command shouldFilter={false} value={selected} onValueChange={setSelected} label="Tìm bài, nội dung hoặc lệnh" className="h-auto p-0">
      <CommandInput value={query} onValueChange={setQuery} placeholder="Tìm bài, nội dung hoặc lệnh" autoFocus />
      <div className="grid h-[min(480px,64dvh)] grid-cols-[minmax(0,1fr)_230px] border-t max-[760px]:grid-cols-1">
        <CommandList className="max-h-none p-1">
          {!docs.length && !hits.length && !shown.length && (
            <p className="px-3 py-8 text-center text-sm text-muted-foreground">
              Không tìm thấy gì. Thử tên bài, tên tác giả hoặc một từ trong nội dung.
            </p>
          )}
          {!!docs.length && (
            <CommandGroup heading="Mở bài">
              {docs.map((r) => (
                <CommandItem key={r.pdf} value={`doc:${r.pdf}`} onSelect={run(() => onOpenDoc(r.pdf))}>
                  <BookOpen />
                  <span className="min-w-0 flex-1 truncate">{docTitle(r)}</span>
                </CommandItem>
              ))}
            </CommandGroup>
          )}
          {!!hits.length && (
            <CommandGroup heading="Trong nội dung">
              {hits.map((h) => (
                <CommandItem key={hitValue(h)} value={hitValue(h)} onSelect={run(() => onOpenHit(h))}>
                  <Search />
                  <span className="grid min-w-0 flex-1">
                    <span className="truncate">
                      {h.before}
                      <mark className="bg-transparent font-semibold text-inherit">{h.hit}</mark>
                      {h.after}
                    </span>
                    <span className="truncate text-xs text-muted-foreground">
                      {titleOf(h.pdf)}, trang {h.page}
                    </span>
                  </span>
                </CommandItem>
              ))}
            </CommandGroup>
          )}
          {(["Đi tới", "Lệnh"] as const).map((group) => {
            const list = shown.filter((c) => c.group === group);
            return (
              !!list.length && (
                <CommandGroup key={group} heading={group}>
                  {list.map((c) => (
                    <CommandItem key={c.id} value={`cmd:${c.id}`} onSelect={run(c.run)}>
                      <c.icon />
                      {c.title}
                    </CommandItem>
                  ))}
                </CommandGroup>
              )
            );
          })}
        </CommandList>
        <div className="grid content-start gap-3 overflow-hidden border-l bg-muted/40 p-4 max-[760px]:hidden" aria-hidden="true">
          {peek ? (
            <>
              <CoverImage key={`${peek.pdf}:${page}`} pdf={peek.pdf} page={page} title={docTitle(peek)} loader={loader} contain />
              <b className="line-clamp-2 font-serif">{docTitle(peek)}</b>
              {!!peek.total_pages && <PageStrip pages={peek.total_pages} isDone={translatedPageOf(peek)} current={peekHit ? page : null} />}
              {peekHit && <p className="text-xs text-muted-foreground">Trang {peekHit.page}</p>}
            </>
          ) : (
            peekCommand && (
              <>
                <peekCommand.icon className="size-6 text-muted-foreground" />
                <b>{peekCommand.title}</b>
                <p className="text-xs text-muted-foreground">Nhấn Enter để {peekCommand.group === "Đi tới" ? "mở" : "chạy"}</p>
              </>
            )
          )}
        </div>
      </div>
    </Command>
  );
}
