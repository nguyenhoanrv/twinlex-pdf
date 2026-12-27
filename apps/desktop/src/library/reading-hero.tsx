// "Reading now": the last read document, the whole page where reading stopped with its passage marked, original and translation side by side.
import { cn } from "cn";
import { useEffect, useState } from "react";
import { CoverImage } from "@/components/shared/book-cover";
import { PageStrip } from "@/components/shared/page-strip";
import { Button } from "@/components/ui/button";
import type { RecentView } from "../translate/client";
import { type Box, loadNotes, loadParagraphMap } from "../translate/sidecar";
import { type CoverLoader, WIDE_WIDTH } from "./doc-cover";
import { docTitle, monoOf, translatedPageOf } from "./library-model";

export interface Passage {
  quote: string | null;
  src: Box | null;
  dst: Box | null;
}

const NONE: Passage = { quote: null, src: null, dst: null };
/** A paragraph shorter than this is a heading or a caption, not something worth quoting. */
const LONG_ENOUGH = 120;

/** The passage shown for `page`: a highlight made there, else the first long paragraph. Reads only the files of this document. */
export async function passageOf(r: Pick<RecentView, "out_dir">, page: number): Promise<Passage> {
  const [notes, map] = await Promise.all([loadNotes(r.out_dir).catch(() => null), loadParagraphMap(r.out_dir).catch(() => null)]);
  const paragraphs = Array.isArray(map?.paragraphs) ? map.paragraphs.filter((p) => p.page === page) : [];
  const highlight = notes?.highlights?.find((h) => h.page === page && h.text);
  const at = highlight
    ? paragraphs.find((p) => p.id === highlight.paragraph_id)
    : paragraphs.find((p) => (p.dst_text ?? "").length > LONG_ENOUGH);
  return { quote: highlight?.text ?? at?.dst_text ?? null, src: at?.src_box ?? null, dst: at?.dst_boxes?.[0] ?? null };
}

/** The shape assumed until the page is drawn (width divided by height). */
const BOOK_RATIO = 1120 / 1584;

function Leaf({
  pdf,
  page,
  title,
  box,
  loader,
  className,
}: {
  pdf: string;
  page: number;
  title: string;
  box: Box | null;
  loader: CoverLoader;
  className?: string;
}) {
  const [ratio, setRatio] = useState(BOOK_RATIO);
  return (
    <div
      className={cn(
        "grid min-h-0 min-w-0 grid-rows-[34px_minmax(0,1fr)] overflow-hidden rounded-t-md bg-white text-[#131a2a] shadow-[0_24px_50px_-10px_rgb(0_0_0/55%)]",
        "transition-transform duration-300 ease-out group-hover/hero:-translate-y-1.5 motion-reduce:transition-none motion-reduce:translate-none",
        className,
      )}
    >
      <p className="flex items-center justify-between border-b border-black/10 px-3 text-[13px] font-[550]">
        {title}
        <span className="font-normal text-[#434e64]">Trang {page}</span>
      </p>
      {/* The page is as large as fits both ways, so nothing of it is cut off */}
      <div className="flex min-h-0 items-start justify-center overflow-hidden [container-type:size]">
        <div className="relative shrink-0" style={{ aspectRatio: ratio, width: `min(100cqw, ${100 * ratio}cqh)` }} data-page="">
          <CoverImage
            pdf={pdf}
            page={page}
            width={WIDE_WIDTH}
            title={title}
            loader={loader}
            onCover={(_, cover) => setRatio((cover.status === "ok" && cover.ratio) || BOOK_RATIO)}
            className="size-full rounded-none shadow-none"
          />
          {box && (
            <i
              className="absolute rounded-[3px] bg-[#1a4be0]/15 mix-blend-multiply"
              style={{
                left: `${box[0] * 100 - 0.6}%`,
                top: `${box[1] * 100 - 0.3}%`,
                width: `${(box[2] - box[0]) * 100 + 1.2}%`,
                height: `${(box[3] - box[1]) * 100 + 0.6}%`,
              }}
            />
          )}
        </div>
      </div>
    </div>
  );
}

export function ReadingHero({
  recent: r,
  loader,
  author,
  onOpen,
}: {
  recent: RecentView;
  loader: CoverLoader;
  author: string | null;
  onOpen(pdf: string): void;
}) {
  const page = r.last_page ?? 1;
  const translated = translatedPageOf(r);
  const title = docTitle(r);
  const [passage, setPassage] = useState<Passage>(NONE);
  const hasTranslation = translated(page);
  useEffect(() => {
    let alive = true;
    setPassage(NONE);
    if (r.status !== "ok" || !r.outputs_exist) return;
    void passageOf({ out_dir: r.out_dir }, page)
      .then((p) => alive && setPassage(p))
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [r.out_dir, r.status, r.outputs_exist, page]);

  return (
    <section
      aria-label="Đang đọc dở"
      className="group/hero grid h-[clamp(300px,42dvh,444px)] grid-cols-[minmax(0,0.82fr)_minmax(0,1.18fr)] overflow-hidden rounded-lg bg-hero text-hero-foreground shadow-sheet max-[1180px]:grid-cols-2 max-[760px]:h-auto max-[760px]:grid-cols-1"
    >
      <div className="flex min-w-0 flex-col items-start justify-center gap-[clamp(12px,2dvh,20px)] px-10 py-6 max-[760px]:p-6">
        <h2 className="line-clamp-3 font-heading text-[clamp(25px,2.35vw,35px)] leading-tight font-semibold tracking-tight text-balance break-words">
          {title}
        </h2>
        {passage.quote ? (
          <p className="line-clamp-3 font-serif text-[17px] leading-normal break-words text-hero-muted italic">“{passage.quote}”</p>
        ) : (
          author && <p className="line-clamp-2 font-serif text-[17px] text-hero-muted italic">{author}</p>
        )}
        <div className="grid w-full justify-items-start gap-3">
          <Button variant="hero" size="lg" onClick={() => onOpen(r.pdf)} aria-label={`Đọc tiếp ${title}, trang ${page}`}>
            Đọc tiếp trang {page}
          </Button>
          {!!r.total_pages && (
            <PageStrip pages={r.total_pages} isDone={translated} current={page} onHero className="h-2 w-[min(220px,100%)]" />
          )}
        </div>
      </div>
      <div
        className="grid min-h-0 min-w-0 grid-cols-2 gap-3 pt-8 pr-8 max-[1180px]:grid-cols-1 max-[760px]:h-52 max-[760px]:px-6 max-[760px]:pt-0"
        aria-hidden="true"
      >
        <Leaf
          pdf={r.pdf}
          page={page}
          title="Bản gốc"
          box={passage.src}
          loader={loader}
          className={hasTranslation ? "max-[1180px]:hidden" : "col-span-full"}
        />
        {hasTranslation && <Leaf pdf={monoOf(r)} page={page} title="Bản dịch" box={passage.dst} loader={loader} />}
      </div>
    </section>
  );
}
