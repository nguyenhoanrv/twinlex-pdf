// The Notebook: every highlighted passage of the whole library, grouped by document.
import { Trash2 } from "lucide-react";
import { useState } from "react";
import { PageHeader } from "@/components/shared/page-header";
import { QuoteMark } from "@/components/shared/quote-mark";
import { Segmented } from "@/components/shared/segmented";
import { Button } from "@/components/ui/button";
import { Empty, EmptyContent, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { type CoverLoader, covers } from "../library/doc-cover";
import { docTitle, monoOf } from "../library/library-model";
import { HIGHLIGHT_META, meaningOf } from "../reader/floating/highlight-colors";
import type { RecentView } from "../translate/client";
import { baseName } from "../translate/client";
import type { DocNotes } from "../translate/library-api";
import type { Highlight, HighlightColor } from "../translate/sidecar";
import { NoteClip } from "./note-clip";
import type { AllNotes } from "./use-all-notes";

const ALL = "all";

export interface NoteTarget {
  pdf: string;
  page: number;
  paragraphId: string;
}

export function NotebookScreen({
  notes,
  recents,
  onOpen,
  onLibrary,
  loader = covers,
}: {
  notes: AllNotes;
  recents: readonly RecentView[];
  onOpen(target: NoteTarget): void;
  onLibrary(): void;
  loader?: CoverLoader;
}) {
  const [docPick, setDoc] = useState(ALL);
  const [color, setColor] = useState<HighlightColor | typeof ALL>(ALL);
  const titleOf = (d: DocNotes) => {
    const recent = recents.find((r) => r.pdf === d.pdf);
    return recent ? docTitle(recent) : baseName(d.pdf);
  };
  const withNotes = notes.docs.filter((d) => d.highlights.length || d.error);
  const picked = withNotes.some((d) => d.out_dir === docPick) ? docPick : ALL;
  const groups = withNotes
    .filter((d) => picked === ALL || d.out_dir === picked)
    .map((d) => ({ doc: d, list: d.highlights.filter((h) => color === ALL || h.color === color) }))
    .filter((g) => g.list.length || (g.doc.error && color === ALL));
  const filtered = picked !== ALL || color !== ALL;

  return (
    <div className="h-full overflow-y-auto">
      <div className="mx-auto max-w-[1200px] px-10 py-9 max-[760px]:px-4 max-[760px]:py-5">
        <PageHeader title="Sổ tay" />
        {!!withNotes.length && (
          <div className="mb-6 flex flex-wrap items-center gap-3">
            <Select value={picked} onValueChange={(value) => setDoc(value ? String(value) : ALL)}>
              <SelectTrigger aria-label="Lọc theo bài" className="w-96 max-w-full">
                <SelectValue>{picked === ALL ? "Mọi bài" : titleOf(withNotes.find((d) => d.out_dir === picked) as DocNotes)}</SelectValue>
              </SelectTrigger>
              <SelectContent alignItemWithTrigger={false}>
                <SelectItem value={ALL}>Mọi bài</SelectItem>
                {withNotes.map((d) => (
                  <SelectItem key={d.out_dir} value={d.out_dir}>
                    <span className="truncate">{titleOf(d)}</span>
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <Segmented<HighlightColor | typeof ALL>
              label="Lọc theo màu"
              value={color}
              onChange={(next) => setColor(next)}
              items={[
                { value: ALL, label: "Mọi màu" },
                ...HIGHLIGHT_META.map((m) => ({ value: m.color, label: <QuoteMark color={m.color}>{m.meaning}</QuoteMark> })),
              ]}
            />
          </div>
        )}

        {!notes.loading && !groups.length && (
          <Empty>
            <EmptyHeader>
              <EmptyTitle>Chưa có đoạn nào ở đây</EmptyTitle>
              <EmptyDescription>Khi đọc, chọn một đoạn rồi đánh dấu. Đoạn đánh dấu của mọi bài nằm chung ở đây.</EmptyDescription>
            </EmptyHeader>
            <EmptyContent>
              <Button
                variant="outline"
                onClick={() => {
                  if (!filtered) return onLibrary();
                  setDoc(ALL);
                  setColor(ALL);
                }}
              >
                {filtered ? "Xem mọi đoạn" : "Về thư viện"}
              </Button>
            </EmptyContent>
          </Empty>
        )}

        {groups.map(({ doc, list }) => {
          const recent = recents.find((r) => r.pdf === doc.pdf);
          return (
            <section key={doc.out_dir} className="mb-8" aria-label={titleOf(doc)}>
              <h2 className="border-b-2 border-foreground pb-2 font-heading text-lg font-semibold break-words">{titleOf(doc)}</h2>
              {doc.error && (
                <p className="py-3 text-sm text-destructive" role="alert">
                  {doc.error}
                </p>
              )}
              <ul className="divide-y">
                {list.map((h) => (
                  <NoteRow
                    key={h.id}
                    highlight={h}
                    pdf={h.side === "src" ? doc.pdf : monoOf(recent ?? doc)}
                    loader={loader}
                    onOpen={() => onOpen({ pdf: doc.pdf, page: h.page, paragraphId: h.paragraph_id })}
                    onRemove={() => notes.remove(doc, h)}
                  />
                ))}
              </ul>
            </section>
          );
        })}
      </div>
    </div>
  );
}

function NoteRow({
  highlight: h,
  pdf,
  loader,
  onOpen,
  onRemove,
}: {
  highlight: Highlight;
  pdf: string;
  loader: CoverLoader;
  onOpen(): void;
  onRemove(): void;
}) {
  return (
    <li className="grid grid-cols-[minmax(0,1fr)_minmax(0,340px)_auto] items-start gap-6 py-5 max-[1024px]:grid-cols-[minmax(0,1fr)_auto]">
      <div className="grid min-w-0 justify-items-start gap-3">
        <q className="line-clamp-6 font-serif text-lg leading-loose break-words">
          <QuoteMark color={h.color}>{h.text || meaningOf(h.color)}</QuoteMark>
        </q>
        {h.note && <p className="break-words whitespace-pre-wrap">{h.note}</p>}
        <Button variant="link" className="h-auto p-0" onClick={onOpen}>
          Mở trang {h.page}
        </Button>
      </div>
      <NoteClip pdf={pdf} page={h.page} rects={h.rects} color={h.color} loader={loader} className="max-h-64 max-[1024px]:hidden" />
      <Button variant="ghost" size="icon" onClick={onRemove} aria-label={`Xóa đoạn đánh dấu ở trang ${h.page}`} title="Xóa">
        <Trash2 />
      </Button>
    </li>
  );
}
